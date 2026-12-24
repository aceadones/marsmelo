//! Drives the MCP server over a pipe with fake requests: initialize, tools/list, every tool,
//! a gated action, the stale-fence refusal, and Stop. Runs on the practice desktop, so no real
//! app is touched, with a fake of the Marsmelo app standing in for the confirmation pill.

use mm_core::applink::{AppLink, BoxFuture, ConfirmRequest, Confirmation};
use mm_core::mcp_server::MarsmeloTools;
use mm_core::Runtime;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

/// The app, as far as the server can tell.
#[derive(Default)]
struct FakeApp {
    answers: Mutex<VecDeque<Confirmation>>,
    asked: Mutex<Vec<ConfirmRequest>>,
    drawn: Mutex<Vec<Value>>,
    cleared: AtomicU32,
    /// Never answer (the person has not looked yet).
    hold: bool,
    withdrawn: Arc<AtomicU32>,
    /// Runs while the question is up.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

struct Withdraw(Arc<AtomicU32>);
impl Drop for Withdraw {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl AppLink for FakeApp {
    fn reachable(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
    fn confirm(&self, req: ConfirmRequest) -> BoxFuture<'_, Confirmation> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(req);
            if let Some(f) = self.meanwhile.lock().unwrap().take() {
                f();
            }
            if self.hold {
                let _w = Withdraw(self.withdrawn.clone());
                std::future::pending::<()>().await;
            }
            self.answers.lock().unwrap().pop_front().unwrap_or(Confirmation::Declined)
        })
    }
    fn draw(&self, shapes: Vec<Value>) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.drawn.lock().unwrap().extend(shapes);
            Ok(())
        })
    }
    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            self.cleared.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

struct Client {
    w: WriteHalf<DuplexStream>,
    r: tokio::io::Lines<BufReader<ReadHalf<DuplexStream>>>,
    next: u64,
    rt: Arc<Runtime>,
    app: Arc<FakeApp>,
}

async fn start(app: FakeApp, demo: bool) -> Client {
    let dir = std::env::temp_dir().join(format!("mm-proto-{}-{}", std::process::id(), rand_tag()));
    std::fs::create_dir_all(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let rt = Runtime::open_without_keychain(&dir).unwrap();
    let mut s = rt.settings();
    s.practice = true;
    if demo {
        s.provider = "demo".into();
    }
    let app = Arc::new(app);
    let tools = MarsmeloTools::new(rt.clone()).with_link(app.clone()).with_settings(s);
    let (client, server) = tokio::io::duplex(1 << 20);
    let (sr, sw) = tokio::io::split(server);
    tokio::spawn(mm_mcp::serve("marsmelo", "test", Arc::new(tools), sr, sw));
    let (cr, cw) = tokio::io::split(client);
    Client { w: cw, r: BufReader::new(cr).lines(), next: 1, rt, app }
}

fn rand_tag() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    N.fetch_add(1, Ordering::SeqCst)
}

impl Client {
    async fn send(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next;
        self.next += 1;
        let line = format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.w.write_all(line.as_bytes()).await.unwrap();
        id
    }
    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.r.next_line()).await.expect("server answered").unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }
    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        let v = self.read().await;
        assert_eq!(v["id"], id);
        v
    }
    /// A tool call: (is_error, the JSON in the first text block, content blocks).
    async fn tool(&mut self, name: &str, args: Value) -> (bool, Value, Vec<Value>) {
        let v = self.rpc("tools/call", json!({"name": name, "arguments": args})).await;
        assert!(v["error"].is_null(), "{v}");
        let content = v["result"]["content"].as_array().unwrap().clone();
        let text = content[0]["text"].as_str().unwrap();
        // Observe answers are a JSON line, a blank line, then the element list.
        let first = text.lines().next().unwrap_or("");
        (v["result"]["isError"].as_bool().unwrap(), serde_json::from_str(first).unwrap_or_else(|_| json!({"text": text})), content)
    }
    async fn observe(&mut self) -> (String, Value, String) {
        let v = self.rpc("tools/call", json!({"name": "marsmelo_observe", "arguments": {}})).await;
        let text = v["result"]["content"][0]["text"].as_str().unwrap().to_string();
        let meta: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        (meta["fence"].as_str().unwrap().to_string(), meta, text)
    }
}

