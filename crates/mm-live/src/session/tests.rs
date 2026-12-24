//! Session driver tests against a fake WebSocket server: the real adapters, the real driver,
//! no network and no audio hardware. (Nothing here talks to a real service.)

use super::*;
use crate::{GeminiAdapter, OpenAiAdapter, OpenRouterAdapter};
use serde_json::json;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use tokio::net::TcpListener;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

// ------------------------------------------------------------------ fake server

struct Server {
    listener: TcpListener,
    url: String,
    auth: Arc<Mutex<Option<(String, String)>>>,
}

struct Conn {
    ws: WebSocketStream<tokio::net::TcpStream>,
}

impl Server {
    async fn bind() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        Server { listener, url, auth: Arc::new(Mutex::new(None)) }
    }
    async fn accept(&self) -> Conn {
        let (s, _) = tokio::time::timeout(Duration::from_secs(5), self.listener.accept()).await.expect("client never connected").unwrap();
        let auth = self.auth.clone();
        let ws = tokio_tungstenite::accept_hdr_async(s, move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
            let h = |n: &str| req.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
            *auth.lock().unwrap() = Some((h("authorization").unwrap_or_default(), h("x-goog-api-key").unwrap_or_default()));
            Ok(resp)
        })
        .await
        .unwrap();
        Conn { ws }
    }
}

impl Conn {
    async fn recv(&mut self) -> Value {
        loop {
            let m = tokio::time::timeout(Duration::from_secs(5), self.ws.next()).await.expect("timed out waiting for the client").expect("client hung up").unwrap();
            match m {
                Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
                Message::Binary(b) => return serde_json::from_slice(&b).unwrap(),
                _ => continue,
            }
        }
    }
    /// Next message for which `pick` returns something; everything before it is dropped.
    async fn recv_where<T>(&mut self, mut pick: impl FnMut(&Value) -> Option<T>) -> T {
        loop {
            let v = self.recv().await;
            if let Some(t) = pick(&v) {
                return t;
            }
        }
    }
    async fn send(&mut self, v: Value) {
        self.ws.send(Message::text(v.to_string())).await.unwrap();
    }
    /// Gemini sends JSON in binary frames.
    async fn send_binary(&mut self, v: Value) {
        self.ws.send(Message::binary(v.to_string().into_bytes())).await.unwrap();
    }
    async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}

// ------------------------------------------------------------------ fake client side

#[derive(Default)]
struct FakeSink {
    played: Mutex<Vec<Vec<u8>>>,
    flushes: AtomicUsize,
    playing: AtomicBool,
    played_ms: AtomicU64,
}
impl AudioSink for FakeSink {
    fn play(&self, pcm: &[u8]) {
        self.played.lock().unwrap().push(pcm.to_vec());
    }
    fn flush(&self) {
        self.flushes.fetch_add(1, Ordering::SeqCst);
        self.playing.store(false, Ordering::SeqCst);
    }
    fn playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }
    fn played_ms(&self) -> u64 {
        self.played_ms.load(Ordering::SeqCst)
    }
}

/// Every grab is a different picture, unless `same` is set.
struct FakeFrames {
    n: AtomicUsize,
    same: bool,
}
impl FrameSource for FakeFrames {
    fn grab(&self) -> Option<Vec<u8>> {
        let n = if self.same { 0 } else { self.n.fetch_add(1, Ordering::SeqCst) };
        Some(vec![0xff, 0xd8, n as u8, (n >> 8) as u8, 1, 2, 3, 4, 5, 6, 7, 8, 9])
    }
}

#[derive(Default)]
struct FakeHost {
    calls: Mutex<Vec<(String, Value)>>,
    over: AtomicBool,
    /// "cancelled", "cut in", "ended", in order.
    told: Mutex<Vec<&'static str>>,
}
#[async_trait]
impl ToolHost for FakeHost {
    fn cancelled(&self) {
        self.told.lock().unwrap().push("cancelled");
    }
    fn person_cut_in(&self) {
        self.told.lock().unwrap().push("cut in");
    }
    async fn call(&self, name: &str, args: Value) -> (bool, String) {
        self.calls.lock().unwrap().push((name.to_string(), args));
        if name == "key" { (false, "blocked by a rule".into()) } else { (true, format!("{name} worked")) }
    }
    fn hung_up(&self) {
        self.over.store(true, Ordering::SeqCst);
        self.told.lock().unwrap().push("ended");
    }
}

