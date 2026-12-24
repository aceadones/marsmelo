//! Hand tasks off to the user's own coding-agent CLIs (Codex, Claude Code).
//!
//! The CLIs run as child processes, billed to the user's own subscriptions.
//! Their JSONL progress streams are parsed defensively into [`AgentEvent`]s.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentKind {
    Codex,
    ClaudeCode,
}

impl AgentKind {
    pub fn label(&self) -> &'static str {
        match self {
            AgentKind::Codex => "Codex (ChatGPT)",
            AgentKind::ClaudeCode => "Claude Code",
        }
    }

    fn binary(&self) -> &'static str {
        match self {
            AgentKind::Codex => "codex",
            AgentKind::ClaudeCode => "claude",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentInfo {
    pub kind: AgentKind,
    pub path: String,
    pub version: Option<String>,
    pub signed_in: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct RunOpts {
    pub cwd: Option<PathBuf>,
    pub allow_writes: bool,
    pub model: Option<String>,
    pub timeout_secs: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    Started { kind: AgentKind, command: String },
    Text { text: String },
    Tool { name: String, detail: String },
    Usage { input_tokens: u64, output_tokens: u64 },
    Error { message: String },
    Finished { ok: bool, final_text: String },
}

// ---------------------------------------------------------------- detection

fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.push("/opt/homebrew/bin".into());
    dirs.push("/usr/local/bin".into());
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".npm-global/bin"));
    }
    dirs
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Windows has no executable bit: a file is a candidate when it is a file with a launchable extension.
#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    let launchable = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "exe" | "cmd" | "bat" | "com"));
    launchable && std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn find_binary(name: &str) -> Option<PathBuf> {
    candidate_dirs()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

async fn read_version(path: &Path) -> Option<String> {
    let fut = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Presence check only; token values are never read into output or logs.
fn codex_signed_in() -> Option<bool> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| PathBuf::from(h).join(".codex")))?;
    let bytes = std::fs::read(home.join("auth.json")).ok()?;
    if bytes.is_empty() {
        return Some(false);
    }
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let present = |k: &str| match v.get(k) {
        Some(Value::Null) | None => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(_) => true,
    };
    Some(present("tokens") || present("OPENAI_API_KEY"))
}

/// Find installed agent programs without executing them or inspecting authentication.
pub fn detect_installed() -> Vec<AgentInfo> {
    [AgentKind::Codex, AgentKind::ClaudeCode].into_iter().filter_map(|kind| {
        let path = find_binary(kind.binary())?;
        Some(AgentInfo { kind, path: path.to_string_lossy().into_owned(), version: None, signed_in: None })
    }).collect()
}

/// Finds installed agent CLIs.
pub async fn detect() -> Vec<AgentInfo> {
    let mut out = Vec::new();
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let Some(path) = find_binary(kind.binary()) else {
            continue;
        };
        let version = read_version(&path).await;
        let signed_in = match kind {
            AgentKind::Codex => codex_signed_in(),
            AgentKind::ClaudeCode => None,
        };
        out.push(AgentInfo {
            kind,
            path: path.to_string_lossy().into_owned(),
            version,
            signed_in,
        });
    }
    out
}

// ------------------------------------------------------------------ parsing

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn command_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    }
}

