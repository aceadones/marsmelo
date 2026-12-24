//! Connectors: user-added MCP servers whose tools the agent can call.

use anyhow::{Result, anyhow};
use mm_mcp::{McpClient, ToolInfo};
use mm_models::ToolSpec;
use mm_store::Connector;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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

struct Live {
    client: McpClient,
    tools: Vec<ToolInfo>,
}

#[derive(Default)]
pub struct Connectors {
    live: RwLock<HashMap<String, Live>>,
    errors: RwLock<HashMap<String, Failure>>,
    /// One `sync` at a time, so nothing is started twice.
    syncing: tokio::sync::Mutex<()>,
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
    a.command == b.command && a.args == b.args && a.env == b.env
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
    /// Start every enabled connector that is not running (or has quit); stop removed ones.
    pub async fn sync(&self, wanted: &[Connector]) {
        let _one = self.syncing.lock().await;
        let names: Vec<String> = wanted.iter().filter(|c| c.enabled && c.kind == "mcp-stdio").map(|c| c.name.clone()).collect();
        let stale: Vec<String> = self.live.read().await.iter().filter(|(k, l)| !names.contains(k) || !l.client.alive()).map(|(k, _)| k.clone()).collect();
        for name in stale {
            if let Some(l) = self.live.write().await.remove(&name) {
                l.client.shutdown().await;
            }
        }
        let mut starting = tokio::task::JoinSet::new();
        for c in wanted.iter().filter(|c| c.enabled && c.kind == "mcp-stdio") {
            if self.live.read().await.contains_key(&c.name) {
                continue;
            }
            if self.errors.read().await.get(&c.name).is_some_and(|f| f.at.elapsed() < RETRY_AFTER && same_program(&f.tried, c)) {
                continue;
            }
            let c = c.clone();
            // Side by side: one that hangs must not keep the others from starting.
            starting.spawn(async move {
                let r = start(&c).await;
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
        let l = match start(c).await {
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

    pub async fn status(&self, all: &[Connector]) -> Vec<ConnectorStatus> {
        let live = self.live.read().await;
        let errors = self.errors.read().await;
        all.iter()
            .map(|c| ConnectorStatus {
                id: c.id,
                name: c.name.clone(),
                enabled: c.enabled,
                running: live.get(&c.name).is_some_and(|l| l.client.alive()),
                tools: live.get(&c.name).map(|l| l.tools.iter().map(|t| t.name.clone()).collect()).unwrap_or_default(),
                error: errors.get(&c.name).map(|f| f.message.clone()),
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
                    description: format!("[{server}] {}", t.description.chars().take(400).collect::<String>()),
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
                    return Ok((!r.is_error, r.text));
                }
            }
        }
        Err(anyhow!("no connector tool named {full_name}"))
    }
}

async fn start(c: &Connector) -> Result<Live> {
    let client = McpClient::spawn(&c.name, &c.command, &c.args, &c.env).await?;
    let tools = client.list_tools().await?;
    Ok(Live { client, tools })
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
