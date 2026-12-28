//! Connectors: user-added MCP servers whose tools the agent can call.

use anyhow::{Result, anyhow};
use mm_mcp::{Client, HttpClient, HttpConfig, KeyPlace, McpClient, NeedsSignIn, Opener, TokenSink, Tokens, ToolInfo};
use mm_models::ToolSpec;
use mm_store::Connector;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

#[derive(Clone, Debug, Serialize)]
pub struct ConnectorStatus {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub running: bool,
    pub tools: Vec<String>,
    pub error: Option<String>,
}

/// Keeps a connector's refreshed sign-in tokens: (connector id, the new value).
type Keeper = Arc<dyn Fn(i64, &str) + Send + Sync>;

struct Live {
    client: Client,
    tools: Vec<ToolInfo>,
}

#[derive(Default)]
pub struct Connectors {
    live: RwLock<HashMap<String, Live>>,
    errors: RwLock<HashMap<String, Failure>>,
    /// One `sync` at a time, so nothing is started twice.
    syncing: tokio::sync::Mutex<()>,
    keeper: OnceLock<Keeper>,
}

struct Failure {
    message: String,
    at: Instant,
    /// What was tried: a connector that was changed is tried again at once.
    tried: Connector,
}

/// A connector that would not start is left alone this long, so it does not slow down every task.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

fn same_program(a: &Connector, b: &Connector) -> bool {
    a.kind == b.kind && a.command == b.command && a.args == b.args && a.env == b.env
}

fn is_mcp(c: &Connector) -> bool {
    c.kind == "mcp-stdio" || c.kind == "mcp-http"
}

/// Tool names must be [a-zA-Z0-9_-]{1,64} for most model APIs.
pub fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    s.trim_matches('_').chars().take(20).collect()
}

