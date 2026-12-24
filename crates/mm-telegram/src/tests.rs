//! Tests against a local mock of the Telegram Bot API (no real network).

use super::*;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use mm_core::events::RunStatus;
use std::sync::Mutex as StdMutex;

const TOKEN: &str = "123:TESTTOKEN";

#[derive(Default)]
struct Mock {
    updates: StdMutex<Vec<Value>>,
    sent: StdMutex<Vec<Value>>,
    answered: StdMutex<Vec<Value>>,
    next_id: StdMutex<i64>,
}

impl Mock {
    fn push(&self, mut u: Value) {
        let mut id = self.next_id.lock().unwrap();
        *id += 1;
        u["update_id"] = json!(*id);
        self.updates.lock().unwrap().push(u);
    }
    fn say(&self, chat: i64, text: &str) {
        self.push(json!({"message": {"chat": {"id": chat, "type": "private", "first_name": "Amal"}, "date": chrono::Utc::now().timestamp(), "text": text}}));
    }
    fn press(&self, chat: i64, data: &str) {
        self.push(json!({"callback_query": {"id": "cb1", "data": data, "from": {"id": chat}, "message": {"chat": {"id": chat, "type": "private"}}}}));
    }
    fn texts(&self) -> Vec<String> {
        self.sent.lock().unwrap().iter().map(|m| m["text"].as_str().unwrap_or("").to_string()).collect()
    }
}

async fn handler(State(m): State<Arc<Mock>>, Path((bot, method)): Path<(String, String)>, Json(body): Json<Value>) -> Json<Value> {
    if bot != format!("bot{TOKEN}") {
        return Json(json!({"ok": false, "description": "Unauthorized"}));
    }
    match method.as_str() {
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let take = || {
                let mut u = m.updates.lock().unwrap();
                u.retain(|x| x["update_id"].as_i64().unwrap_or(0) >= offset);
                u.clone()
            };
            let mut out = take();
            if out.is_empty() {
                tokio::time::sleep(Duration::from_millis(60)).await; // a short "long poll"
                out = take();
            }
            Json(json!({"ok": true, "result": out}))
        }
        "sendMessage" => {
            m.sent.lock().unwrap().push(body);
            Json(json!({"ok": true, "result": {}}))
        }
        "answerCallbackQuery" => {
            m.answered.lock().unwrap().push(body);
            Json(json!({"ok": true, "result": true}))
        }
        _ => Json(json!({"ok": false, "description": "unknown method"})),
    }
}

