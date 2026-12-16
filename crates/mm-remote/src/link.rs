//! The Mac's end of the phone link: connects to the relay as `role=mac`,
//! decrypts what phones send, acts on it, and forwards run events back.

use crate::crypto::{AAD_MAC_TO_PHONE, AAD_PHONE_TO_MAC, derive_key, join_proof, open, seal};
use crate::pairing::Pairing;
use futures_util::{SinkExt, StreamExt};
use mm_core::Runtime;
use mm_core::agent::Emit;
use mm_core::events::{Control, Event};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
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
const CLOCK_SLACK_MS: u64 = 5 * 60 * 1000;
/// Hard cap on remembered message ids. Ids are only forgotten once they are too old to be
/// accepted anyway; at the cap new messages are refused rather than old ids evicted.
const SEEN_CAP: usize = 50_000;
/// Phone sessions whose last sequence number is remembered.
const SEQ_CAP: usize = 256;
/// Plain JSON bigger than this never goes out (base64 + the relay's 256 KiB frame limit).
pub const MAX_PLAIN: usize = 150_000;
/// Budget for the chat history a phone asks for.
const HISTORY_BYTES: usize = 100_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct LinkStatus {
    connected: AtomicBool,
    phones: AtomicUsize,
    error: Mutex<Option<String>>,
}

