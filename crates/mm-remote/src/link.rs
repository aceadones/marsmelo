//! The Mac's end of the phone link: connects to the relay as `role=mac`,
//! decrypts what phones send, acts on it, and forwards run events back.

use crate::crypto::{AAD_MAC_TO_PHONE, AAD_PHONE_TO_MAC, derive_key, open, seal};
use crate::pairing::Pairing;
use futures_util::{SinkExt, StreamExt};
use mm_core::Runtime;
use mm_core::agent::Emit;
use mm_core::events::{Control, Event};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;

/// Event types worth a phone's attention. Cursor, highlight, screen and text
/// events are far too chatty for a mobile connection.
const FORWARDED: [&str; 11] = [
    "run_started",
    "status",
    "step",
    "confirm",
    "confirm_resolved",
    "say",
    "ask_user",
    "paused",
    "resumed",
    "usage",
    "finished",
];
const REPLAY_MAX: usize = 200;
/// How far a phone's clock may differ from ours before a message is refused.
const CLOCK_SLACK_MS: i64 = 5 * 60 * 1000;
const SEEN_MAX: usize = 1024;

#[derive(Default)]
pub struct LinkStatus {
    connected: AtomicBool,
    phones: AtomicUsize,
}

impl LinkStatus {
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
    pub fn phones(&self) -> usize {
        self.phones.load(Ordering::Relaxed)
    }
}

/// A running link. Dropping it (or `stop`) disconnects.
pub struct RemoteLink {
    pub status: Arc<LinkStatus>,
    task: tokio::task::JoinHandle<()>,
}

impl RemoteLink {
    /// Link without a desktop UI: events reach phones only.
    pub fn start(rt: Arc<Runtime>, relay_url: &str, pairing: Pairing) -> RemoteLink {
        Self::start_with(rt, relay_url, pairing, Arc::new(|_| {}))
    }

    /// `emit` receives the events of runs a phone starts (so the desktop UI sees them too).
    pub fn start_with(rt: Arc<Runtime>, relay_url: &str, pairing: Pairing, emit: Emit) -> RemoteLink {
        let status = Arc::new(LinkStatus::default());
        let url = ws_url(relay_url, &pairing.room);
        let st = status.clone();
        let task = tokio::spawn(async move { run(rt, url, pairing, emit, st).await });
        RemoteLink { status, task }
    }

    pub fn stop(&self) {
        self.task.abort();
        self.status.connected.store(false, Ordering::Relaxed);
        self.status.phones.store(0, Ordering::Relaxed);
    }
}

impl Drop for RemoteLink {
    fn drop(&mut self) {
        self.stop();
    }
}