async fn serve() -> (Arc<Mock>, String) {
    let mock = Arc::new(Mock::default());
    let app = Router::new().route("/{bot}/{method}", post(handler)).with_state(mock.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (mock, url)
}

fn practice_rt() -> Arc<Runtime> {
    let rt = Runtime::open_in_memory().unwrap();
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "demo".into();
    s.mouse_speed = "instant".into();
    s.confirm_seconds = 1;
    s.learn = false;
    rt.save_settings(&s).unwrap();
    rt
}

struct Rig {
    mock: Arc<Mock>,
    rt: Arc<Runtime>,
    svc: Arc<TelegramService>,
    mirrored: Arc<StdMutex<Vec<Event>>>,
}

async fn rig() -> Rig {
    rig_with(PairPolicy::default()).await
}

async fn rig_with(pair: PairPolicy) -> Rig {
    let (mock, url) = serve().await;
    let rt = practice_rt();
    let mirrored = Arc::new(StdMutex::new(vec![]));
    let m2 = mirrored.clone();
    let cfg = Config { api_base: url, poll_secs: 1, step_interval: Duration::from_millis(50), max_age_secs: 600, pair };
    let svc = TelegramService::with(rt.clone(), Arc::new(move |e| m2.lock().unwrap().push(e)), cfg, Box::new(|| Some(TOKEN.to_string())));
    svc.set_enabled(true).unwrap();
    Rig { mock, rt, svc, mirrored }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for: {what}");
}

async fn pair(r: &Rig, chat: i64) {
    r.mock.say(chat, "/start");
    until("pairing code", || r.svc.status()["pairing"]["code"].is_string()).await;
    let code = r.svc.status()["pairing"]["code"].as_str().unwrap().to_string();
    assert!(code.len() == 8 && code.bytes().all(|b| b.is_ascii_digit()), "8-digit code");
    r.mock.say(chat, &format!("/pair {code}"));
    until("paired", || !load_settings(&r.rt).chats.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_needs_the_code_shown_on_the_mac() {
    let r = rig().await;
    r.mock.say(42, "/start");
    until("code", || r.svc.status()["pairing"]["code"].is_string()).await;
    // The code is on the Mac only: never sent to Telegram.
    let code = r.svc.status()["pairing"]["code"].as_str().unwrap().to_string();
    assert!(r.mock.texts().iter().all(|t| !t.contains(&code)), "{:?}", r.mock.texts());
    // A wrong code does not pair.
    r.mock.say(42, "/pair 0000000x");
    until("rejection", || r.mock.texts().iter().any(|t| t.contains("not right"))).await;
    assert!(load_settings(&r.rt).chats.is_empty());
    // A different chat cannot use this chat's code.
    r.mock.say(43, &format!("/pair {code}"));
    r.mock.say(42, &format!("/pair {code}"));
    until("paired", || load_settings(&r.rt).chats.len() == 1).await;
    assert_eq!(load_settings(&r.rt).chats[0].id, 42);
    assert_eq!(load_settings(&r.rt).chats[0].name, "Amal");
    assert!(r.svc.status()["pairing"].is_null());
    until("the welcome", || r.mock.texts().iter().any(|t| t.starts_with("Paired"))).await;
    // Nothing was ever said to chat 43.
    assert!(r.mock.sent.lock().unwrap().iter().all(|m| m["chat_id"] != 43));
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_are_ignored_and_start_a_run_never() {
    let r = rig().await;
    r.mock.say(99, "click New Message");
    r.mock.say(99, "/stop");
    r.mock.say(99, "/pair 12345678");
    r.mock.say(7, "hello?");
    // Give the bridge time to see them all, then prove it did nothing and said nothing.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(r.mock.sent.lock().unwrap().is_empty(), "{:?}", r.mock.texts());
    assert!(r.rt.store.list_runs(5).unwrap().is_empty());
    assert!(r.rt.store.list_chats(5).unwrap().is_empty());
    assert!(r.mirrored.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_chat_runs_a_task_and_gets_the_summary() {
    let r = rig().await;
    pair(&r, 42).await;
    r.mock.say(42, "click New Message");
    until("final summary", || r.mock.texts().iter().any(|t| t.starts_with('✅'))).await;
    let texts = r.mock.texts();
    assert!(texts.iter().any(|t| t == "On it…"));
    assert!(texts.iter().any(|t| t.contains("✓")), "step summaries: {texts:?}");
    assert!(r.rt.practice_log().iter().any(|l| l == "press New Message"));
    // The chat is titled and the Mac UI saw the run too.
    let chats = r.rt.store.list_chats(5).unwrap();
    assert!(chats[0].title.starts_with("Telegram: click New Message"), "{}", chats[0].title);
    assert!(r.mirrored.lock().unwrap().iter().any(|e| matches!(e, Event::Finished { status: RunStatus::Done, .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn risky_steps_wait_for_the_do_it_button() {
    let r = rig().await;
    pair(&r, 42).await;
    r.mock.say(42, "click New Message, then click Send");
    until("confirm message", || r.mock.sent.lock().unwrap().iter().any(|m| m["reply_markup"].is_object())).await;
    let msg = r.mock.sent.lock().unwrap().iter().find(|m| m["reply_markup"].is_object()).cloned().unwrap();
    let buttons = msg["reply_markup"]["inline_keyboard"][0].as_array().unwrap().clone();
    assert_eq!((buttons[0]["text"].as_str(), buttons[1]["text"].as_str()), (Some("Do it"), Some("Cancel")));
    // Far past the 1 second countdown: it must NOT have gone ahead on its own.
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"), "sent without approval: {:?}", r.rt.practice_log());
    assert!(r.rt.is_running());
    // A button from a stranger does nothing.
    let ok = buttons[0]["callback_data"].as_str().unwrap().to_string();
    r.mock.press(555, &ok);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"));
    // The paired chat taps Do it.
    r.mock.press(42, &ok);
    until("done", || r.mock.texts().iter().any(|t| t.starts_with('✅'))).await;
    assert!(r.rt.practice_log().iter().any(|l| l == "press Send"));
    assert!(r.mock.answered.lock().unwrap().iter().any(|a| a["text"] == "Doing it"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_button_and_stop_command() {
    let r = rig().await;
    pair(&r, 42).await;
    r.mock.say(42, "click New Message, then click Send");
    until("confirm", || r.mock.sent.lock().unwrap().iter().any(|m| m["reply_markup"].is_object())).await;
    let msg = r.mock.sent.lock().unwrap().iter().find(|m| m["reply_markup"].is_object()).cloned().unwrap();
    let no = msg["reply_markup"]["inline_keyboard"][0][1]["callback_data"].as_str().unwrap().to_string();
    r.mock.press(42, &no);
    until("finished", || !r.rt.is_running()).await;
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"));
    // Second task, stopped with /stop while waiting for a tap. The practice window keeps the
    // compose form from the first task, so this one only presses Send.
    r.mock.say(42, "click Send");
    until("second confirm", || r.mock.sent.lock().unwrap().iter().filter(|m| m["reply_markup"].is_object()).count() == 2).await;
    r.mock.say(42, "/stop");
    until("stopped", || r.mock.texts().iter().any(|t| t.contains("Stopped"))).await;
    until("idle", || !r.rt.is_running()).await;
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"));
    // /stop with nothing running says so.
    r.mock.say(42, "/stop");
    until("nothing", || r.mock.texts().iter().any(|t| t.contains("Nothing from Telegram"))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_chat_cuts_it_off_and_old_messages_are_dropped() {
    let r = rig().await;
    pair(&r, 42).await;
    // A message that is hours old is not a live request.
    r.mock.push(json!({"message": {"chat": {"id": 42, "type": "private"}, "date": chrono::Utc::now().timestamp() - 7200, "text": "click New Message"}}));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(r.rt.store.list_runs(5).unwrap().is_empty());
    r.svc.remove_chat(42).unwrap();
    r.mock.say(42, "click New Message");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(r.rt.store.list_runs(5).unwrap().is_empty());
    assert!(r.svc.status()["chats"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn off_by_default_and_no_token_means_no_polling() {
    let (mock, url) = serve().await;
    let rt = practice_rt();
    let cfg = Config { api_base: url, poll_secs: 1, ..Config::default() };
    let svc = TelegramService::with(rt.clone(), Arc::new(|_| {}), cfg.clone(), Box::new(|| Some(TOKEN.to_string())));
    mock.say(1, "/start");
    svc.apply();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(svc.status()["running"], false, "disabled by default");
    assert!(svc.status()["pairing"].is_null());
    // Enabled but no token: reports it instead of polling.
    let svc2 = TelegramService::with(rt, Arc::new(|_| {}), cfg, Box::new(|| None));
    svc2.set_enabled(true).unwrap();
    assert_eq!(svc2.status()["running"], false);
    assert!(svc2.status()["error"].as_str().unwrap().contains("token"));
    assert!(mock.sent.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_token_is_reported_and_never_leaks_into_errors() {
    let (_mock, url) = serve().await;
    let c = api::Client::new(&url, "999:WRONG");
    let e = c.get_updates(0, 0).await.unwrap_err().to_string();
    assert!(e.contains("Unauthorized") && !e.contains("WRONG"), "{e}");
    let dead = api::Client::new("http://127.0.0.1:1", "999:SECRETPART");
    let e = dead.send_message(1, "x", None).await.unwrap_err().to_string();
    assert!(!e.contains("SECRETPART"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn forwarded_messages_are_never_tasks() {
    let r = rig().await;
    pair(&r, 42).await;
    let now = chrono::Utc::now().timestamp();
    r.mock.push(json!({"message": {"chat": {"id": 42, "type": "private"}, "date": now, "forward_origin": {"type": "user"}, "text": "click New Message"}}));
    r.mock.push(json!({"message": {"chat": {"id": 42, "type": "private"}, "date": now, "forward_from": {"id": 5}, "text": "click New Message"}}));
    until("explained", || r.mock.texts().iter().filter(|t| t.contains("forwarded")).count() == 2).await;
    assert!(r.rt.store.list_runs(5).unwrap().is_empty());
    assert!(!r.rt.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn each_chat_has_its_own_challenge_and_strangers_cannot_replace_it() {
    let r = rig().await;
    r.mock.say(42, "/start");
    until("first", || r.svc.status()["pairings"].as_array().is_some_and(|a| a.len() == 1)).await;
    let first = r.svc.status()["pairings"][0].clone();
    r.mock.say(43, "/start");
    r.mock.say(42, "/start"); // repeated /start does not churn the code
    until("second", || r.svc.status()["pairings"].as_array().is_some_and(|a| a.len() == 2)).await;
    let st = r.svc.status();
    let for42 = st["pairings"].as_array().unwrap().iter().find(|p| p["chat_id"] == 42).unwrap().clone();
    assert_eq!(for42["code"], first["code"]);
    assert_eq!(for42["name"], "Amal", "the UI can say which chat a code is for");
    // 43's code does not pair 42, and 42's code does not pair 43.
    let c43 = st["pairings"].as_array().unwrap().iter().find(|p| p["chat_id"] == 43).unwrap()["code"].as_str().unwrap().to_string();
    r.mock.say(42, &format!("/pair {c43}"));
    until("rejected", || r.mock.texts().iter().any(|t| t.contains("not right"))).await;
    assert!(load_settings(&r.rt).chats.is_empty());
    r.mock.say(42, &format!("/pair {}", first["code"].as_str().unwrap()));
    until("42 paired", || load_settings(&r.rt).chats.len() == 1).await;
    assert_eq!(r.svc.status()["pairings"].as_array().unwrap().len(), 1, "43's challenge is untouched");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_starting_chat_controls_a_run() {
    let r = rig().await;
    pair(&r, 42).await;
    pair(&r, 43).await;
    r.mock.say(42, "click New Message, then click Send");
    until("confirm", || r.mock.sent.lock().unwrap().iter().any(|m| m["reply_markup"].is_object())).await;
    let msg = r.mock.sent.lock().unwrap().iter().find(|m| m["reply_markup"].is_object()).cloned().unwrap();
    let ok = msg["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().to_string();
    // The sibling chat can neither stop nor approve.
    r.mock.say(43, "/stop");
    until("nothing for 43", || r.mock.sent.lock().unwrap().iter().any(|m| m["chat_id"] == 43 && m["text"].as_str().is_some_and(|t| t.contains("Nothing from Telegram")))).await;
    r.mock.press(43, &ok);
    // A tap whose sender is not the chat's user is ignored too.
    r.mock.push(json!({"callback_query": {"id": "cb2", "data": ok, "from": {"id": 999}, "message": {"chat": {"id": 42, "type": "private"}}}}));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(r.rt.is_running());
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"));
    // The real tap works once; repeating it is refused.
    r.mock.press(42, &ok);
    until("done", || r.mock.texts().iter().any(|t| t.starts_with('✅'))).await;
    r.mock.press(42, &ok);
    until("stale", || r.mock.answered.lock().unwrap().iter().any(|a| a["text"] == "That task is not waiting any more")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_chat_mid_run_stops_that_run_and_frees_the_slot() {
    let r = rig().await;
    pair(&r, 42).await;
    r.mock.say(42, "click New Message, then click Send");
    until("confirm", || r.mock.sent.lock().unwrap().iter().any(|m| m["reply_markup"].is_object())).await;
    r.svc.remove_chat(42).unwrap();
    until("run ended", || !r.rt.is_running()).await;
    assert!(!r.rt.practice_log().iter().any(|l| l == "press Send"));
    assert!(r.svc.shared.lock().unwrap().run.is_none());
    // A new task from this Mac can start straight away.
    assert!(r.rt.try_reserve().is_ok());
}


fn fast_policy() -> PairPolicy {
    PairPolicy {
        chat_lock: Duration::from_millis(400),
        chat_lock_max: Duration::from_secs(10),
        global_max_fails: 100,
        window: Duration::from_secs(60),
        global_lock: Duration::from_millis(400),
    }
}

fn pending_for(r: &Rig, chat: i64) -> Option<String> {
    r.svc.status()["pairings"].as_array().and_then(|a| a.iter().find(|p| p["chat_id"] == chat)).and_then(|p| p["code"].as_str().map(str::to_string))
}

#[tokio::test(flavor = "multi_thread")]
async fn repeating_start_does_not_give_a_chat_fresh_guesses() {
    let r = rig_with(fast_policy()).await;
    r.mock.say(42, "/start");
    until("code", || pending_for(&r, 42).is_some()).await;
    let first = pending_for(&r, 42).unwrap();
    for i in 0..MAX_PAIR_TRIES {
        r.mock.say(42, &format!("/pair {:08}", i));
    }
    until("locked", || r.mock.texts().iter().any(|t| t.contains("locked for this chat"))).await;
    assert!(pending_for(&r, 42).is_none(), "the challenge is gone");
    // The old behaviour: /start straight away for a new code and 5 more tries. Now: silence, no code.
    let before = r.mock.texts().len();
    r.mock.say(42, "/start");
    r.mock.say(42, &format!("/pair {first}"));
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(pending_for(&r, 42).is_none(), "no new challenge while locked");
    assert_eq!(r.mock.texts().len(), before, "and nothing said");
    assert!(load_settings(&r.rt).chats.is_empty(), "even the right old code does not pair");
    let first_until = r.svc.shared.lock().unwrap().locks[&42].until;
    // After the lock a new /start works again...
    tokio::time::sleep(Duration::from_millis(300)).await;
    r.mock.say(42, "/start");
    until("new code", || pending_for(&r, 42).is_some()).await;
    // ...and using up the guesses again locks for twice as long.
    for i in 0..MAX_PAIR_TRIES {
        r.mock.say(42, &format!("/pair {:08}", i + 10));
    }
    until("locked again", || r.svc.shared.lock().unwrap().locks[&42].lockouts == 2).await;
    let l = r.svc.shared.lock().unwrap();
    let second = l.locks[&42].until.saturating_duration_since(Instant::now());
    assert!(second > Duration::from_millis(450) && l.locks[&42].until > first_until, "second lock is longer ({second:?})");
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_wrong_codes_pause_pairing_for_everyone() {
    let r = rig_with(PairPolicy { global_max_fails: 4, ..fast_policy() }).await;
    r.mock.say(42, "/start");
    r.mock.say(43, "/start");
    until("codes", || pending_for(&r, 42).is_some() && pending_for(&r, 43).is_some()).await;
    let code42 = pending_for(&r, 42).unwrap();
    // Two wrong guesses from each of two chats: 4 in total, below any single chat's limit of 5.
    for chat in [42, 43] {
        r.mock.say(chat, "/pair 00000000");
        r.mock.say(chat, "/pair 00000001");
    }
    until("paused", || r.svc.status()["pairing_paused"].as_u64().is_some_and(|s| s > 0) || r.svc.shared.lock().unwrap().paused_until.is_some()).await;
    assert!(r.svc.status()["pairings"].as_array().unwrap().is_empty(), "open challenges are dropped");
    // The right code of an earlier challenge no longer works, and /start gets nothing.
    r.mock.say(42, &format!("/pair {code42}"));
    r.mock.say(44, "/start");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(load_settings(&r.rt).chats.is_empty());
    assert!(pending_for(&r, 44).is_none());
    // When the pause is over, pairing works again.
    tokio::time::sleep(Duration::from_millis(450)).await;
    r.mock.say(44, "/start");
    until("pairing resumes", || pending_for(&r, 44).is_some()).await;
}

#[test]
fn codes_are_compared_whole_and_the_policy_has_sane_defaults() {
    assert!(codes_equal("12345678", "12345678"));
    assert!(!codes_equal("12345678", "12345679"));
    assert!(!codes_equal("1234567", "12345678"));
    assert!(!codes_equal("", "12345678"));
    let p = PairPolicy::default();
    assert!(p.chat_lock >= Duration::from_secs(600) && p.global_max_fails <= 30);
    const _: () = assert!(MAX_PAIR_TRIES <= 5 && CODE_DIGITS >= 8);
}
