//! What leaves your Mac: every model request is logged by kind (never its content),
//! and the `local_only` switch refuses any endpoint that is not on this Mac.

use crate::{Runtime, Settings};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use mm_models::{Brain, ChatRequest, ChatResponse, Content, Part, Role, StreamEvent};
use mm_store::Store;
use serde::Serialize;
use std::sync::Arc;

/// Stable code carried in the error text when `local_only` stops a request.
pub const LOCAL_ONLY_CODE: &str = "local_only_blocked";

/// Where a model request goes.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Endpoint {
    /// "OpenRouter", "Ollama", "Offline demo"...
    pub provider: String,
    /// Host name, empty when nothing is sent anywhere.
    pub host: String,
    /// The endpoint is this Mac (localhost, 127.x, ::1).
    pub local: bool,
    /// The offline demo: no network at all.
    pub offline: bool,
}

/// Is this URL an endpoint on this very Mac? Handles userinfo tricks (`http://localhost@evil.example`)
/// and look-alike names (`localhost.evil.example`).
pub fn is_local_url(url: &str) -> bool {
    match crate::rules::host_of(url) {
        Some(h) => is_local_host(&h),
        None => false,
    }
}

pub fn is_local_host(h: &str) -> bool {
    h == "localhost" || h.ends_with(".localhost") || h == "::1" || is_loopback_v4(h)
}