fn codex_item(item: &Value, started: bool, out: &mut Vec<AgentEvent>) {
    let ty = str_of(item, "type").or_else(|| str_of(item, "item_type")).unwrap_or("");
    match ty {
        "agent_message" | "assistant_message" => {
            if !started
                && let Some(t) = str_of(item, "text")
                    && !t.trim().is_empty() {
                        out.push(AgentEvent::Text { text: t.to_string() });
                    }
        }
        "command_execution" => {
            if started
                && let Some(c) = item.get("command").and_then(command_string) {
                    out.push(AgentEvent::Tool { name: "shell".into(), detail: truncate(&c, 300) });
                }
        }
        "file_change" => {
            if !started {
                let detail = item
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| str_of(c, "path"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                out.push(AgentEvent::Tool { name: "file_change".into(), detail: truncate(&detail, 300) });
            }
        }
        "mcp_tool_call" => {
            if started {
                let name = format!(
                    "{}.{}",
                    str_of(item, "server").unwrap_or("mcp"),
                    str_of(item, "tool").unwrap_or("tool")
                );
                out.push(AgentEvent::Tool { name, detail: String::new() });
            }
        }
        "web_search" => {
            if started {
                out.push(AgentEvent::Tool {
                    name: "web_search".into(),
                    detail: truncate(str_of(item, "query").unwrap_or(""), 300),
                });
            }
        }
        "error" => {
            if let Some(m) = str_of(item, "message") {
                out.push(AgentEvent::Error { message: m.to_string() });
            }
        }
        _ => {}
    }
}

fn usage_event(u: &Value) -> Option<AgentEvent> {
    let n = |k: &str| u.get(k).and_then(Value::as_u64);
    let i = n("input_tokens");
    let o = n("output_tokens");
    if i.is_none() && o.is_none() {
        return None;
    }
    Some(AgentEvent::Usage { input_tokens: i.unwrap_or(0), output_tokens: o.unwrap_or(0) })
}

/// Parses one line of `codex exec --json` output. Unknown lines yield nothing.
pub fn parse_codex_line(line: &str) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
        return out;
    };
    let ty = str_of(&v, "type").unwrap_or("");
    match ty {
        "item.started" | "item.completed" => {
            if let Some(item) = v.get("item") {
                codex_item(item, ty == "item.started", &mut out);
            }
        }
        "turn.completed" => {
            if let Some(e) = v.get("usage").and_then(usage_event) {
                out.push(e);
            }
        }
        "turn.failed" => {
            let m = v
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("turn failed");
            out.push(AgentEvent::Error { message: m.to_string() });
        }
        "error" => {
            if let Some(m) = str_of(&v, "message") {
                out.push(AgentEvent::Error { message: m.to_string() });
            }
        }
        _ => {
            // Older shape: {"id": "...", "msg": {"type": ..}}
            if let Some(msg) = v.get("msg") {
                match str_of(msg, "type").unwrap_or("") {
                    "agent_message" => {
                        if let Some(t) = str_of(msg, "message") {
                            out.push(AgentEvent::Text { text: t.to_string() });
                        }
                    }
                    "exec_command_begin" => {
                        if let Some(c) = msg.get("command").and_then(command_string) {
                            out.push(AgentEvent::Tool { name: "shell".into(), detail: truncate(&c, 300) });
                        }
                    }
                    "token_count" => {
                        let u = msg
                            .pointer("/info/total_token_usage")
                            .or_else(|| msg.get("info"))
                            .unwrap_or(msg);
                        if let Some(e) = usage_event(u) {
                            out.push(e);
                        }
                    }
                    "error" => {
                        if let Some(m) = str_of(msg, "message") {
                            out.push(AgentEvent::Error { message: m.to_string() });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

fn tool_detail(input: &Value) -> String {
    for k in ["command", "file_path", "path", "pattern", "url", "query", "description"] {
        if let Some(s) = input.get(k).and_then(Value::as_str) {
            return truncate(s, 300);
        }
    }
    if input.is_null() {
        String::new()
    } else {
        truncate(&input.to_string(), 300)
    }
}

/// Parses one line of `claude -p --output-format stream-json --verbose` output.
pub fn parse_claude_line(line: &str) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
        return out;
    };
    match str_of(&v, "type").unwrap_or("") {
        "assistant" => {
            if let Some(content) = v.pointer("/message/content").and_then(Value::as_array) {
                for block in content {
                    match str_of(block, "type").unwrap_or("") {
                        "text" => {
                            if let Some(t) = str_of(block, "text")
                                && !t.trim().is_empty() {
                                    out.push(AgentEvent::Text { text: t.to_string() });
                                }
                        }
                        "tool_use" => out.push(AgentEvent::Tool {
                            name: str_of(block, "name").unwrap_or("tool").to_string(),
                            detail: block.get("input").map(tool_detail).unwrap_or_default(),
                        }),
                        _ => {}
                    }
                }
            }
        }
        "result" => {
            if let Some(e) = v.get("usage").and_then(usage_event) {
                out.push(e);
            }
            let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false)
                || str_of(&v, "subtype").is_some_and(|s| s.starts_with("error"));
            let text = str_of(&v, "result").unwrap_or("").to_string();
            if is_error {
                let m = if text.is_empty() {
                    str_of(&v, "subtype").unwrap_or("error").to_string()
                } else {
                    text.clone()
                };
                out.push(AgentEvent::Error { message: m });
            }
            out.push(AgentEvent::Finished { ok: !is_error, final_text: text });
        }
        _ => {}
    }
    out
}

// ------------------------------------------------------------------ running

pub struct RunHandle {
    cancel: Arc<Notify>,
    join: tokio::task::JoinHandle<(bool, String)>,
}

/// A cloneable way to stop a run from elsewhere.
#[derive(Clone)]
pub struct Canceller(Arc<Notify>);

impl Canceller {
    pub fn cancel(&self) {
        self.0.notify_one();
    }
}

impl RunHandle {
    /// Kills the child process.
    pub fn cancel(&self) {
        self.cancel.notify_one();
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.cancel.clone())
    }

    /// Waits for the run to end. Returns (ok, final text).
    pub async fn wait(self) -> anyhow::Result<(bool, String)> {
        Ok(self.join.await?)
    }
}

fn build_args(info: &AgentInfo, opts: &RunOpts) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    match info.kind {
        AgentKind::Codex => {
            a.extend(["exec".into(), "--json".into(), "--skip-git-repo-check".into()]);
            a.push("--sandbox".into());
            a.push(if opts.allow_writes { "workspace-write" } else { "read-only" }.into());
            if let Some(m) = &opts.model {
                a.extend(["--model".into(), m.clone()]);
            }
            if let Some(c) = &opts.cwd {
                a.extend(["--cd".into(), c.to_string_lossy().into_owned()]);
            }
            // Prompt is read from stdin.
            a.push("-".into());
        }
        AgentKind::ClaudeCode => {
            // Prompt is read from stdin.
            a.extend([
                "-p".into(),
                "--output-format".into(),
                "stream-json".into(),
                "--verbose".into(),
                "--permission-mode".into(),
                if opts.allow_writes { "acceptEdits" } else { "plan" }.into(),
            ]);
            if let Some(m) = &opts.model {
                a.extend(["--model".into(), m.clone()]);
            }
        }
    }
    a
}

/// Runs one task headless. Must be called inside a tokio runtime.
pub fn run(
    info: &AgentInfo,
    task: &str,
    opts: RunOpts,
    on_event: impl Fn(AgentEvent) + Send + Sync + 'static,
) -> anyhow::Result<RunHandle> {
    let args = build_args(info, &opts);
    let mut cmd = Command::new(&info.path);
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(c) = &opts.cwd {
        cmd.current_dir(c);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to start {}: {e}", info.path))?;

    let kind = info.kind;
    let command_str = format!("{} {}", info.path, args.join(" "));
    let task = task.to_string();
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let cancel = Arc::new(Notify::new());
    let cancel2 = cancel.clone();
    let timeout = opts.timeout_secs.map(Duration::from_secs);

    let join = tokio::spawn(async move {
        on_event(AgentEvent::Started { kind, command: command_str });

        if let Some(mut stdin) = stdin {
            // Ignore broken pipe: the child may exit early.
            let _ = stdin.write_all(task.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }

        let err_task = tokio::spawn(async move {
            let mut buf = String::new();
            if let Some(s) = stderr.as_mut() {
                let _ = s.take(64 * 1024).read_to_string(&mut buf).await;
            }
            buf
        });

        let mut last_text = String::new();
        let mut finished: Option<(bool, String)> = None;
        let mut saw_error = false;
        let mut interrupted: Option<&str> = None;

        let read_loop = async {
            let Some(stdout) = stdout else { return };
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let events = match kind {
                    AgentKind::Codex => parse_codex_line(&line),
                    AgentKind::ClaudeCode => parse_claude_line(&line),
                };
                for ev in events {
                    match &ev {
                        AgentEvent::Text { text } => last_text = text.clone(),
                        AgentEvent::Error { .. } => saw_error = true,
                        AgentEvent::Finished { ok, final_text } => {
                            finished = Some((*ok, final_text.clone()));
                        }
                        _ => {}
                    }
                    on_event(ev);
                }
            }
        };
        let deadline = async {
            match timeout {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = read_loop => {}
            _ = cancel2.notified() => { interrupted = Some("cancelled"); }
            _ = deadline => { interrupted = Some("timed out"); }
        }

        let status_ok = if interrupted.is_some() {
            let _ = child.kill().await;
            false
        } else {
            child.wait().await.map(|s| s.success()).unwrap_or(false)
        };
        let stderr_text = if interrupted.is_some() {
            err_task.abort();
            String::new()
        } else {
            err_task.await.unwrap_or_default()
        };

        let ok;
        if let Some((fok, ftext)) = finished {
            // Parser already emitted Finished (Claude).
            ok = fok && status_ok;
            if !ftext.is_empty() {
                last_text = ftext;
            }
            return (ok, last_text);
        }

        if let Some(why) = interrupted {
            on_event(AgentEvent::Error { message: format!("agent {why}") });
        } else if !status_ok {
            let tail = truncate(stderr_text.trim(), 500);
            let msg = if tail.is_empty() {
                "agent exited with an error".to_string()
            } else {
                tail
            };
            on_event(AgentEvent::Error { message: msg });
        }
        ok = status_ok && interrupted.is_none() && !saw_error;
        on_event(AgentEvent::Finished { ok, final_text: last_text.clone() });
        (ok, last_text)
    });

    Ok(RunHandle { cancel, join })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    #[test]
    fn codex_events() {
        let l = r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"hello"}}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Text { text }] if text == "hello"));
        let l = r#"{"type":"item.started","item":{"type":"command_execution","command":"ls -la","status":"in_progress"}}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Tool { name, detail }] if name == "shell" && detail == "ls -la"));
        let l = r#"{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":2,"output_tokens":5}}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Usage { input_tokens: 10, output_tokens: 5 }]));
        let l = r#"{"type":"error","message":"boom"}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Error { message }] if message == "boom"));
        let l = r#"{"id":"1","msg":{"type":"agent_message","message":"old"}}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Text { text }] if text == "old"));
        let l = r#"{"id":"1","msg":{"type":"exec_command_begin","command":["bash","-lc","pwd"]}}"#;
        assert!(matches!(&parse_codex_line(l)[..], [AgentEvent::Tool { detail, .. }] if detail == "bash -lc pwd"));
        assert!(parse_codex_line("not json").is_empty());
        assert!(parse_codex_line(r#"{"type":"thread.started","thread_id":"x"}"#).is_empty());
    }

    #[test]
    fn claude_events() {
        let l = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"},{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}"#;
        let ev = parse_claude_line(l);
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[0], AgentEvent::Text { text } if text == "hi"));
        assert!(matches!(&ev[1], AgentEvent::Tool { name, detail } if name == "Bash" && detail == "ls"));
        let l = r#"{"type":"result","subtype":"success","is_error":false,"result":"done","usage":{"input_tokens":3,"output_tokens":4}}"#;
        let ev = parse_claude_line(l);
        assert!(matches!(&ev[0], AgentEvent::Usage { input_tokens: 3, output_tokens: 4 }));
        assert!(matches!(&ev[1], AgentEvent::Finished { ok: true, final_text } if final_text == "done"));
        let l = r#"{"type":"result","is_error":true,"result":"bad"}"#;
        let ev = parse_claude_line(l);
        assert!(matches!(&ev[0], AgentEvent::Error { .. }));
        assert!(matches!(&ev[1], AgentEvent::Finished { ok: false, .. }));
        assert!(parse_claude_line(r#"{"type":"system","subtype":"init"}"#).is_empty());
    }

    fn fake(dir: &Path, kind: AgentKind, body: &str) -> AgentInfo {
        let p = dir.join("fake.sh");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        AgentInfo { kind, path: p.to_string_lossy().into_owned(), version: None, signed_in: None }
    }

    #[tokio::test]
    async fn run_codex_fake() {
        let d = tempfile::tempdir().unwrap();
        let info = fake(
            d.path(),
            AgentKind::Codex,
            r#"cat >/dev/null
echo '{"type":"item.started","item":{"type":"command_execution","command":"ls"}}'
echo 'garbage'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"all done"}}'
echo '{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":2}}'"#,
        );
        let events = Arc::new(Mutex::new(Vec::new()));
        let e2 = events.clone();
        let h = run(&info, "task", RunOpts::default(), move |e| e2.lock().unwrap().push(e)).unwrap();
        let (ok, text) = h.wait().await.unwrap();
        assert!(ok);
        assert_eq!(text, "all done");
        let ev = events.lock().unwrap();
        assert!(matches!(ev.first(), Some(AgentEvent::Started { .. })));
        assert!(ev.iter().any(|e| matches!(e, AgentEvent::Tool { .. })));
        assert!(ev.iter().any(|e| matches!(e, AgentEvent::Usage { .. })));
        assert!(matches!(ev.last(), Some(AgentEvent::Finished { ok: true, .. })));
    }

    #[tokio::test]
    async fn run_claude_fake_and_failure() {
        let d = tempfile::tempdir().unwrap();
        let info = fake(
            d.path(),
            AgentKind::ClaudeCode,
            r#"cat >/dev/null
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"working"}]}}'
echo '{"type":"result","is_error":false,"result":"final answer"}'"#,
        );
        let h = run(&info, "t", RunOpts::default(), |_| {}).unwrap();
        assert_eq!(h.wait().await.unwrap(), (true, "final answer".to_string()));

        let d2 = tempfile::tempdir().unwrap();
        let bad = fake(d2.path(), AgentKind::Codex, "echo oops >&2; exit 3");
        let h = run(&bad, "t", RunOpts::default(), |_| {}).unwrap();
        assert!(!h.wait().await.unwrap().0);
    }

    #[tokio::test]
    async fn cancel_kills_child() {
        let d = tempfile::tempdir().unwrap();
        let info = fake(d.path(), AgentKind::Codex, "sleep 30");
        let h = run(&info, "t", RunOpts::default(), |_| {}).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        h.cancel();
        let r = tokio::time::timeout(Duration::from_secs(5), h.wait()).await.unwrap().unwrap();
        assert!(!r.0);
    }

    #[test]
    fn args() {
        let info = AgentInfo { kind: AgentKind::Codex, path: "codex".into(), version: None, signed_in: None };
        let a = build_args(&info, &RunOpts::default());
        assert!(a.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        let info = AgentInfo { kind: AgentKind::ClaudeCode, path: "claude".into(), version: None, signed_in: None };
        let a = build_args(&info, &RunOpts { allow_writes: true, ..Default::default() });
        assert!(a.windows(2).any(|w| w == ["--permission-mode", "acceptEdits"]));
    }

    #[tokio::test]
    async fn detect_does_not_panic() {
        let _ = detect().await;
    }
}