fn id_of(list: &str, label: &str) -> u64 {
    let line = list.lines().find(|l| l.contains(&format!("\"{label}\""))).unwrap_or_else(|| panic!("{label} not in\n{list}"));
    line[1..line.find(']').unwrap()].parse().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn initialize_and_list_every_tool() {
    let mut c = start(FakeApp::default(), false).await;
    let init = c.rpc("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}})).await;
    assert_eq!(init["result"]["serverInfo"]["name"], "marsmelo");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"].as_str().unwrap().contains("marsmelo_observe"));
    let list = c.rpc("tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "marsmelo_observe", "marsmelo_read_screen", "marsmelo_press", "marsmelo_set_text", "marsmelo_click", "marsmelo_type_text",
        "marsmelo_key", "marsmelo_scroll", "marsmelo_open_app", "marsmelo_open_url", "marsmelo_annotate", "marsmelo_run_task",
        "marsmelo_status", "marsmelo_stop", "marsmelo_resume",
    ] {
        assert!(names.contains(&n), "missing {n}");
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        assert!(t["description"].as_str().unwrap().len() > 10);
        assert!(t["annotations"].is_object());
    }
    assert_eq!(c.rpc("tools/call", json!({"name": "press_everything"})).await["error"]["code"], -32602);
}

#[tokio::test(flavor = "multi_thread")]
async fn observe_gives_a_fence_the_list_and_no_overlay_in_the_picture() {
    let mut c = start(FakeApp::default(), false).await;
    let (fence, meta, text) = c.observe().await;
    assert!(fence.ends_with(".0.1"));
    assert_eq!(meta["app"], "Mail");
    assert_eq!(meta["mode"], "practice");
    assert!(text.contains("\"New Message\""));
    // Practice has no screen to photograph: the answer says so instead of failing.
    assert!(meta["image_error"].is_string());
    let (err, rs, _) = c.tool("marsmelo_read_screen", json!({})).await;
    assert!(!err);
    assert!(rs["fence"].as_str().unwrap().ends_with(".0.2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_action_tool_does_its_one_thing() {
    let mut c = start(FakeApp::default(), false).await;
    let (fence, _, list) = c.observe().await;
    let new_msg = id_of(&list, "New Message");
    let (err, v, _) = c.tool("marsmelo_press", json!({"id": new_msg, "fence": fence})).await;
    assert!(!err, "{v}");
    assert_eq!(v["status"], "done");

    let (fence, _, list) = c.observe().await;
    let (to, subject) = (id_of(&list, "To:"), id_of(&list, "Subject:"));
    for (tool, args) in [
        ("marsmelo_set_text", json!({"id": to, "text": "sam@example.com", "fence": fence})),
        ("marsmelo_click", json!({"id": subject, "fence": fence})),
        ("marsmelo_type_text", json!({"text": "Lunch"})),
        ("marsmelo_key", json!({"combo": "cmd+shift+n"})),
        ("marsmelo_scroll", json!({"direction": "down", "amount": 2})),
        ("marsmelo_open_app", json!({"name": "Notes"})),
        ("marsmelo_open_url", json!({"url": "example.com"})),
    ] {
        let (err, v, _) = c.tool(tool, args).await;
        assert!(!err, "{tool}: {v}");
        assert_eq!(v["status"], "done", "{tool}");
    }
    let log = c.rt.practice_log();
    for want in ["key cmd+shift+n", "open app Notes", "open url https://example.com", "type Lunch", "scroll 0,-160"] {
        assert!(log.iter().any(|l| l == want), "{want} not in {log:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn coordinates_need_a_fence_and_a_changed_screen_refuses_them() {
    let mut c = start(FakeApp::default(), false).await;
    let (fence, _, _) = c.observe().await;
    let (err, v, _) = c.tool("marsmelo_click", json!({"x": 290, "y": 130})).await;
    assert!(err);
    assert_eq!(v["status"], "fence_required");
    // New Message is at 250,120 90x28.
    let (err, v, _) = c.tool("marsmelo_click", json!({"x": 290, "y": 130, "fence": fence})).await;
    assert!(!err, "{v}");
    assert!(c.rt.practice_log().iter().any(|l| l == "press New Message"));
    // The compose window is open now: the same coordinates, same fence, must not land.
    let (err, v, _) = c.tool("marsmelo_click", json!({"x": 290, "y": 130, "fence": fence})).await;
    assert!(err);
    assert_eq!(v["status"], "stale");
    assert_eq!(c.rt.practice_log().iter().filter(|l| *l == "press New Message").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_observation_retires_the_older_fence() {
    let mut c = start(FakeApp::default(), false).await;
    let (old, _, list) = c.observe().await;
    let (new, _, _) = c.observe().await;
    let id = id_of(&list, "New Message");
    let (err, v, _) = c.tool("marsmelo_press", json!({"id": id, "fence": old})).await;
    assert!(err);
    assert!(v["reason"].as_str().unwrap().contains("newer"), "{v}");
    let (err, _, _) = c.tool("marsmelo_press", json!({"id": id, "fence": new})).await;
    assert!(!err);
}

async fn open_compose(c: &mut Client) -> (String, String) {
    let (fence, _, list) = c.observe().await;
    let id = id_of(&list, "New Message");
    c.tool("marsmelo_press", json!({"id": id, "fence": fence})).await;
    let (fence, _, list) = c.observe().await;
    (fence, list)
}

#[tokio::test(flavor = "multi_thread")]
async fn send_waits_for_the_person_and_each_answer_is_honoured() {
    let app = FakeApp::default();
    app.answers.lock().unwrap().extend([Confirmation::Declined, Confirmation::Unavailable("The Marsmelo app is not running.".into()), Confirmation::Approved]);
    let mut c = start(app, false).await;
    let (fence, list) = open_compose(&mut c).await;
    let send = id_of(&list, "Send");

    let (err, v, _) = c.tool("marsmelo_press", json!({"id": send, "fence": fence})).await;
    assert!(err);
    assert_eq!(v["status"], "declined");
    assert!(c.rt.practice_sent().is_empty());

    let (err, v, _) = c.tool("marsmelo_press", json!({"id": send, "fence": fence})).await;
    assert!(err);
    assert_eq!(v["status"], "needs_confirmation");
    assert!(c.rt.practice_sent().is_empty(), "nobody could be asked: nothing was sent");

    let (err, v, _) = c.tool("marsmelo_press", json!({"id": send, "fence": fence})).await;
    assert!(!err, "{v}");
    assert_eq!(c.rt.practice_sent().len(), 1);

    let asked = c.app.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|a| a.needs_click), "an agent's request never auto-proceeds on a countdown");
    assert!(asked[0].reason.contains("send"), "{}", asked[0].reason);
    assert!(asked[0].id >= 1_000_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_send_shortcut_is_gated_like_the_button() {
    let mut c = start(FakeApp::default(), false).await;
    let (err, v, _) = c.tool("marsmelo_key", json!({"combo": "cmd+return"})).await;
    assert!(err);
    assert_eq!(v["status"], "declined");
    assert!(!c.rt.practice_log().iter().any(|l| l.contains("cmd+return")), "the shortcut never ran");
}

/// What was approved is the shortcut on the screen that was there, not on whatever is in front later.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_shortcut_does_not_run_on_another_screen() {
    let app = FakeApp::default();
    app.answers.lock().unwrap().extend([Confirmation::Approved, Confirmation::Approved]);
    let mut c = start(app, false).await;
    let (rt, mut s) = (c.rt.clone(), c.rt.settings());
    s.practice = true;
    *c.app.meanwhile.lock().unwrap() = Some(Box::new(move || rt.desktop(&s).open_url("https://example.com").unwrap()));
    let (err, v, _) = c.tool("marsmelo_key", json!({"combo": "cmd+return"})).await;
    assert!(err);
    assert_eq!(v["status"], "stale", "{v}");
    assert!(!c.rt.practice_log().iter().any(|l| l.contains("cmd+return")));
    // The same with nothing changing goes ahead.
    let (err, v, _) = c.tool("marsmelo_key", json!({"combo": "cmd+return"})).await;
    assert!(!err, "{v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn annotate_draws_on_the_app_overlay_and_an_empty_list_clears() {
    let mut c = start(FakeApp::default(), false).await;
    let (fence, _, list) = c.observe().await;
    let id = id_of(&list, "New Message");
    let (err, v, _) = c.tool("marsmelo_annotate", json!({"fence": fence, "shapes": [{"kind": "circle", "id": id}, {"kind": "label", "id": id, "text": "Start here"}]})).await;
    assert!(!err, "{v}");
    assert_eq!(v["status"], "shown");
    let drawn = c.app.drawn.lock().unwrap().clone();
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0]["kind"], "circle");
    assert_eq!(drawn[0]["ttl_ms"], 8000);
    let (err, v, _) = c.tool("marsmelo_annotate", json!({"shapes": []})).await;
    assert!(!err);
    assert_eq!(v["status"], "cleared");
    assert_eq!(c.app.cleared.load(Ordering::SeqCst), 1);
    let (err, v, _) = c.tool("marsmelo_annotate", json!({"shapes": [{"kind": "circle", "id": 9999}]})).await;
    assert!(err);
    assert_eq!(v["status"], "bad_arguments");
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_arguments_are_refused_before_anything_runs() {
    let mut c = start(FakeApp::default(), false).await;
    for (tool, args) in [
        ("marsmelo_press", json!({})),
        ("marsmelo_press", json!({"id": -1})),
        ("marsmelo_set_text", json!({"id": 1})),
        ("marsmelo_key", json!({"combo": ""})),
        ("marsmelo_scroll", json!({"direction": "sideways"})),
        ("marsmelo_click", json!({"x": 1})),
        ("marsmelo_run_task", json!({"task": "  "})),
    ] {
        let (err, v, _) = c.tool(tool, args.clone()).await;
        assert!(err, "{tool} {args}");
        assert_eq!(v["status"], "bad_arguments", "{tool}");
    }
    assert!(c.rt.practice_log().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_task_runs_and_reports_back() {
    let mut c = start(FakeApp::default(), true).await;
    let (err, v, _) = c.tool("marsmelo_run_task", json!({"task": "open New Message", "wait_seconds": 30})).await;
    assert!(v["status"] == "finished" || v["status"] == "running", "{v}");
    let _ = err;
    let (_, st, _) = c.tool("marsmelo_status", json!({})).await;
    assert_eq!(st["state"], "ready");
    assert_eq!(st["mode"], "practice");
    assert_eq!(st["app_running"], true);
    assert!(st["run"]["task"].as_str().unwrap().contains("New Message"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_answers_at_once_even_while_a_confirmation_is_pending_and_blocks_until_resume() {
    let mut c = start(FakeApp { hold: true, ..Default::default() }, false).await;
    let (fence, list) = open_compose(&mut c).await;
    let send = id_of(&list, "Send");
    // The person has not answered: the press waits on them.
    let pending = c.send("tools/call", json!({"name": "marsmelo_press", "arguments": {"id": send, "fence": fence}})).await;
    for _ in 0..200 {
        if !c.app.asked.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(c.app.asked.lock().unwrap().len(), 1);
    let (_, st, _) = c.tool("marsmelo_status", json!({})).await;
    assert!(st["waiting_for_person"].as_str().unwrap().contains("send"));

    let t0 = Instant::now();
    let stop = c.send("tools/call", json!({"name": "marsmelo_stop", "arguments": {}})).await;
    // Two answers come back: the stop's, and the press that was waiting (now ended).
    let mut ack = None;
    let (mut stop_reply, mut press_reply) = (Value::Null, Value::Null);
    for _ in 0..2 {
        let m = c.read().await;
        if m["id"] == stop {
            ack = Some(t0.elapsed());
            stop_reply = m;
        } else {
            press_reply = m;
        }
    }
    let ack = ack.unwrap();
    assert!(ack < Duration::from_millis(500), "stop acknowledged in {ack:?}");
    println!("stop acknowledged in {:.2} ms (round trip over the pipe, while a confirmation was pending)", ack.as_secs_f64() * 1000.0);
    let body: Value = serde_json::from_str(stop_reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["status"], "stopped");
    println!("server-side: {} ms", body["stopped_in_ms"]);

    // The pending press ends as stopped, its question is withdrawn, and nothing was sent.
    assert_eq!(press_reply["id"], pending);
    assert_eq!(press_reply["result"]["isError"], true);
    assert!(press_reply["result"]["content"][0]["text"].as_str().unwrap().contains("stopped"));
    assert_eq!(c.app.withdrawn.load(Ordering::SeqCst), 1);
    assert!(c.rt.practice_sent().is_empty());

    // Everything is refused until the person says go on; status and resume still answer.
    for (tool, args) in [("marsmelo_observe", json!({})), ("marsmelo_press", json!({"id": send, "fence": fence})), ("marsmelo_key", json!({"combo": "esc"}))] {
        let (err, v, _) = c.tool(tool, args).await;
        assert!(err);
        assert_eq!(v["status"], "stopped", "{tool}");
    }
    let (_, st, _) = c.tool("marsmelo_status", json!({})).await;
    assert_eq!(st["state"], "stopped");
    let (err, v, _) = c.tool("marsmelo_resume", json!({})).await;
    assert!(!err);
    assert_eq!(v["status"], "resumed");
    // The fence from before the stop is dead; a fresh observation works.
    let (err, v, _) = c.tool("marsmelo_press", json!({"id": send, "fence": fence})).await;
    assert!(err);
    assert_eq!(v["status"], "stale");
    let (fresh, _, _) = c.observe().await;
    assert!(fresh.contains(".2."), "generation moved on twice: {fresh}");
}