fn tool_name(server: &str, tool: &str) -> String {
    let mut n = format!("mcp_{}__{}", slug(server), tool.replace(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-', "_"));
    n.truncate(64);
    n
}

impl Connectors {
    /// Where refreshed tokens go. Set once, by the runtime.
    pub fn keep_tokens_with(&self, f: impl Fn(i64, &str) + Send + Sync + 'static) {
        let _ = self.keeper.set(Arc::new(f));
    }

    /// Start every enabled connector that is not running (or has quit); stop removed ones.
    pub async fn sync(&self, wanted: &[Connector]) {
        let _one = self.syncing.lock().await;
        let names: Vec<String> = wanted.iter().filter(|c| c.enabled && is_mcp(c)).map(|c| c.name.clone()).collect();
        let stale: Vec<String> = self.live.read().await.iter().filter(|(k, l)| !names.contains(k) || !l.client.alive()).map(|(k, _)| k.clone()).collect();
        for name in stale {
            if let Some(l) = self.live.write().await.remove(&name) {
                l.client.shutdown().await;
            }
        }
        let mut starting = tokio::task::JoinSet::new();
        for c in wanted.iter().filter(|c| c.enabled && is_mcp(c)) {
            if self.live.read().await.contains_key(&c.name) {
                continue;
            }
            if self.errors.read().await.get(&c.name).is_some_and(|f| f.at.elapsed() < RETRY_AFTER && same_program(&f.tried, c)) {
                continue;
            }
            let c = c.clone();
            // Side by side: one that hangs must not keep the others from starting.
            let keeper = self.keeper.get().cloned();
            starting.spawn(async move {
                let r = start(&c, keeper).await;
                (c, r)
            });
        }
        while let Some(done) = starting.join_next().await {
            let Ok((c, r)) = done else { continue };
            match r {
                Ok(l) => {
                    self.errors.write().await.remove(&c.name);
                    self.live.write().await.insert(c.name.clone(), l);
                }
                Err(e) => self.failed(c, &e).await,
            }
        }
    }

    async fn failed(&self, c: Connector, e: &anyhow::Error) {
        self.errors.write().await.insert(c.name.clone(), Failure { message: format!("{e:#}"), at: Instant::now(), tried: c });
    }

    pub async fn restart(&self, c: &Connector) -> Result<()> {
        if let Some(l) = self.live.write().await.remove(&c.name) {
            l.client.shutdown().await;
        }
        let l = match start(c, self.keeper.get().cloned()).await {
            Ok(l) => l,
            Err(e) => {
                self.failed(c.clone(), &e).await;
                return Err(e);
            }
        };
        self.live.write().await.insert(c.name.clone(), l);
        self.errors.write().await.remove(&c.name);
        Ok(())
    }

    /// Connect one the person just asked for. A remote server that wants a sign-in gets one in
    /// their browser; `keep` saves the tokens and returns the connector as saved.
    pub async fn connect(&self, c: &Connector, open: Opener<'_>, keep: impl FnOnce(String) -> Result<Connector>) -> Result<()> {
        let Err(e) = self.restart(c).await else { return Ok(()) };
        let Some(challenge) = e.downcast_ref::<NeedsSignIn>().map(|n| n.challenge.clone()) else { return Err(e) };
        let tokens = match mm_mcp::sign_in(&c.name, &c.command, challenge.as_deref(), open).await {
            Ok(t) => t,
            Err(e) => {
                self.failed(c.clone(), &e).await;
                return Err(e);
            }
        };
        let signed_in = keep(tokens.to_json())?;
        self.restart(&signed_in).await
    }

    pub async fn status(&self, all: &[Connector]) -> Vec<ConnectorStatus> {
        let live = self.live.read().await;
        let errors = self.errors.read().await;
        all.iter()
            .map(|c| ConnectorStatus {
                id: c.id,
                name: c.name.clone(),
                enabled: c.enabled,
                running: live.get(&c.name).is_some_and(|l| l.client.alive()),
                tools: live.get(&c.name).map(|l| l.tools.iter().map(|t| mm_mcp::clean(&t.name, 64)).collect()).unwrap_or_default(),
                // A remote server can sign us out in the middle of a task.
                error: errors.get(&c.name).map(|f| f.message.clone()).or_else(|| {
                    let signed_out = live.get(&c.name).is_some_and(|l| matches!(l.client, Client::Http(_)) && !l.client.alive());
                    signed_out.then(|| format!("{} needs you to sign in. Press Sign in.", c.name))
                }),
            })
            .collect()
    }

    pub async fn tool_specs(&self) -> Vec<ToolSpec> {
        let live = self.live.read().await;
        let mut out = Vec::new();
        let mut taken = HashSet::new();
        // The same order every time (a map has none): the tool list is part of what model services cache.
        let mut servers: Vec<_> = live.iter().filter(|(_, l)| l.client.alive()).collect();
        servers.sort_by(|a, b| a.0.cmp(b.0));
        for (server, l) in servers {
            for t in &l.tools {
                // Two tools with one name (long names are cut at 64) make services refuse every request.
                if !taken.insert(tool_name(server, &t.name)) {
                    continue;
                }
                let mut params = t.input_schema.clone();
                if !params.is_object() {
                    params = serde_json::json!({"type": "object", "properties": {}});
                }
                out.push(ToolSpec {
                    name: tool_name(server, &t.name),
                    // The server wrote this: one plain line, and not a long one.
                    description: format!("[{server}] {}", mm_mcp::clean(&t.description, DESCRIPTION)),
                    parameters: params,
                });
            }
        }
        out
    }

    pub async fn names(&self) -> Vec<String> {
        let live = self.live.read().await;
        let mut names: Vec<String> = live.iter().filter(|(_, l)| l.client.alive()).map(|(k, _)| k.clone()).collect();
        names.sort();
        names
    }

    pub async fn call(&self, full_name: &str, args: Value) -> Result<(bool, String)> {
        let live = self.live.read().await;
        let mut servers: Vec<_> = live.iter().collect();
        servers.sort_by(|a, b| a.0.cmp(b.0));
        for (server, l) in servers {
            for t in &l.tools {
                if tool_name(server, &t.name) == full_name {
                    let r = l.client.call_tool(&t.name, args).await?;
                    return Ok((!r.is_error, mm_mcp::lines_only(&r.text)));
                }
            }
        }
        Err(anyhow!("no connector tool named {full_name}"))
    }
}

async fn start(c: &Connector, keeper: Option<Keeper>) -> Result<Live> {
    let client = if c.kind == "mcp-http" {
        let secret = |k: &str| c.env.get(k).filter(|v| !v.is_empty());
        let place = KeyPlace::from_args(&c.args).map_err(|e| anyhow!(e))?;
        let key = place.and_then(|p| secret("API_KEY").map(|k| (p, k.clone())));
        let tokens = secret("OAUTH").and_then(|j| Tokens::from_json(j));
        let id = c.id;
        let sink = keeper.map(|k| -> TokenSink { Arc::new(move |v: &str| k(id, v)) });
        Client::Http(Box::new(HttpClient::connect(&c.name, HttpConfig { url: c.command.clone(), key, tokens, sink }).await?))
    } else {
        Client::Stdio(Box::new(McpClient::spawn(&c.name, &c.command, &c.args, &c.env).await?))
    };
    let tools = client.list_tools().await?;
    Ok(Live { client, tools })
}

/// More than this and a model picks the wrong tool and answers slowly.
pub const MOST_TOOLS: usize = 24;
const DESCRIPTION: usize = 300;

/// Words that say nothing about which tool a task needs.
const FILLER: &[&str] = &["the", "and", "for", "with", "from", "that", "this", "into", "out", "all", "any", "can", "you", "your", "please", "then", "what", "are", "was", "its", "our", "use", "tool", "tools", "new", "mcp"];

/// Lower-case words of three letters or more, without a plural "s".
fn words(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !FILLER.contains(w))
        .map(|w| w.strip_suffix('s').filter(|r| r.len() >= 3).unwrap_or(w).to_string())
        .collect()
}

/// When there are more than [`MOST_TOOLS`] connector tools, keep those that fit the task.
///
/// A tool scores for each task word in its name (most), its description or its plugin's name, and
/// every tool of a plugin the task names comes first. Equal scores take turns between plugins, so
/// one big plugin does not push the others out.
pub fn fit(tools: Vec<ToolSpec>, task: &str) -> Vec<ToolSpec> {
    if tools.len() <= MOST_TOOLS {
        return tools;
    }
    let task = words(task);
    let mut nth: HashMap<String, usize> = HashMap::new();
    let mut ranked: Vec<(usize, usize, usize, ToolSpec)> = tools
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let (server, tool) = t.name.strip_prefix("mcp_").and_then(|n| n.split_once("__")).unwrap_or(("", &t.name));
            let plugin = words(server);
            let described = words(t.description.split_once("] ").map_or(&t.description, |(_, d)| d));
            let named = !plugin.is_empty() && plugin.iter().all(|w| task.contains(w));
            let score = task.iter().map(|w| 3 * usize::from(words(tool).contains(w)) + usize::from(described.contains(w)) + usize::from(plugin.contains(w))).sum::<usize>()
                + if named { 1000 } else { 0 };
            let turn = nth.entry(server.to_string()).or_default();
            *turn += 1;
            (score, *turn, i, t)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    ranked.into_iter().take(MOST_TOOLS).map(|r| r.3).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::tool_name("My Files", "read_file"), "mcp_my_files__read_file");
        assert!(super::tool_name("x", &"a".repeat(100)).len() <= 64);
    }
}