struct Rig {
    mic: mpsc::UnboundedSender<Vec<u8>>,
    cmd: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedReceiver<LiveEvent>,
    sink: Arc<FakeSink>,
    host: Arc<FakeHost>,
    done: tokio::task::JoinHandle<String>,
}

fn quick() -> Options {
    Options {
        frame_every: Some(Duration::from_millis(120)),
        keepalive: Duration::from_secs(60),
        setup_timeout: Duration::from_secs(3),
        backoff: vec![Duration::from_millis(20), Duration::from_millis(20), Duration::from_millis(20)],
        ..Options::default()
    }
}

fn start(adapter: Box<dyn Adapter>, opts: Options, same_frames: bool) -> Rig {
    let (mic_tx, mic) = mpsc::unbounded_channel();
    let (cmd_tx, commands) = mpsc::unbounded_channel();
    let (events_tx, events) = mpsc::unbounded_channel();
    let sink = Arc::new(FakeSink::default());
    let host = Arc::new(FakeHost::default());
    let cfg = SessionConfig {
        system: "You are Marsmelo.".into(),
        tools: vec![ToolDecl { name: "press".into(), description: "Press".into(), parameters: json!({"type": "object", "properties": {"id": {"type": "integer"}}, "required": ["id"]}) }],
        model: None,
        voice: None,
    };
    let parts = SessionParts { adapter, cfg, opts, mic, frames: Arc::new(FakeFrames { n: AtomicUsize::new(0), same: same_frames }), host: host.clone(), sink: sink.clone(), events: events_tx, commands, stats: Arc::new(Stats::default()) };
    Rig { mic: mic_tx, cmd: cmd_tx, events, sink, host, done: tokio::spawn(run(parts)) }
}

/// A 40 ms chunk at 16 kHz of a steady tone at the given amplitude.
fn tone(amp: i16) -> Vec<u8> {
    (0..640).flat_map(|i| (if i % 2 == 0 { amp } else { -amp }).to_le_bytes()).collect()
}

fn events_so_far(rig: &mut Rig) -> Vec<LiveEvent> {
    let mut v = vec![];
    while let Ok(e) = rig.events.try_recv() {
        v.push(e);
    }
    v
}

async fn wait_event(rig: &mut Rig, pick: impl Fn(&LiveEvent) -> bool) -> LiveEvent {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let e = rig.events.recv().await.expect("session ended");
            if pick(&e) {
                return e;
            }
        }
    })
    .await
    .expect("event never came")
}

async fn gemini_ready(server: &Server) -> Conn {
    let mut c = server.accept().await;
    let setup = c.recv().await;
    assert!(setup.get("setup").is_some(), "first message must be the setup: {setup}");
    c.send_binary(json!({"setupComplete": {}})).await;
    c
}