impl LinkStatus {
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
    pub fn phones(&self) -> usize {
        self.phones.load(Ordering::Relaxed)
    }
    /// Why the relay or the network last refused us, if it did.
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
    fn set_error(&self, e: Option<String>) {
        *self.error.lock().unwrap() = e;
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
        let url = ws_url(relay_url);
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

/// http(s)://host[:port][/path] -> ws(s)://host[:port][/path]/ws
/// (room, role and proof travel in the first frame, never in the URL).
pub fn ws_url(relay_url: &str) -> String {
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
    format!("{u}/ws")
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

/// Message ids already acted on, kept exactly as long as they could still pass the clock
/// check (so replay protection covers the whole window and nothing is evicted early).
#[derive(Default)]
struct Seen {
    ids: HashMap<String, u64>,
    last_sweep: i64,
}

impl Seen {
    /// True the first time `id` is seen. `ts` must already be within the clock window.
    fn fresh(&mut self, id: &str, ts: i64, now: i64) -> bool {
        if self.ids.contains_key(id) {
            return false;
        }
        if self.ids.len() >= SEEN_CAP / 2 && now.abs_diff(self.last_sweep) >= 1000 {
            self.last_sweep = now;
            self.ids.retain(|_, exp| *exp as i64 > now);
        }
        if self.ids.len() >= SEEN_CAP {
            return false;
        }
        // Acceptable until ts + slack; a second of margin.
        let exp = (ts.saturating_add(CLOCK_SLACK_MS as i64 + 1000)).max(now) as u64;
        self.ids.insert(id.to_string(), exp);
        true
    }
}

struct Shared {
    rt: Arc<Runtime>,
    emit: Emit,
    /// Events of the run in progress, replayed to a phone that joins late.
    replay: Mutex<VecDeque<Value>>,
    seen: Mutex<Seen>,
    /// Last sequence number per phone session.
    seqs: Mutex<HashMap<String, u64>>,
    /// Random per link: replaying a command captured before a restart gets "stale_session".
    msid: String,
    /// Our own increasing counter on every frame we send.
    mseq: AtomicU64,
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

    /// True if `seq` is higher than any seen from this phone session (and remembers it).
    fn advance(&self, psid: &str, seq: u64) -> bool {
        let mut g = self.seqs.lock().unwrap();
        if let Some(last) = g.get_mut(psid) {
            if seq <= *last {
                return false;
            }
            *last = seq;
            return true;
        }
        if g.len() >= SEQ_CAP
            && let Some(k) = g.keys().next().cloned()
        {
            g.remove(&k);
        }
        g.insert(psid.to_string(), seq);
        true
    }

    /// Stamp, serialise and bound a message for the wire. Anything too big becomes an error.
    fn wire(&self, mut v: Value) -> String {
        v["ts"] = json!(now_ms());
        v["msid"] = json!(self.msid);
        v["mseq"] = json!(self.mseq.fetch_add(1, Ordering::Relaxed) + 1);
        let mut text = v.to_string();
        if text.len() > MAX_PLAIN {
            let mut e = err("too_big", "That was too large to send to your phone.");
            if let Some(to) = v.get("to") {
                e["to"] = to.clone();
            }
            e["ts"] = v["ts"].clone();
            e["msid"] = v["msid"].clone();
            e["mseq"] = v["mseq"].clone();
            text = e.to_string();
        }
        text
    }
}

fn random_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

async fn run(rt: Arc<Runtime>, url: String, pairing: Pairing, emit: Emit, status: Arc<LinkStatus>) {
    let key = derive_key(&pairing.secret);
    let join = json!({
        "relay": "join",
        "room": pairing.room,
        "role": "mac",
        "proof": join_proof(&pairing.secret, &pairing.room, "mac"),
        "register": {"phone": join_proof(&pairing.secret, &pairing.room, "phone")},
    })
    .to_string();
    let shared = Arc::new(Shared {
        rt: rt.clone(),
        emit,
        replay: Default::default(),
        seen: Default::default(),
        seqs: Default::default(),
        msid: random_id(),
        mseq: AtomicU64::new(0),
    });
    let mut events = rt.subscribe();
    let mut backoff = Duration::from_secs(1);
    loop {
        match tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url.as_str())).await {
            Ok(Ok((ws, _))) => {
                backoff = Duration::from_secs(1);
                session(ws, &key, &join, &shared, &mut events, &status).await;
                status.connected.store(false, Ordering::Relaxed);
                status.phones.store(0, Ordering::Relaxed);
            }
            Ok(Err(e)) => status.set_error(Some(format!("Could not reach the relay: {e}"))),
            Err(_) => status.set_error(Some("Could not reach the relay: timed out".into())),
        }
        // Back off, but keep recording events so a late phone can catch up.
        let sleep = tokio::time::sleep(backoff);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                ev = events.recv() => if let Ok(e) = ev && let Some(v) = event_for_phone(&e) { shared.record(&v); },
            }
        }
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn denial_text(reason: &str) -> String {
    match reason {
        "full" => "The relay says this pairing already has a Mac connected. Another Marsmelo may be using it; use New pairing.".into(),
        "proof" => "The relay refused this pairing's proof (a different Mac set this room up first). Use New pairing.".into(),
        "busy" => "The relay is full right now. Trying again soon.".into(),
        other => format!("The relay refused the connection ({other})."),
    }
}

async fn write(sink: &mut futures_util::stream::SplitSink<Ws, Message>, m: Message) -> bool {
    matches!(tokio::time::timeout(WRITE_TIMEOUT, sink.send(m)).await, Ok(Ok(())))
}

async fn session(ws: Ws, key: &[u8; 32], join: &str, shared: &Arc<Shared>, events: &mut broadcast::Receiver<Event>, status: &LinkStatus) {
    let (mut sink, mut stream) = ws.split();
    if !write(&mut sink, Message::Text(join.to_string().into())).await {
        return;
    }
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
                            // A note from the relay itself (it never forwards one from a client).
                            if let Ok(v) = serde_json::from_str::<Value>(t) {
                                if v["relay"] == "peers" {
                                    status.connected.store(true, Ordering::Relaxed);
                                    status.set_error(None);
                                    status.phones.store(v["phones"].as_u64().unwrap_or(0) as usize, Ordering::Relaxed);
                                } else if v["relay"] == "denied" {
                                    status.set_error(Some(denial_text(v["reason"].as_str().unwrap_or("denied"))));
                                    break;
                                }
                            }
                        } else if let Ok(plain) = open(key, AAD_PHONE_TO_MAC, t)
                            && let Ok(v) = serde_json::from_slice::<Value>(&plain)
                        {
                            handle(shared, v, &otx);
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            Some(v) = orx.recv() => {
                if !write(&mut sink, Message::Text(seal(key, AAD_MAC_TO_PHONE, shared.wire(v).as_bytes()).into())).await { break; }
            }
            ev = events.recv() => match ev {
                Ok(e) => if let Some(v) = event_for_phone(&e) {
                    shared.record(&v);
                    if !write(&mut sink, Message::Text(seal(key, AAD_MAC_TO_PHONE, shared.wire(v).as_bytes()).into())).await { break; }
                },
                // We missed events: tell the phones to ask for a fresh snapshot.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if !write(&mut sink, Message::Text(seal(key, AAD_MAC_TO_PHONE, shared.wire(json!({"type": "resync"})).as_bytes()).into())).await { break; }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = keepalive.tick() => {
                if last_rx.elapsed() > Duration::from_secs(90) { break; }
                if !write(&mut sink, Message::Ping(Vec::new().into())).await { break; }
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

/// Address a reply to one phone session; only that phone acts on it.
fn to(mut v: Value, psid: &str) -> Value {
    v["to"] = json!(psid);
    v
}

fn state(rt: &Runtime, msid: &str) -> Value {
    let s = rt.settings();
    json!({
        "type": "state",
        "msid": msid,
        "running": rt.is_running(),
        "active": rt.active_run().map(|(run_id, chat_id)| json!({"run_id": run_id, "chat_id": chat_id})),
        "chats": rt.store.list_chats(5).unwrap_or_default(),
        "practice": s.practice,
        "always_ask": s.always_ask,
    })
}

fn valid_psid(s: &str) -> bool {
    (16..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Keep a chat history reply under `budget` bytes: long messages are cut, then the oldest dropped.
fn fit_messages(mut msgs: Vec<Value>, budget: usize) -> Vec<Value> {
    for m in &mut msgs {
        if let Some(c) = m["content"].as_str()
            && (c.chars().count() > 4000 || c.len() > 12_000)
        {
            let mut cut: String = c.chars().take(4000).collect();
            while cut.len() > 12_000 {
                cut.pop();
            }
            m["content"] = json!(cut + "…");
        }
    }
    let mut total: usize = msgs.iter().map(|m| m.to_string().len() + 1).sum();
    let mut drop = 0;
    while total > budget && drop < msgs.len() {
        total -= msgs[drop].to_string().len() + 1;
        drop += 1;
    }
    msgs.split_off(drop)
}

/// Act on one decrypted phone message; replies go to `out`.
fn handle(sh: &Arc<Shared>, msg: Value, out: &mpsc::UnboundedSender<Value>) {
    handle_at(sh, msg, out, now_ms())
}

fn handle_at(sh: &Arc<Shared>, msg: Value, out: &mpsc::UnboundedSender<Value>, now: i64) {
    let psid = msg["psid"].as_str().unwrap_or("");
    let id = msg["id"].as_str().unwrap_or("");
    let seq = msg["seq"].as_u64().unwrap_or(0);
    let ts = msg["ts"].as_i64().unwrap_or(0);
    if !valid_psid(psid) || id.is_empty() || id.len() > 64 || seq == 0 {
        return; // not a message from a current phone build
    }
    let reply = |v: Value| {
        let _ = out.send(to(v, psid));
    };
    if now.abs_diff(ts) > CLOCK_SLACK_MS {
        reply(err("clock", "Message refused: check that your phone's clock is right."));
        return;
    }
    if !sh.seen.lock().unwrap().fresh(id, ts, now) {
        return; // replayed
    }
    if !sh.advance(psid, seq) {
        return; // replayed or reordered
    }
    let rt = &sh.rt;
    let ty = msg["type"].as_str().unwrap_or("");
    if ty != "hello" && msg["msid"].as_str() != Some(sh.msid.as_str()) {
        // Sent for an earlier Mac session: do not act, hand over the new session id.
        reply(err("stale_session", "Reconnecting to your Mac…"));
        reply(state(rt, &sh.msid));
        return;
    }
    match ty {
        "hello" => {
            reply(state(rt, &sh.msid));
            if rt.is_running() {
                for v in sh.replay.lock().unwrap().iter() {
                    reply(v.clone());
                }
            }
        }
        "run" => {
            let task = msg["task"].as_str().unwrap_or("").trim().to_string();
            if task.is_empty() {
                reply(err("empty", "Type what you want done."));
            } else if rt.is_running() {
                reply(err("busy", "Marsmelo is already working on something. Stop it first."));
            } else {
                let chat = match msg["chat_id"].as_i64() {
                    Some(c) => Ok(c),
                    None => rt.store.create_chat(&chat_title(&task)).map(|c| c.id),
                };
                match chat {
                    Ok(chat_id) => {
                        let (rt2, emit, out2, psid2) = (rt.clone(), sh.emit.clone(), out.clone(), psid.to_string());
                        tokio::spawn(async move {
                            if let Err(e) = rt2.run_task_from(mm_core::RunOrigin::Phone, &task, Some(chat_id), emit, None).await {
                                let _ = out2.send(to(err("failed", &format!("{e:#}")), &psid2));
                            }
                        });
                        reply(json!({"type": "started", "chat_id": chat_id}));
                    }
                    Err(e) => reply(err("failed", &format!("{e:#}"))),
                }
            }
        }
        "control" => {
            // A control only ever applies to the run it was issued for.
            let Some(run_id) = msg["run_id"].as_i64() else {
                reply(err("stale_run", "That control did not say which task it is for."));
                return;
            };
            match serde_json::from_value::<Control>(msg["c"].clone()) {
                Ok(c) => {
                    if !rt.control_for_run(run_id, c) {
                        reply(err("stale_run", "That task is not running any more."));
                    }
                }
                Err(_) => reply(err("bad", "Unknown control.")),
            }
        }
        "chats" => reply(json!({"type": "chats", "chats": rt.store.list_chats(30).unwrap_or_default()})),
        "messages" => {
            let Some(chat_id) = msg["chat_id"].as_i64() else { return };
            let all = rt.store.messages(chat_id).unwrap_or_default();
            let skip = all.len().saturating_sub(30);
            let v: Vec<Value> = all[skip..].iter().filter_map(|m| serde_json::to_value(m).ok()).collect();
            reply(json!({"type": "messages", "chat_id": chat_id, "messages": fit_messages(v, HISTORY_BYTES)}));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_urls() {
        assert_eq!(ws_url("http://127.0.0.1:8787/"), "ws://127.0.0.1:8787/ws");
        assert_eq!(ws_url("https://x.trycloudflare.com"), "wss://x.trycloudflare.com/ws");
        assert_eq!(ws_url("host:1"), "ws://host:1/ws");
    }

    #[test]
    fn chatty_events_are_not_forwarded() {
        assert!(event_for_phone(&Event::Cursor { x: 1.0, y: 2.0, phase: mm_core::events::CursorPhase::Move }).is_none());
        assert!(event_for_phone(&Event::Text { text: "a".into() }).is_none());
        assert!(event_for_phone(&Event::Screen { app: "a".into(), window: None, elements: 1, ms: 1 }).is_none());
        assert!(event_for_phone(&Event::Thinking { round: 1 }).is_none());
        let v = event_for_phone(&Event::Confirm { id: 3, reason: "send".into(), seconds: 3, needs_click: false, action: String::new() }).unwrap();
        assert_eq!(v["type"], "confirm");
        assert!(event_for_phone(&Event::Say { text: "hi".into() }).is_some());
        assert!(event_for_phone(&Event::Resumed).is_some());
    }

    #[test]
    fn seen_set_covers_the_whole_window_and_never_evicts_early() {
        let now = 1_000_000_000_000i64;
        let mut s = Seen::default();
        assert!(s.fresh("first", now, now));
        // Thousands of later ids (far more than the old 1,024 FIFO) never push "first" out.
        for i in 0..5000 {
            assert!(s.fresh(&format!("id{i}"), now + i, now + i));
        }
        assert!(!s.fresh("first", now, now + 10_000), "replay inside the window is refused");
        // Once the window has passed the id is forgotten (it would fail the clock check anyway).
        let later = now + CLOCK_SLACK_MS as i64 + 5000;
        let mut big = Seen::default();
        for i in 0..SEEN_CAP / 2 {
            assert!(big.fresh(&format!("old{i}"), now, now));
        }
        assert!(big.fresh("new", later, later), "expired ids are swept to make room");
        assert!(big.ids.len() < 10, "{}", big.ids.len());
        // At the cap, new ids are refused instead of evicting live ones.
        let mut full = Seen::default();
        for i in 0..SEEN_CAP {
            assert!(full.fresh(&format!("x{i}"), now, now), "{i}");
        }
        assert!(!full.fresh("one-too-many", now, now));
        assert!(!full.fresh("x0", now, now));
    }

    #[test]
    fn extreme_timestamps_do_not_overflow() {
        let now = now_ms();
        assert!(now.abs_diff(i64::MIN) > CLOCK_SLACK_MS);
        assert!(now.abs_diff(i64::MAX) > CLOCK_SLACK_MS);
        let mut s = Seen::default();
        assert!(s.fresh("a", i64::MAX, now));
    }

    #[test]
    fn history_frames_stay_small() {
        let big = "é".repeat(4000);
        let msgs: Vec<Value> = (0..30).map(|i| json!({"role": "user", "content": format!("{i}{big}")})).collect();
        let fit = fit_messages(msgs, HISTORY_BYTES);
        let total: usize = fit.iter().map(|m| m.to_string().len()).sum();
        assert!(total <= HISTORY_BYTES, "{total}");
        assert!(!fit.is_empty());
        // The newest survive.
        assert!(fit.last().unwrap()["content"].as_str().unwrap().starts_with("29"));
    }

    #[test]
    fn titles() {
        assert_eq!(chat_title("  open safari now please and go to apple dot com"), "Open safari now please and go to apple");
        assert_eq!(chat_title(""), "New task");
    }
}