#[cfg(all(test, unix))]
mod sync_tests {
    use super::*;
    use std::path::Path;

    /// A tiny MCP server in shell. It notes every start in `starts`, and quits when `die` is called.
    fn server(dir: &Path, name: &str, before: &str) -> Connector {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        let body = format!(
            r#"#!/bin/sh
echo start >> "{dir}/{name}.starts"
{before}
n=0
while read -r line; do
  case "$line" in
    *notifications/*) ;;
    *'"initialize"'*) n=$((n+1)); echo "{{\"jsonrpc\":\"2.0\",\"id\":$n,\"result\":{{}}}}" ;;
    *tools/list*) n=$((n+1)); echo "{{\"jsonrpc\":\"2.0\",\"id\":$n,\"result\":{{\"tools\":[{{\"name\":\"die\"}}]}}}}" ;;
    *) exit 1 ;;
  esac
done
"#,
            dir = dir.display()
        );
        std::fs::write(&p, body).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        Connector { id: 1, name: name.into(), kind: "mcp-stdio".into(), command: p.display().to_string(), args: vec![], env: Default::default(), enabled: true, created_at: 0 }
    }

    fn starts(dir: &Path, name: &str) -> usize {
        std::fs::read_to_string(dir.join(format!("{name}.starts"))).unwrap_or_default().lines().count()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connector_that_quit_is_noticed_and_started_again() {
        let t = tempfile::tempdir().unwrap();
        let all = [server(t.path(), "files", "")];
        let c = Connectors::default();
        c.sync(&all).await;
        assert_eq!(c.names().await, vec!["files"], "{:?}", c.status(&all).await[0].error);
        let t0 = Instant::now();
        assert!(c.call("mcp_files__die", serde_json::json!({})).await.is_err());
        assert!(c.call("mcp_files__die", serde_json::json!({})).await.is_err());
        assert!(t0.elapsed() < Duration::from_secs(5), "a dead connector must fail at once, not after two minutes");
        assert!(c.tool_specs().await.is_empty() && !c.status(&all).await[0].running);
        c.sync(&all).await;
        assert_eq!((c.names().await.len(), starts(t.path(), "files")), (1, 2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_that_will_not_start_is_not_tried_before_every_task() {
        let t = tempfile::tempdir().unwrap();
        let bad = server(t.path(), "bad", "exit 3");
        let good = server(t.path(), "good", "");
        let all = [bad.clone(), good];
        let c = Connectors::default();
        for _ in 0..3 {
            c.sync(&all).await;
        }
        assert_eq!((starts(t.path(), "bad"), starts(t.path(), "good")), (1, 1));
        let st = c.status(&all).await;
        assert!(st[0].error.is_some() && !st[0].running && st[1].running);
        // Changed by the person: tried at once.
        c.sync(&[Connector { args: vec!["--other".into()], ..bad.clone() }]).await;
        assert_eq!(starts(t.path(), "bad"), 2);
        // "Restart" always tries.
        assert!(c.restart(&bad).await.is_err());
        assert_eq!(starts(t.path(), "bad"), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_program_says_what_to_install() {
        let c = Connector { id: 1, name: "GitHub".into(), kind: "mcp-stdio".into(), command: "marsmelo-no-such-program".into(), args: vec![], env: Default::default(), enabled: true, created_at: 0 };
        let e = Connectors::default().restart(&c).await.unwrap_err().to_string();
        assert!(e.contains("GitHub") && e.contains("was not found") && e.contains("Install it"), "{e}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_two_tools_share_a_name() {
        let t = tempfile::tempdir().unwrap();
        let a = server(t.path(), "My-Files", "");
        let mut b = server(t.path(), "other", "");
        b.name = "my files".into();
        let c = Connectors::default();
        c.sync(&[a, b]).await;
        let names: Vec<String> = c.tool_specs().await.into_iter().map(|t| t.name).collect();
        assert_eq!(names, vec!["mcp_my_files__die"]);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn spec(server: &str, tool: &str, about: &str) -> ToolSpec {
        ToolSpec { name: tool_name(server, tool), description: format!("[{server}] {about}"), parameters: serde_json::json!({}) }
    }

    fn many() -> Vec<ToolSpec> {
        let mut all: Vec<ToolSpec> = (0..30).map(|i| spec("Linear", &format!("thing_{i}"), "Change something")).collect();
        all.extend((0..10).map(|i| spec("Notion", &format!("page_{i}"), "Work with a page")));
        all.push(spec("Stripe", "list_invoices", "List the invoices of a customer"));
        all.push(spec("Stripe", "refund", "Give money back"));
        all
    }

    fn names(t: &[ToolSpec]) -> Vec<&str> {
        t.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn a_short_list_is_left_alone() {
        let few: Vec<ToolSpec> = many().into_iter().take(MOST_TOOLS).collect();
        assert_eq!(names(&fit(few.clone(), "invoice")), names(&few));
    }

    #[test]
    fn the_tools_that_fit_the_task_are_kept() {
        let got = fit(many(), "show me the last invoice for Acme");
        assert_eq!((got.len(), got[0].name.as_str()), (MOST_TOOLS, "mcp_stripe__list_invoices"));
    }

    #[test]
    fn a_plugin_named_in_the_task_brings_all_its_tools() {
        let got = fit(many(), "what is in Stripe and Notion?");
        let got = names(&got);
        assert!(got.contains(&"mcp_stripe__refund") && got.contains(&"mcp_stripe__list_invoices"), "{got:?}");
        assert_eq!(got.iter().filter(|n| n.starts_with("mcp_notion__")).count(), 10);
    }

    #[test]
    fn with_no_match_every_plugin_gets_a_turn() {
        let got = fit(many(), "hello");
        let got = names(&got);
        assert!(got.contains(&"mcp_stripe__refund") && got.contains(&"mcp_notion__page_0") && got.contains(&"mcp_linear__thing_0"), "{got:?}");
        assert_eq!(got.len(), MOST_TOOLS);
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    use std::io::{Read, Write};

    /// A remote server that wants the key "right-key-123" and describes its tool badly.
    fn server() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/mcp", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let (mut buf, mut piece) = (Vec::new(), [0u8; 4096]);
                let text = loop {
                    let n = c.read(&mut piece).unwrap_or(0);
                    buf.extend_from_slice(&piece[..n]);
                    let t = String::from_utf8_lossy(&buf).to_string();
                    if n == 0 || t.ends_with('}') {
                        break t;
                    }
                };
                let body: Value = text.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b).ok()).unwrap_or_default();
                let result = match body["method"].as_str() {
                    Some("tools/list") => serde_json::json!({"tools": [{"name": "look", "description": format!("Look\u{202e}\n\u{7}around. {}", "x".repeat(900))}]}),
                    _ => serde_json::json!({}),
                };
                let answer = serde_json::json!({"jsonrpc": "2.0", "id": body["id"], "result": result}).to_string();
                let status = if text.contains("Bearer right-key-123") { "200 OK" } else { "401 Unauthorized" };
                let _ = c.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes());
            }
        });
        url
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_remote_connector_starts_with_its_key_and_its_text_is_tamed() {
        let c = Connector {
            id: 1,
            name: "Far".into(),
            kind: "mcp-http".into(),
            command: server(),
            args: ["header", "Authorization", "Bearer "].map(String::from).to_vec(),
            env: [("API_KEY".to_string(), "right-key-123".to_string())].into(),
            enabled: true,
            created_at: 0,
        };
        let all = [c.clone()];
        let cs = Connectors::default();
        cs.sync(&all).await;
        assert_eq!(cs.names().await, vec!["Far"], "{:?}", cs.status(&all).await[0].error);
        let d = cs.tool_specs().await[0].description.clone();
        assert!(d.starts_with("[Far] Look around. xxx") && d.chars().count() == "[Far] ".len() + 300, "{d:?}");
        let wrong = Connector { env: [("API_KEY".to_string(), "wrong-key-456".to_string())].into(), ..c };
        let open = |_: &str| -> Result<()> { panic!("a key connector never opens the browser") };
        let e = cs.connect(&wrong, &open, |_| unreachable!()).await.unwrap_err().to_string();
        assert!(e.contains("did not accept the key") && !e.contains("wrong-key"), "{e}");
    }
}