// ------------------------------------------------------------------ Gemini

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gemini_setup_then_audio_chunks_with_the_key_in_a_header() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("g-key").with_url(&server.url)), quick(), false);
    let mut c = server.accept().await;
    let setup = c.recv().await;
    assert_eq!(setup["setup"]["model"], "models/gemini-live-1");
    assert_eq!(setup["setup"]["tools"][0]["functionDeclarations"][0]["name"], "press");
    assert_eq!(server.auth.lock().unwrap().clone().unwrap().1, "g-key");
    // Nothing else may be sent before the service says setupComplete.
    rig.mic.send(tone(8000)).unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(200), c.recv()).await.is_err());
    c.send_binary(json!({"setupComplete": {}})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    let chunk = tone(8000);
    rig.mic.send(chunk.clone()).unwrap();
    let a = c.recv_where(|v| v["realtimeInput"]["audio"].is_object().then(|| v["realtimeInput"]["audio"].clone())).await;
    assert_eq!(a["mimeType"], "audio/pcm;rate=16000");
    assert_eq!(a["data"], crate::adapter::b64(&chunk));
    rig.cmd.send(Command::End).unwrap();
    assert_eq!(rig.done.await.unwrap(), "ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gemini_frames_go_out_at_the_set_cadence_and_unchanged_screens_are_skipped() {
    let server = Server::bind().await;
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), false);
    let mut c = gemini_ready(&server).await;
    let t0 = Instant::now();
    let mut stamps = vec![];
    while stamps.len() < 4 {
        c.recv_where(|v| v["realtimeInput"]["video"]["mimeType"].as_str().filter(|m| *m == "image/jpeg").map(|_| ())).await;
        stamps.push(t0.elapsed());
    }
    // 120 ms apart (allow some slack either way), and only a handful in half a second.
    for w in stamps.windows(2) {
        let gap = w[1] - w[0];
        assert!(gap >= Duration::from_millis(80) && gap <= Duration::from_millis(400), "gap {gap:?}");
    }
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();

    // The same picture again and again is sent once.
    let server = Server::bind().await;
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), true);
    let mut c = gemini_ready(&server).await;
    c.recv_where(|v| v["realtimeInput"]["video"].is_object().then_some(())).await;
    // Anything else that arrives in the next 500 ms must not be a second frame.
    let until = Instant::now() + Duration::from_millis(500);
    while let Ok(v) = tokio::time::timeout(until.saturating_duration_since(Instant::now()), c.recv()).await {
        assert!(v["realtimeInput"]["video"].is_null(), "an unchanged screen was sent twice");
    }
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gemini_tool_call_round_trip_and_spoken_reply() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), false);
    let mut c = gemini_ready(&server).await;
    c.send_binary(json!({"toolCall": {"functionCalls": [
        {"id": "c1", "name": "press", "args": {"id": 7}},
        {"id": "c2", "name": "key", "args": {"combo": "cmd+q"}}]}}))
        .await;
    let resp = c.recv_where(|v| v.get("toolResponse").map(|t| t["functionResponses"].clone())).await;
    assert_eq!(resp[0]["id"], "c1");
    assert_eq!(resp[0]["name"], "press");
    assert_eq!(resp[0]["response"]["output"], "press worked");
    assert_eq!(resp[1]["id"], "c2");
    assert_eq!(resp[1]["response"]["error"], "blocked by a rule", "a refused call goes back as an error");
    let calls = rig.host.calls.lock().unwrap().clone();
    assert_eq!(calls[0], ("press".to_string(), json!({"id": 7})));
    assert_eq!(calls[1].0, "key");
    wait_event(&mut rig, |e| matches!(e, LiveEvent::ToolDone { name, ok: true } if name == "press")).await;
    // The model answers with speech and words.
    c.send_binary(json!({"serverContent": {"modelTurn": {"parts": [{"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": "AQID"}}]},
                         "outputTranscription": {"text": "Pressed it."}}}))
        .await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::Transcript { who: "marsmelo", text } if text == "Pressed it.")).await;
    assert_eq!(rig.sink.played.lock().unwrap().clone(), vec![vec![1u8, 2, 3]]);
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withdrawn_tool_call_gets_no_answer() {
    struct Slow;
    #[async_trait]
    impl ToolHost for Slow {
        async fn call(&self, _n: &str, _a: Value) -> (bool, String) {
            tokio::time::sleep(Duration::from_millis(300)).await;
            (true, "late".into())
        }
    }
    let server = Server::bind().await;
    let (mic_tx, mic) = mpsc::unbounded_channel();
    let (cmd_tx, commands) = mpsc::unbounded_channel();
    let (events_tx, _events) = mpsc::unbounded_channel();
    let parts = SessionParts {
        adapter: Box::new(GeminiAdapter::new("k").with_url(&server.url)),
        cfg: SessionConfig::default(),
        opts: Options { frame_every: Some(Duration::from_secs(60)), ..quick() },
        mic,
        frames: Arc::new(FakeFrames { n: AtomicUsize::new(0), same: true }),
        host: Arc::new(Slow),
        sink: Arc::new(FakeSink::default()),
        events: events_tx,
        commands,
        stats: Arc::new(Stats::default()),
    };
    let done = tokio::spawn(run(parts));
    let mut c = gemini_ready(&server).await;
    c.send(json!({"toolCall": {"functionCalls": [{"id": "gone", "name": "press", "args": {"id": 1}}]}})).await;
    c.send(json!({"toolCallCancellation": {"ids": ["gone"]}})).await;
    let until = Instant::now() + Duration::from_millis(700);
    while let Ok(v) = tokio::time::timeout(until.saturating_duration_since(Instant::now()), c.recv()).await {
        assert!(v.get("toolResponse").is_none(), "a cancelled call must not be answered: {v}");
    }
    drop(mic_tx);
    cmd_tx.send(Command::End).unwrap();
    done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawn_calls_and_the_end_of_the_call_reach_the_host() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), Options { frame_every: Some(Duration::from_secs(60)), ..quick() }, true);
    let mut c = gemini_ready(&server).await;
    c.send(json!({"toolCallCancellation": {"ids": ["x"]}})).await;
    let host = rig.host.clone();
    let told = move || host.told.lock().unwrap().clone();
    for _ in 0..100 {
        if !told().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(told(), vec!["cancelled"]);
    rig.cmd.send(Command::End).unwrap();
    (&mut rig.done).await.unwrap();
    let mut told = told();
    told.dedup();
    assert_eq!(told, vec!["cancelled", "ended"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn barge_in_cuts_playback_at_once_and_sends_what_was_held_back() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), Options { frame_every: Some(Duration::from_secs(60)), ..quick() }, true);
    let mut c = gemini_ready(&server).await;
    c.recv_where(|v| v["realtimeInput"]["video"].is_object().then_some(())).await;
    // The model is talking: quiet echo is replaced by silence.
    rig.sink.playing.store(true, Ordering::SeqCst);
    rig.sink.played_ms.store(700, Ordering::SeqCst);
    rig.mic.send(tone(500)).unwrap();
    let sent = c.recv_where(|v| v["realtimeInput"]["audio"]["data"].as_str().map(String::from)).await;
    let sent = crate::adapter::unb64(&sent).unwrap();
    assert!(sent.len() == 1280 && sent.iter().all(|b| *b == 0), "echo must go out as silence");
    assert_eq!(rig.sink.flushes.load(Ordering::SeqCst), 0);
    // The person speaks up (3 loud chunks): playback is cut before the service says anything.
    let loud = tone(12000);
    for _ in 0..3 {
        rig.mic.send(loud.clone()).unwrap();
    }
    let e = wait_event(&mut rig, |e| matches!(e, LiveEvent::Interrupted { .. })).await;
    assert_eq!(e, LiveEvent::Interrupted { local: true });
    assert_eq!(rig.sink.flushes.load(Ordering::SeqCst), 1);
    assert_eq!(*rig.host.told.lock().unwrap(), vec!["cut in"], "waiting actions hear about it at once");
    // Their first words (held as possible echo) and the loud chunk reach the model: silence first, then speech.
    let mut speech = 0;
    while speech < 3 {
        let d = c.recv_where(|v| v["realtimeInput"]["audio"]["data"].as_str().map(String::from)).await;
        if crate::adapter::unb64(&d).unwrap() == loud {
            speech += 1;
        }
    }
    // The service also noticing the interruption does not flush twice for nothing.
    c.send_binary(json!({"serverContent": {"interrupted": true}})).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.sink.flushes.load(Ordering::SeqCst) >= 2, "a server interruption flushes too");
    assert_eq!(events_so_far(&mut rig).iter().filter(|e| matches!(e, LiveEvent::Interrupted { .. })).count(), 0, "no second interrupted event when nothing was playing");
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_interruption_while_speaking_flushes_and_says_so() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), true);
    let mut c = gemini_ready(&server).await;
    rig.sink.playing.store(true, Ordering::SeqCst);
    c.send_binary(json!({"serverContent": {"interrupted": true}})).await;
    let e = wait_event(&mut rig, |e| matches!(e, LiveEvent::Interrupted { .. })).await;
    assert_eq!(e, LiveEvent::Interrupted { local: false });
    assert_eq!(rig.sink.flushes.load(Ordering::SeqCst), 1);
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mute_stops_the_audio_and_unmute_resumes_it() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), Options { frame_every: Some(Duration::from_secs(60)), ..quick() }, true);
    let mut c = gemini_ready(&server).await;
    c.recv_where(|v| v["realtimeInput"]["video"].is_object().then_some(())).await;
    rig.cmd.send(Command::Mute(true)).unwrap();
    wait_event(&mut rig, |e| matches!(e, LiveEvent::Muted { on: true })).await;
    c.recv_where(|v| (v["realtimeInput"]["audioStreamEnd"] == true).then_some(())).await;
    for _ in 0..5 {
        rig.mic.send(tone(9000)).unwrap();
    }
    rig.cmd.send(Command::Text("marker".into())).unwrap();
    // Everything up to the marker must contain no audio.
    loop {
        let v = c.recv().await;
        assert!(v["realtimeInput"]["audio"].is_null(), "audio was sent while muted: {v}");
        if v["realtimeInput"]["text"] == "marker" {
            break;
        }
    }
    rig.cmd.send(Command::Mute(false)).unwrap();
    wait_event(&mut rig, |e| matches!(e, LiveEvent::Muted { on: false })).await;
    rig.mic.send(tone(9000)).unwrap();
    c.recv_where(|v| v["realtimeInput"]["audio"].is_object().then_some(())).await;
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_socket_reconnects_with_the_resume_token() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), false);
    let mut c = gemini_ready(&server).await;
    c.send_binary(json!({"sessionResumptionUpdate": {"newHandle": "handle-1", "resumable": true}})).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    c.close().await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "reconnecting", .. })).await;
    let mut c2 = server.accept().await;
    let setup = c2.recv().await;
    assert_eq!(setup["setup"]["sessionResumption"]["handle"], "handle-1", "the second setup must carry the resume token");
    c2.send_binary(json!({"setupComplete": {}})).await;
    let e = wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", detail: Some(_) })).await;
    assert_eq!(e, LiveEvent::State { state: "connected", detail: Some("reconnected".into()) });
    // The fresh connection gets a fresh frame even though the picture never changed.
    c2.recv_where(|v| v["realtimeInput"]["video"].is_object().then_some(())).await;
    rig.cmd.send(Command::End).unwrap();
    assert_eq!(rig.done.await.unwrap(), "ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_go_away_notice_reconnects() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), true);
    let mut c = gemini_ready(&server).await;
    c.send_binary(json!({"goAway": {"timeLeft": "5s"}})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "reconnecting", .. })).await;
    let _c2 = gemini_ready(&server).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", detail: Some(_) })).await;
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_gives_up_after_the_retries_run_out() {
    // A port nobody listens on.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    drop(l);
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(url)), quick(), true);
    let reason = tokio::time::timeout(Duration::from_secs(10), &mut rig.done).await.expect("must end").unwrap();
    assert!(reason.contains("Could not reach"), "{reason}");
    let evs = events_so_far(&mut rig);
    assert!(evs.iter().any(|e| matches!(e, LiveEvent::Error { fatal: true, .. })));
    assert!(matches!(evs.last(), Some(LiveEvent::Ended { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_setup_ends_the_session_with_the_reason() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("bad").with_url(&server.url)), quick(), true);
    let mut c = server.accept().await;
    c.recv().await;
    c.send_binary(json!({"error": {"message": "API key not valid."}})).await;
    let reason = tokio::time::timeout(Duration::from_secs(5), &mut rig.done).await.unwrap().unwrap();
    assert_eq!(reason, "API key not valid.");
    assert!(events_so_far(&mut rig).iter().any(|e| matches!(e, LiveEvent::Error { fatal: true, message } if message == "API key not valid.")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mic_dying_ends_the_call() {
    let server = Server::bind().await;
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), true);
    let _c = gemini_ready(&server).await;
    assert!(!rig.host.over.load(Ordering::SeqCst));
    drop(rig.mic);
    let reason = tokio::time::timeout(Duration::from_secs(5), rig.done).await.unwrap().unwrap();
    assert_eq!(reason, "The microphone stopped.");
    assert!(rig.host.over.load(Ordering::SeqCst), "whoever ends the call, the running step is told");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_socket_gets_a_little_silence() {
    let server = Server::bind().await;
    let opts = Options { keepalive: Duration::from_millis(250), frame_every: Some(Duration::from_secs(60)), ..quick() };
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), opts, true);
    let mut c = gemini_ready(&server).await;
    c.recv_where(|v| v["realtimeInput"]["video"].is_object().then_some(())).await;
    let d = c.recv_where(|v| v["realtimeInput"]["audio"]["data"].as_str().map(String::from)).await;
    assert!(crate::adapter::unb64(&d).unwrap().iter().all(|b| *b == 0));
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

// ------------------------------------------------------------------ OpenAI Realtime

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openai_session_update_audio_frames_tools_and_barge_in() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(OpenAiAdapter::new("sk-test", None).with_url(format!("{}/v1/realtime", server.url))), quick(), false);
    let mut c = server.accept().await;
    assert_eq!(server.auth.lock().unwrap().clone().unwrap().0, "Bearer sk-test");
    let setup = c.recv().await;
    assert_eq!(setup["type"], "session.update");
    assert_eq!(setup["session"]["tools"][0]["name"], "press");
    c.send(json!({"type": "session.created", "session": {}})).await;
    c.send(json!({"type": "session.updated", "session": {}})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;

    // Mic audio.
    let chunk = tone(8000);
    rig.mic.send(chunk.clone()).unwrap();
    let a = c.recv_where(|v| (v["type"] == "input_audio_buffer.append").then(|| v["audio"].clone())).await;
    assert_eq!(a, crate::adapter::b64(&chunk));

    // Frames: each is an image item, and the next one deletes the previous.
    let first = c.recv_where(|v| (v["type"] == "conversation.item.create" && v["item"]["content"][0]["type"] == "input_image").then(|| v["item"]["id"].clone())).await;
    assert_eq!(first, "frame_1");
    let del = c.recv_where(|v| (v["type"] == "conversation.item.delete").then(|| v["item_id"].clone())).await;
    assert_eq!(del, "frame_1");

    // A function call comes with response.done; its result goes back, then the model is asked to go on.
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [
        {"type": "function_call", "call_id": "call_9", "name": "press", "arguments": "{\"id\": 3}"}]}}))
        .await;
    let out = c.recv_where(|v| (v["item"]["type"] == "function_call_output").then(|| v["item"].clone())).await;
    assert_eq!(out["call_id"], "call_9");
    assert!(out["output"].as_str().unwrap().contains("press worked"));
    c.recv_where(|v| (v["type"] == "response.create").then_some(())).await;
    assert_eq!(rig.host.calls.lock().unwrap()[0], ("press".to_string(), json!({"id": 3})));

    // Speech arrives, then the person talks over it: the playing item is cut at what was heard.
    let pcm = vec![0u8; 9600]; // 200 ms at 24 kHz
    c.send(json!({"type": "response.output_audio.delta", "item_id": "item_5", "content_index": 0, "delta": crate::adapter::b64(&pcm)})).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.sink.played.lock().unwrap().len(), 1);
    rig.sink.playing.store(true, Ordering::SeqCst);
    rig.sink.played_ms.store(120, Ordering::SeqCst);
    c.send(json!({"type": "input_audio_buffer.speech_started", "audio_start_ms": 5, "item_id": "item_6"})).await;
    let cut = c.recv_where(|v| (v["type"] == "conversation.item.truncate").then(|| v.clone())).await;
    assert_eq!(cut["item_id"], "item_5");
    assert_eq!(cut["audio_end_ms"], 120);
    assert!(rig.sink.flushes.load(Ordering::SeqCst) >= 1);

    rig.cmd.send(Command::End).unwrap();
    assert_eq!(rig.done.await.unwrap(), "ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openai_reconnects_with_a_new_session_update() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(OpenAiAdapter::new("k", None).with_url(format!("{}/v1/realtime", server.url))), quick(), true);
    let mut c = server.accept().await;
    c.recv().await;
    c.send(json!({"type": "session.updated"})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    c.close().await;
    let mut c2 = server.accept().await;
    assert_eq!(c2.recv().await["type"], "session.update");
    c2.send(json!({"type": "session.updated"})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", detail: Some(_) })).await;
    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

// ------------------------------------------------------------------ OpenRouter

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openrouter_session_ignores_keepalives_and_answers_tool_calls() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(OpenRouterAdapter::new("or-key", None).with_url(format!("{}/api/alpha/realtime", server.url))), quick(), true);
    let mut c = server.accept().await;
    assert_eq!(server.auth.lock().unwrap().clone().unwrap().0, "Bearer or-key");
    let setup = c.recv().await;
    assert!(setup["session"]["audio"]["input"].get("transcription").is_none());
    c.send(json!({"type": "openrouter.keepalive"})).await;
    c.send(json!({"type": "session.updated"})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [
        {"type": "function_call", "call_id": "call_1", "name": "press", "arguments": "{\"id\": 2}"}]}}))
        .await;
    let out = c.recv_where(|v| (v["item"]["type"] == "function_call_output").then(|| v["item"]["call_id"].clone())).await;
    assert_eq!(out, "call_1");
    // A fatal error from OpenRouter ends the call with its words.
    c.send(json!({"type": "error", "error": {"code": "budget_exhausted", "message": "Out of credit."}})).await;
    let reason = tokio::time::timeout(Duration::from_secs(5), &mut rig.done).await.unwrap().unwrap();
    assert_eq!(reason, "Out of credit.");
}

