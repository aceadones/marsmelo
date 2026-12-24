use crate::{PROTOCOL_VERSION, ToolInfo, ToolResult};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, oneshot};

type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;
type Writer = Arc<Mutex<ChildStdin>>;

const STDERR_LINES: usize = 50;

/// Keys Marsmelo may have in its environment; a connector does not inherit them.
const INHERITED_SECRETS: &[&str] = &["MARSMELO_API_KEY", "OPENROUTER_API_KEY", "DEEPSEEK_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "ANTHROPIC_API_KEY"];

pub struct McpClient {
    name: String,
    child: Mutex<Child>,
    writer: Writer,
    pending: Pending,
    next_id: AtomicU64,
    server_info: StdMutex<Option<Value>>,
    stderr_tail: Arc<StdMutex<VecDeque<String>>>,
    /// The server has closed its output (it quit or crashed): nothing will be answered any more.
    closed: Arc<AtomicBool>,
    /// The connector's own token values: never shown, even if the server prints them.
    secrets: Vec<String>,
}

async fn write_line(writer: &Writer, v: &Value) -> std::io::Result<()> {
    let mut s = serde_json::to_string(v).expect("json");
    s.push('\n');
    let mut w = writer.lock().await;
    w.write_all(s.as_bytes()).await?;
    w.flush().await
}

impl McpClient {
    pub async fn spawn(
        name: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
    ) -> Result<McpClient> {
        crate::validate_spawn(command, args, env).map_err(|e| anyhow!("{e}"))?;
        let bare = !command.contains(['/', '\\']);
        let program = if bare { mm_sys::programs::find(command).unwrap_or_else(|| command.into()) } else { command.into() };
        let mut cmd = Command::new(program);
        if let Some(p) = mm_sys::programs::child_path() {
            cmd.env("PATH", p);
        }
        // The model key in Marsmelo's own environment is not the connector's business.
        for var in INHERITED_SECRETS {
            if !env.contains_key(*var) {
                cmd.env_remove(var);
            }
        }
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            let missing = e.kind() == std::io::ErrorKind::NotFound;
            match (missing, command) {
                (true, "npx" | "node") => anyhow!("{name} needs Node.js, which was not found. Install it from nodejs.org, then try again."),
                (true, "uvx" | "uv") => anyhow!("{name} needs uv, which was not found. Install it from docs.astral.sh/uv, then try again."),
                (true, _) => anyhow!("{name}: the program `{command}` was not found. Install it, or use its full path."),
                _ => anyhow!("failed to start MCP server `{name}` ({command}): {e}"),
            }
        })?;
        let stdin = child.stdin.take().context("no child stdin")?;
        let stdout = child.stdout.take().context("no child stdout")?;
        let stderr = child.stderr.take().context("no child stderr")?;

        let writer: Writer = Arc::new(Mutex::new(stdin));
        let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
        let stderr_tail = Arc::new(StdMutex::new(VecDeque::new()));

        // stderr drain
        {
            let tail = stderr_tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let mut t = tail.lock().unwrap();
                    if t.len() >= STDERR_LINES {
                        t.pop_front();
                    }
                    t.push_back(l);
                }
            });
        }
        let closed = Arc::new(AtomicBool::new(false));
        // stdout reader
        {
            let closed = closed.clone();
            let pending = pending.clone();
            let writer = writer.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(msg) = serde_json::from_str::<Value>(line) else { continue };
                    handle_incoming(&msg, &pending, &writer).await;
                }
                // EOF: fail everything outstanding. Marked under the lock, so a request is either
                // drained here or sees the mark.
                let drained: Vec<_> = {
                    let mut p = pending.lock().unwrap();
                    closed.store(true, Ordering::SeqCst);
                    p.drain().collect()
                };
                for (_, tx) in drained {
                    let _ = tx.send(Err("MCP server closed its output".into()));
                }
            });
        }

        let client = McpClient {
            name: name.to_string(),
            child: Mutex::new(child),
            writer,
            pending,
            next_id: AtomicU64::new(1),
            server_info: StdMutex::new(None),
            stderr_tail,
            closed,
            secrets: env.iter().filter(|(k, v)| v.len() >= 6 && mm_sys::redact::is_secret_env_name(k)).map(|(_, v)| v.clone()).collect(),
        };

        let init = client
            .request_with_timeout(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "marsmelo", "version": env!("CARGO_PKG_VERSION")}
                }),
                // `npx -y` and `uvx` download the server the first time.
                Duration::from_secs(90),
            )
            .await
            .with_context(|| format!("MCP `{name}` initialize failed"))?;
        *client.server_info.lock().unwrap() = init.get("serverInfo").cloned();
        write_line(
            &client.writer,
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )
        .await
        .context("sending initialized notification")?;
        Ok(client)
    }

    /// The server is still there.
    pub fn alive(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn server_name(&self) -> Option<String> {
        self.server_info
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    /// Last lines the child wrote to stderr.
    /// Key-like text and the connector's own token values are hidden.
    pub fn stderr_tail(&self) -> String {
        let mut t = self.stderr_tail.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n");
        for s in &self.secrets {
            t = t.replace(s.as_str(), "[hidden]");
        }
        mm_sys::redact::redact(&t)
    }

    async fn request_with_timeout(&self, method: &str, params: Value, dur: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        {
            let mut p = self.pending.lock().unwrap();
            if self.closed.load(Ordering::SeqCst) {
                drop(p);
                return Err(self.with_stderr(anyhow!("MCP server `{}` has quit", self.name)));
            }
            p.insert(id, tx);
        }
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        if let Err(e) = write_line(&self.writer, &msg).await {
            self.pending.lock().unwrap().remove(&id);
            return Err(self.with_stderr(anyhow!("write to MCP server failed: {e}")));
        }
        match tokio::time::timeout(dur, rx).await {
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(self.with_stderr(anyhow!("MCP `{method}` timed out after {}s", dur.as_secs())))
            }
            Ok(Err(_)) => Err(self.with_stderr(anyhow!("MCP server connection dropped"))),
            Ok(Ok(Err(e))) => Err(self.with_stderr(anyhow!("{e}"))),
            Ok(Ok(Ok(v))) => Ok(v),
        }
    }

    fn with_stderr(&self, e: anyhow::Error) -> anyhow::Error {
        let t = self.stderr_tail();
        if t.is_empty() { e } else { e.context(format!("server stderr:\n{t}")) }
    }

    pub async fn list_tools(&self) -> Result<Vec<ToolInfo>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let res = self.request_with_timeout("tools/list", params, Duration::from_secs(30)).await?;
            if let Some(tools) = res.get("tools").and_then(|t| t.as_array()) {
                for t in tools {
                    let Some(name) = t.get("name").and_then(|n| n.as_str()) else { continue };
                    out.push(ToolInfo {
                        name: name.to_string(),
                        description: t
                            .get("description")
                            .and_then(|d| d.as_str())
                            .unwrap_or("")
                            .to_string(),
                        input_schema: t
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type":"object"})),
                    });
                }
            }
            match res.get("nextCursor").and_then(|c| c.as_str()) {
                Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    pub async fn call_tool(&self, tool: &str, args: Value) -> Result<ToolResult> {
        let args = if args.is_null() { json!({}) } else { args };
        let res = self
            .request_with_timeout(
                "tools/call",
                json!({"name": tool, "arguments": args}),
                Duration::from_secs(120),
            )
            .await?;
        let mut parts = Vec::new();
        if let Some(content) = res.get("content").and_then(|c| c.as_array()) {
            for p in content {
                match p.get("type").and_then(|t| t.as_str()) {
                    Some("text") => {
                        parts.push(p.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string())
                    }
                    Some("image") => parts.push("[image]".into()),
                    Some("resource") => {
                        let uri = p
                            .pointer("/resource/uri")
                            .and_then(|u| u.as_str())
                            .unwrap_or("");
                        parts.push(format!("[resource {uri}]"));
                    }
                    Some("resource_link") => {
                        let uri = p.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                        parts.push(format!("[resource {uri}]"));
                    }
                    Some(other) => parts.push(format!("[{other}]")),
                    None => {}
                }
            }
        }
        Ok(ToolResult {
            text: parts.join("\n"),
            is_error: res.get("isError").and_then(|b| b.as_bool()).unwrap_or(false),
            images: vec![],
        })
    }

    pub async fn shutdown(self) {
        {
            let mut w = self.writer.lock().await;
            let _ = w.shutdown().await;
        }
        let mut child = self.child.lock().await;
        if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    }
}

async fn handle_incoming(msg: &Value, pending: &Pending, writer: &Writer) {
    let id = msg.get("id");
    let method = msg.get("method").and_then(|m| m.as_str());
    match (id, method) {
        // server -> client request
        (Some(id), Some(method)) => {
            let reply = if method == "ping" {
                json!({"jsonrpc":"2.0","id":id,"result":{}})
            } else {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":format!("Method not found: {method}")}})
            };
            let _ = write_line(writer, &reply).await;
        }
        // response
        (Some(id), None) => {
            let Some(id) = id.as_u64() else { return };
            let tx = pending.lock().unwrap().remove(&id);
            if let Some(tx) = tx {
                let r = if let Some(err) = msg.get("error") {
                    let m = err.get("message").and_then(|m| m.as_str()).unwrap_or("unknown error");
                    let c = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
                    Err(format!("MCP error {c}: {m}"))
                } else {
                    Ok(msg.get("result").cloned().unwrap_or(Value::Null))
                };
                let _ = tx.send(r);
            }
        }
        // notification: ignored
        _ => {}
    }
}