fn is_loopback_v4(h: &str) -> bool {
    let parts: Vec<&str> = h.split('.').collect();
    parts.len() == 4 && parts[0] == "127" && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

/// Who the settings send requests to.
pub fn endpoint_of(s: &Settings, model: &str) -> Endpoint {
    if model == "offline-demo" || s.provider == "demo" {
        return Endpoint { provider: "Offline demo".into(), host: String::new(), local: true, offline: true };
    }
    if s.provider == "openai-compatible" {
        let host = crate::rules::host_of(&s.base_url).unwrap_or_default();
        return Endpoint { provider: s.endpoint_label().to_string(), local: is_local_host(&host), host, offline: false };
    }
    Endpoint { provider: "OpenRouter".into(), host: "openrouter.ai".into(), local: false, offline: false }
}

/// The message shown when `local_only` stops a request.
pub fn local_only_message(ep: &Endpoint) -> String {
    let to = if ep.host.is_empty() { ep.provider.clone() } else { ep.host.clone() };
    format!(
        "[{LOCAL_ONLY_CODE}] Local only is on, so nothing was sent to {to}. Connect a model that runs on this Mac (Ollama or LM Studio), or turn Local only off in Privacy."
    )
}

/// Turn an error into what the person reads: a local-only block is shown as is.
pub fn explain(e: &anyhow::Error) -> String {
    let t = format!("{e:#}");
    if t.contains(LOCAL_ONLY_CODE) {
        t.split_once("] ").map(|(_, m)| m.to_string()).unwrap_or(t)
    } else {
        format!("The model failed: {t}")
    }
}

/// Turn a speech-server error into what the person reads: a local-only block is shown as is.
pub fn explain_speech(e: &anyhow::Error) -> String {
    let t = format!("{e:#}");
    if t.contains(LOCAL_ONLY_CODE) {
        t.split_once("] ").map(|(_, m)| m.to_string()).unwrap_or(t)
    } else {
        t
    }
}

/// What a request carries, by kind: `text`, `ax_tree` (the screen list), `screenshot`.
pub fn measure(req: &ChatRequest) -> (usize, Vec<&'static str>) {
    let mut bytes = serde_json::to_vec(&req.messages).map(|v| v.len()).unwrap_or(0);
    bytes += serde_json::to_vec(&req.tools).map(|v| v.len()).unwrap_or(0);
    let (mut text, mut ax, mut shot) = (false, false, false);
    for m in &req.messages {
        match &m.content {
            Some(Content::Parts(parts)) => {
                for p in parts {
                    match p {
                        Part::ImageUrl { .. } => shot = true,
                        Part::Text { text: t } => {
                            text = true;
                            ax |= has_screen_list(t);
                        }
                    }
                }
            }
            Some(Content::Text(t)) => {
                text = true;
                if m.role == Role::User {
                    ax |= has_screen_list(t);
                }
            }
            None => {}
        }
    }
    let mut kinds = vec![];
    if text {
        kinds.push("text");
    }
    if ax {
        kinds.push("ax_tree");
    }
    if shot {
        kinds.push("screenshot");
    }
    (bytes, kinds)
}

fn has_screen_list(t: &str) -> bool {
    t.contains("Screen changes (same window") || (["Screen:\n", "Screen now:\n"].iter().any(|k| t.contains(k)) && t.contains("App: "))
}

/// Record one request in the log. Blocked ones are logged too.
pub fn record(store: &Store, run_id: Option<i64>, ep: &Endpoint, model: &str, bytes: usize, kinds: &[&str], blocked: bool) {
    if ep.offline {
        return;
    }
    let _ = store.add_model_request(run_id, &ep.provider, model, &ep.host, bytes as i64, &kinds.join(","), ep.local, blocked);
}

/// A brain that logs every request and enforces `local_only`.
pub struct AuditedBrain {
    inner: Arc<dyn Brain>,
    store: Store,
    run_id: Option<i64>,
    ep: Endpoint,
    local_only: bool,
}

/// Wrap a brain so every request is logged and, with Local only on, refused unless the endpoint is on this Mac.
pub fn wrap_for(brain: Arc<dyn Brain>, store: &Store, run_id: Option<i64>, s: &Settings, model: &str) -> Arc<dyn Brain> {
    AuditedBrain::wrap(brain, store.clone(), run_id, endpoint_of(s, model), s.local_only)
}

impl AuditedBrain {
    pub fn wrap(inner: Arc<dyn Brain>, store: Store, run_id: Option<i64>, ep: Endpoint, local_only: bool) -> Arc<dyn Brain> {
        Arc::new(AuditedBrain { inner, store, run_id, ep, local_only })
    }
}

#[async_trait]
impl Brain for AuditedBrain {
    fn name(&self) -> String {
        self.inner.name()
    }

    async fn chat(&self, req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
        let (bytes, kinds) = measure(&req);
        let blocked = self.local_only && !self.ep.local;
        record(&self.store, self.run_id, &self.ep, &req.model, bytes, &kinds, blocked);
        if blocked {
            return Err(anyhow!(local_only_message(&self.ep)));
        }
        self.inner.chat(req, on_event).await
    }
}

impl Runtime {
    /// The model for a request that is not a run (tidying memory, ...): logged by kind, and refused
    /// when Local only is on and the endpoint is not on this Mac. Every request to a brain should go
    /// through here or through the run's own wrap, so no caller can skip Local only.
    pub fn audited_brain(&self, s: &Settings, run_id: Option<i64>) -> (Arc<dyn Brain>, String) {
        let (brain, model) = self.brain(s);
        (wrap_for(brain, &self.store, run_id, s, &model), model)
    }

    /// Refuse (and log) a one-off request to a fixed endpoint when `local_only` is on, else log it.
    /// Used by paths that build their own client (finding things in screenshots).
    pub fn guard_request(&self, provider: &str, host: &str, model: &str, bytes: usize, kinds: &[&str]) -> Result<()> {
        let s = self.settings();
        let ep = Endpoint { provider: provider.into(), host: host.into(), local: is_local_host(host), offline: false };
        let blocked = s.local_only && !ep.local;
        record(&self.store, self.active_run_id(), &ep, model, bytes, kinds, blocked);
        if blocked {
            return Err(anyhow!(local_only_message(&ep)));
        }
        Ok(())
    }

    /// Recent runs with what each one sent, newest first, for Settings → Privacy.
    pub fn privacy_report(&self, runs: usize) -> serde_json::Value {
        let reqs = self.store.list_model_requests(2000).unwrap_or_default();
        let run_rows = self.store.list_runs(runs).unwrap_or_default();
        let mut out = vec![];
        for r in &run_rows {
            let mine: Vec<_> = reqs.iter().filter(|q| q.run_id == Some(r.id)).collect();
            let bytes: i64 = mine.iter().filter(|q| !q.blocked).map(|q| q.bytes).sum();
            let mut kinds: Vec<&str> = mine.iter().flat_map(|q| q.kinds.split(',')).filter(|k| !k.is_empty()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            out.push(serde_json::json!({
                "run_id": r.id, "task": r.task, "started_at": r.started_at, "status": r.status,
                "requests": mine.len(), "bytes": bytes, "kinds": kinds,
                "blocked": mine.iter().filter(|q| q.blocked).count(),
                "details": mine.iter().rev().map(|q| serde_json::json!({
                    "ts": q.ts, "provider": q.provider, "model": q.model, "host": q.host,
                    "bytes": q.bytes, "kinds": q.kinds, "local": q.local, "blocked": q.blocked,
                })).collect::<Vec<_>>(),
            }));
        }
        let s = self.settings();
        let ep = endpoint_of(&s, if s.provider == "demo" { "offline-demo" } else { "x" });
        serde_json::json!({
            "local_only": s.local_only,
            "endpoint": ep,
            "speech": crate::stt::endpoint_json(&s),
            "total_requests": reqs.len(),
            "runs": out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_models::{ChatResponse, Message};
    use std::sync::Mutex;

    #[test]
    fn local_hosts_are_exact() {
        for u in ["http://localhost:11434/v1", "http://127.0.0.1:1234/v1", "http://[::1]:8080", "https://foo.localhost/x", "http://127.4.5.6/"] {
            assert!(is_local_url(u), "{u}");
        }
        for u in [
            "https://openrouter.ai/api/v1",
            "http://localhost.evil.example/v1",
            "http://localhost@evil.example/v1",
            "http://127.0.0.1.evil.example/",
            "http://0.0.0.0:11434",
            "http://192.168.1.5:11434",
            "",
        ] {
            assert!(!is_local_url(u), "{u}");
        }
    }

    #[test]
    fn endpoints_follow_the_settings() {
        let mut s = Settings { provider: "openrouter".into(), ..Default::default() };
        let e = endpoint_of(&s, "m");
        assert_eq!((e.host.as_str(), e.local, e.offline), ("openrouter.ai", false, false));
        s.provider = "openai-compatible".into();
        s.provider_name = "Ollama".into();
        s.base_url = "http://localhost:11434/v1".into();
        let e = endpoint_of(&s, "llama");
        assert_eq!((e.provider.as_str(), e.host.as_str(), e.local), ("Ollama", "localhost", true));
        s.provider = "demo".into();
        assert!(endpoint_of(&s, "offline-demo").offline);
    }

    fn req(messages: Vec<Message>) -> ChatRequest {
        ChatRequest { model: "m".into(), messages, tools: vec![], max_tokens: 10, temperature: 0.0, no_reasoning: false }
    }

    #[test]
    fn kinds_are_text_ax_tree_and_screenshot() {
        let (b, k) = measure(&req(vec![Message::system("hi"), Message::user("Task: x")]));
        assert_eq!(k, vec!["text"]);
        assert!(b > 10);
        let (_, k) = measure(&req(vec![Message::user("Task: x\n\nScreen:\nApp: Mail | Window: Inbox\n[1] Button \"Send\"\n")]));
        assert_eq!(k, vec!["text", "ax_tree"]);
        let (_, k) = measure(&req(vec![Message::user("Screen changes (same window, ids unchanged):\n+ [4] Button")]));
        assert!(k.contains(&"ax_tree"));
        let (b2, k) = measure(&req(vec![Message::user_with_image("where is it", "data:image/jpeg;base64,AAAA".into())]));
        assert_eq!(k, vec!["text", "screenshot"]);
        assert!(b2 > 20);
        // The word "Screen:" alone in chat is not a screen list.
        let (_, k) = measure(&req(vec![Message::user("Screen: how do I get one?")]));
        assert_eq!(k, vec!["text"]);
    }

    struct Echo(Mutex<u32>);
    #[async_trait]
    impl Brain for Echo {
        fn name(&self) -> String {
            "echo".into()
        }
        async fn chat(&self, _r: ChatRequest, _e: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
            *self.0.lock().unwrap() += 1;
            Ok(ChatResponse { model: "echo".into(), ..Default::default() })
        }
    }

    fn cloud() -> Endpoint {
        Endpoint { provider: "OpenRouter".into(), host: "openrouter.ai".into(), local: false, offline: false }
    }

    #[tokio::test]
    async fn requests_are_recorded_per_run() {
        let store = Store::open_in_memory().unwrap();
        let echo = Arc::new(Echo(Mutex::new(0)));
        let b = AuditedBrain::wrap(echo.clone(), store.clone(), Some(7), cloud(), false);
        b.chat(req(vec![Message::user("Task: x\n\nScreen:\nApp: Mail | Window: Inbox\n")]), &|_| {}).await.unwrap();
        b.chat(req(vec![Message::user("hello")]), &|_| {}).await.unwrap();
        assert_eq!(*echo.0.lock().unwrap(), 2);
        let l = store.list_model_requests(10).unwrap();
        assert_eq!(l.len(), 2);
        assert!(l.iter().all(|q| q.run_id == Some(7) && q.host == "openrouter.ai" && !q.blocked && !q.local));
        assert_eq!(l[1].kinds, "text,ax_tree");
        assert_eq!(l[0].kinds, "text");
    }

    #[tokio::test]
    async fn local_only_blocks_cloud_and_allows_localhost() {
        let store = Store::open_in_memory().unwrap();
        let echo = Arc::new(Echo(Mutex::new(0)));
        let b = AuditedBrain::wrap(echo.clone(), store.clone(), Some(1), cloud(), true);
        let e = b.chat(req(vec![Message::user("secret")]), &|_| {}).await.unwrap_err();
        assert!(format!("{e}").contains(LOCAL_ONLY_CODE), "{e}");
        assert!(explain(&e).starts_with("Local only is on"), "{}", explain(&e));
        assert_eq!(*echo.0.lock().unwrap(), 0, "nothing reaches the model");
        let l = store.list_model_requests(10).unwrap();
        assert!(l[0].blocked);

        let ollama = Endpoint { provider: "Ollama".into(), host: "localhost".into(), local: true, offline: false };
        let b = AuditedBrain::wrap(echo.clone(), store.clone(), Some(1), ollama, true);
        b.chat(req(vec![Message::user("ok")]), &|_| {}).await.unwrap();
        assert_eq!(*echo.0.lock().unwrap(), 1);
        assert!(store.list_model_requests(1).unwrap()[0].local);
    }

    #[tokio::test]
    async fn tidying_memory_cannot_skip_local_only() {
        // The memory tidy-up sends people's names, emails and facts to the model: Local only must stop it.
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.provider = "openai-compatible".into();
        s.base_url = "https://api.example.com/v1".into();
        s.local_only = true;
        let echo = Arc::new(Echo(Mutex::new(0)));
        let b = wrap_for(echo.clone(), &rt.store, None, &s, "some-model");
        let e = b.chat(req(vec![Message::user("Sam's email is sam@example.com")]), &|_| {}).await.unwrap_err();
        assert!(format!("{e}").contains(LOCAL_ONLY_CODE), "{e}");
        assert_eq!(*echo.0.lock().unwrap(), 0, "nothing reaches the model");
        s.local_only = false;
        wrap_for(echo.clone(), &rt.store, None, &s, "some-model").chat(req(vec![Message::user("x")]), &|_| {}).await.unwrap();
        assert_eq!(*echo.0.lock().unwrap(), 1);
        // No code path in the tidy-up takes the raw brain: they all go through `audited_brain`.
        let src = include_str!("dream.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("self.brain("), "dream.rs must use audited_brain");
        assert!(src.matches("audited_brain(").count() >= 2);
    }

    #[tokio::test]
    async fn the_offline_demo_logs_nothing() {
        let store = Store::open_in_memory().unwrap();
        let demo = Endpoint { provider: "Offline demo".into(), host: String::new(), local: true, offline: true };
        let b = AuditedBrain::wrap(Arc::new(Echo(Mutex::new(0))), store.clone(), Some(1), demo, true);
        b.chat(req(vec![Message::user("x")]), &|_| {}).await.unwrap();
        assert!(store.list_model_requests(10).unwrap().is_empty());
    }

    #[test]
    fn the_report_groups_requests_by_run() {
        let rt = Runtime::open_in_memory().unwrap();
        let a = rt.store.start_run(None, "email Sam", "OpenRouter", "m").unwrap();
        let b = rt.store.start_run(None, "open Spotify", "instant", "instant").unwrap();
        rt.store.add_model_request(Some(a), "OpenRouter", "m", "openrouter.ai", 1000, "text,ax_tree", false, false).unwrap();
        rt.store.add_model_request(Some(a), "OpenRouter", "m", "openrouter.ai", 500, "text,screenshot", false, false).unwrap();
        let r = rt.privacy_report(10);
        let runs = r["runs"].as_array().unwrap();
        let run_a = runs.iter().find(|x| x["run_id"] == a).unwrap();
        assert_eq!(run_a["requests"], 2);
        assert_eq!(run_a["bytes"], 1500);
        assert_eq!(run_a["kinds"], serde_json::json!(["ax_tree", "screenshot", "text"]));
        let run_b = runs.iter().find(|x| x["run_id"] == b).unwrap();
        assert_eq!(run_b["requests"], 0, "an instant command sent nothing");
    }
}