// ------------------------------------------------------------------ quiet mode

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_mode_drops_preambles_and_reports_but_speaks_answers() {
    let server = Server::bind().await;
    let opts = Options { quiet: true, observe: vec!["look".into()], ..quick() };
    let mut rig = start(Box::new(OpenRouterAdapter::new("or-key", None).with_url(format!("{}/api/alpha/realtime", server.url))), opts, true);
    let mut c = server.accept().await;
    c.recv().await;
    c.send(json!({"type": "session.updated"})).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    let say = |item: &str, words: &str| {
        (
            json!({"type": "response.output_audio.delta", "item_id": item, "content_index": 0, "delta": crate::adapter::b64(&[1u8; 480])}),
            json!({"type": "response.output_audio_transcript.delta", "item_id": item, "delta": words}),
        )
    };

    // "Open Claude": a preamble, the call, then a report. None of it is heard.
    let (a, t) = say("i1", "Okay, I'll pull that up for you.");
    c.send(a).await;
    c.send(t).await;
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [
        {"type": "function_call", "call_id": "call_1", "name": "press", "arguments": "{\"id\": 2}"}]}}))
        .await;
    c.recv_where(|v| (v["type"] == "response.create").then_some(())).await;
    let (a, t) = say("i2", "Claude is open now. What do you want to do there?");
    c.send(a).await;
    c.send(t).await;
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [{"type": "message"}]}})).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(rig.sink.played.lock().unwrap().is_empty(), "nothing is said after doing something");

    // "What's on my screen?": it looks, then answers. The answer is heard.
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [
        {"type": "function_call", "call_id": "call_2", "name": "look", "arguments": "{}"}]}}))
        .await;
    c.recv_where(|v| (v["type"] == "response.create").then_some(())).await;
    let (a, t) = say("i3", "You're in Spotify on Liked Songs. Nothing needs your attention.");
    c.send(a).await;
    c.send(t).await;
    c.send(json!({"type": "response.done", "response": {"status": "completed", "output": [{"type": "message"}]}})).await;
    tokio::time::timeout(Duration::from_secs(3), async {
        while rig.sink.played.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the answer is played");
    assert_eq!(rig.sink.played.lock().unwrap().len(), 1);

    rig.cmd.send(Command::End).unwrap();
    rig.done.await.unwrap();
}

// ------------------------------------------------------------------ hanging up when the network is bad

/// Hang up and say how long that took.
async fn hang_up(rig: Rig) -> (String, Duration) {
    let t = std::time::Instant::now();
    rig.cmd.send(Command::End).unwrap();
    let reason = tokio::time::timeout(Duration::from_secs(4), rig.done).await.expect("End must end the call").unwrap();
    (reason, t.elapsed())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_works_when_the_other_side_stops_reading() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), quick(), true);
    let _conn = gemini_ready(&server).await; // stays open, but nobody reads from it any more
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    // Far more than the system buffers, so that a send cannot finish.
    for _ in 0..40 {
        rig.mic.send(vec![1u8; 1 << 20]).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (reason, took) = hang_up(rig).await;
    assert_eq!(reason, "ended");
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_works_while_connecting_and_between_tries() {
    // The address answers but never finishes the handshake.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", l.local_addr().unwrap());
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(url)), quick(), true);
    let _held = l.accept().await.unwrap();
    let (reason, took) = hang_up(rig).await;
    assert!(reason == "ended" && took < Duration::from_secs(1), "{reason} {took:?}");
    // Nothing listens at all: it waits before the next try.
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", gone.local_addr().unwrap());
    drop(gone);
    let rig = start(Box::new(GeminiAdapter::new("k").with_url(url)), Options { backoff: vec![Duration::from_secs(30)], ..quick() }, true);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (reason, took) = hang_up(rig).await;
    assert!(reason == "ended" && took < Duration::from_secs(1), "{reason} {took:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mute_and_typed_words_count_while_it_reconnects() {
    let server = Server::bind().await;
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), Options { backoff: vec![Duration::from_millis(400); 3], ..quick() }, true);
    let c = gemini_ready(&server).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    c.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.cmd.send(Command::Mute(true)).unwrap();
    wait_event(&mut rig, |e| matches!(e, LiveEvent::Muted { on: true })).await;
    rig.mic.send(tone(3000)).unwrap(); // said after pressing Mute: nobody may hear it
    rig.cmd.send(Command::Text("typed while away".into())).unwrap();
    let mut c2 = gemini_ready(&server).await;
    let first = c2.recv_where(|v| (v["realtimeInput"]["audio"].is_object() || v["realtimeInput"]["text"].is_string()).then(|| v.clone())).await;
    assert_eq!(first["realtimeInput"]["text"], "typed while away");
    rig.cmd.send(Command::End).unwrap();
    assert_eq!(rig.done.await.unwrap(), "ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_that_goes_dead_is_noticed() {
    let server = Server::bind().await;
    let opts = Options { ping_every: Duration::from_millis(80), ..quick() };
    let mut rig = start(Box::new(GeminiAdapter::new("k").with_url(&server.url)), opts.clone(), true);
    let mut c = gemini_ready(&server).await;
    // Reading answers the pings; then nothing comes back any more, without the socket closing.
    let _ = tokio::time::timeout(Duration::from_millis(400), async { loop { c.recv().await; } }).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "reconnecting", .. })).await;
    // A service that never answers pings is not taken for dead.
    let _silent = gemini_ready(&server).await;
    wait_event(&mut rig, |e| matches!(e, LiveEvent::State { state: "connected", .. })).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!events_so_far(&mut rig).iter().any(|e| matches!(e, LiveEvent::State { .. })));
    rig.cmd.send(Command::End).unwrap();
    assert_eq!(rig.done.await.unwrap(), "ended");
}