/// http(s)://host[:port][/path] -> ws(s)://host[:port][/path]/ws?room=..&role=mac
pub fn ws_url(relay_url: &str, room: &str) -> String {
    let u = relay_url.trim().trim_end_matches('/');
    let u = if let Some(r) = u.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = u.strip_prefix("http://") {
        format!("ws://{r}")
    } else if u.starts_with("ws://") || u.starts_with("wss://") {
        u.to_string()
    } else {
        format!("ws://{u}")
    };
    format!("{u}/ws?room={room}&role=mac")
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The JSON a phone should see for an event, or None if it is not forwarded.
pub fn event_for_phone(e: &Event) -> Option<Value> {
    let v = serde_json::to_value(e).ok()?;
    let t = v.get("type")?.as_str()?;
    FORWARDED.contains(&t).then_some(v)
}

struct Shared {
    rt: Arc<Runtime>,
    emit: Emit,
    /// Events of the run in progress, replayed to a phone that joins late.
    replay: Mutex<VecDeque<Value>>,
    seen: Mutex<(VecDeque<String>, HashSet<String>)>,
}

impl Shared {
    fn record(&self, v: &Value) {
        let mut r = self.replay.lock().unwrap();
        if v["type"] == "run_started" {
            r.clear();
        }
        r.push_back(v.clone());
        while r.len() > REPLAY_MAX {
            r.pop_front();
        }
    }

    /// True the first time a message id is seen (blocks replayed frames).
    fn fresh(&self, id: &str) -> bool {
        let mut g = self.seen.lock().unwrap();
        if g.1.contains(id) {
            return false;
        }
        g.0.push_back(id.to_string());
        g.1.insert(id.to_string());
        if g.0.len() > SEEN_MAX {
            if let Some(old) = g.0.pop_front() {
                g.1.remove(&old);
            }
        }
        true
    }
}

async fn run(rt: Arc<Runtime>, url: String, pairing: Pairing, emit: Emit, status: Arc<LinkStatus>) {
    let key = derive_key(&pairing.secret);
    let shared = Arc::new(Shared { rt: rt.clone(), emit, replay: Default::default(), seen: Default::default() });
    let mut events = rt.subscribe();
    let mut backoff = Duration::from_secs(1);
    loop {
        match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok((ws, _)) => {
                backoff = Duration::from_secs(1);
                status.connected.store(true, Ordering::Relaxed);
                session(ws, &key, &shared, &mut events, &status).await;
                status.connected.store(false, Ordering::Relaxed);
                status.phones.store(0, Ordering::Relaxed);
            }
            Err(_) => {}
        }
        // Back off, but keep recording events so a late phone can catch up.
        let sleep = tokio::time::sleep(backoff);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                ev = events.recv() => if let Ok(e) = ev { if let Some(v) = event_for_phone(&e) { shared.record(&v); } },
            }
        }
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn session(ws: Ws, key: &[u8; 32], shared: &Arc<Shared>, events: &mut broadcast::Receiver<Event>, status: &LinkStatus) {
    let (mut sink, mut stream) = ws.split();
    let (otx, mut orx) = mpsc::unbounded_channel::<Value>();
    let mut keepalive = tokio::time::interval(Duration::from_secs(25));
    keepalive.tick().await;
    let mut last_rx = std::time::Instant::now();
    loop {
        tokio::select! {
            frame = stream.next() => {
                let Some(Ok(msg)) = frame else { break };
                last_rx = std::time::Instant::now();
                match msg {
                    Message::Text(t) => {
                        let t = t.as_str();
                        if t.starts_with('{') {
                            // A note from the relay itself (who is connected).
                            if let Ok(v) = serde_json::from_str::<Value>(t) {
                                if v["relay"] == "peers" {
                                    status.phones.store(v["phones"].as_u64().unwrap_or(0) as usize, Ordering::Relaxed);
                                }
                            }
                        } else if let Ok(plain) = open(key, AAD_PHONE_TO_MAC, t) {
                            if let Ok(v) = serde_json::from_slice::<Value>(&plain) {
                                handle(shared, v, &otx);
                            }
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            Some(v) = orx.recv() => {
                if sink.send(Message::Text(seal(key, AAD_MAC_TO_PHONE, v.to_string().as_bytes()).into())).await.is_err() { break; }
            }
            ev = events.recv() => {
                if let Ok(e) = ev {
                    if let Some(v) = event_for_phone(&e) {
                        shared.record(&v);
                        if sink.send(Message::Text(seal(key, AAD_MAC_TO_PHONE, v.to_string().as_bytes()).into())).await.is_err() { break; }
                    }
                }
            }
            _ = keepalive.tick() => {
                if last_rx.elapsed() > Duration::from_secs(90) { break; }
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
            }
        }
    }
}

fn chat_title(task: &str) -> String {
    let t: String = task.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "New task".into(),
    }
}

fn err(code: &str, message: &str) -> Value {
    json!({"type": "error", "code": code, "message": message})
}

fn state(rt: &Runtime) -> Value {
    let s = rt.settings();
    json!({
        "type": "state",
        "running": rt.is_running(),
        "active": rt.active_run().map(|(run_id, chat_id)| json!({"run_id": run_id, "chat_id": chat_id})),
        "chats": rt.store.list_chats(5).unwrap_or_default(),
        "practice": s.practice,
        "always_ask": s.always_ask,
    })
}

/// Act on one decrypted phone message; replies go to `out`.
fn handle(sh: &Arc<Shared>, msg: Value, out: &mpsc::UnboundedSender<Value>) {
    let ts = msg["ts"].as_i64().unwrap_or(0);
    let id = msg["id"].as_str().unwrap_or("");
    if id.is_empty() || (now_ms() - ts).abs() > CLOCK_SLACK_MS {
        let _ = out.send(err("clock", "Message refused: check that your phone's clock is right."));
        return;
    }
    if !sh.fresh(id) {
        return;
    }
    let rt = &sh.rt;
    match msg["type"].as_str().unwrap_or("") {
        "hello" => {
            let _ = out.send(state(rt));
            if rt.is_running() {
                for v in sh.replay.lock().unwrap().iter() {
                    let _ = out.send(v.clone());
                }
            }
        }
        "run" => {
            let task = msg["task"].as_str().unwrap_or("").trim().to_string();
            if task.is_empty() {
                let _ = out.send(err("empty", "Type what you want done."));
            } else if rt.is_running() {
                let _ = out.send(err("busy", "Marsmelo is already working on something. Stop it first."));
            } else {
                let chat = match msg["chat_id"].as_i64() {
                    Some(c) => Ok(c),
                    None => rt.store.create_chat(&chat_title(&task)).map(|c| c.id),
                };
                match chat {
                    Ok(chat_id) => {
                        let (rt2, emit, out2) = (rt.clone(), sh.emit.clone(), out.clone());
                        tokio::spawn(async move {
                            if let Err(e) = rt2.run_task(&task, Some(chat_id), emit).await {
                                let _ = out2.send(err("failed", &format!("{e:#}")));
                            }
                        });
                        let _ = out.send(json!({"type": "started", "chat_id": chat_id}));
                    }
                    Err(e) => {
                        let _ = out.send(err("failed", &format!("{e:#}")));
                    }
                }
            }
        }
        "control" => match serde_json::from_value::<Control>(msg["c"].clone()) {
            Ok(c) => {
                if !rt.control(c) {
                    let _ = out.send(err("idle", "Nothing is running."));
                }
            }
            Err(_) => {
                let _ = out.send(err("bad", "Unknown control."));
            }
        },
        "chats" => {
            let _ = out.send(json!({"type": "chats", "chats": rt.store.list_chats(30).unwrap_or_default()}));
        }
        "messages" => {
            let Some(chat_id) = msg["chat_id"].as_i64() else { return };
            let all = rt.store.messages(chat_id).unwrap_or_default();
            let skip = all.len().saturating_sub(30);
            let mut v = serde_json::to_value(&all[skip..]).unwrap_or(json!([]));
            // Keep one frame well under the relay's 256 KB limit.
            if let Some(a) = v.as_array_mut() {
                for m in a {
                    if let Some(c) = m["content"].as_str() {
                        if c.chars().count() > 4000 {
                            m["content"] = json!(c.chars().take(4000).collect::<String>() + "…");
                        }
                    }
                }
            }
            let _ = out.send(json!({"type": "messages", "chat_id": chat_id, "messages": v}));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_urls() {
        assert_eq!(ws_url("http://127.0.0.1:8787/", "R"), "ws://127.0.0.1:8787/ws?room=R&role=mac");
        assert_eq!(ws_url("https://x.trycloudflare.com", "R"), "wss://x.trycloudflare.com/ws?room=R&role=mac");
        assert_eq!(ws_url("host:1", "R"), "ws://host:1/ws?room=R&role=mac");
    }

    #[test]
    fn chatty_events_are_not_forwarded() {
        assert!(event_for_phone(&Event::Cursor { x: 1.0, y: 2.0, phase: mm_core::events::CursorPhase::Move }).is_none());
        assert!(event_for_phone(&Event::Text { text: "a".into() }).is_none());
        assert!(event_for_phone(&Event::Screen { app: "a".into(), window: None, elements: 1, ms: 1 }).is_none());
        assert!(event_for_phone(&Event::Thinking { round: 1 }).is_none());
        let v = event_for_phone(&Event::Confirm { id: 3, reason: "send".into(), seconds: 3 }).unwrap();
        assert_eq!(v["type"], "confirm");
        assert!(event_for_phone(&Event::Say { text: "hi".into() }).is_some());
        assert!(event_for_phone(&Event::Resumed).is_some());
    }

    #[test]
    fn titles() {
        assert_eq!(chat_title("  open safari now please and go to apple dot com"), "Open safari now please and go to apple");
        assert_eq!(chat_title(""), "New task");
    }
}
