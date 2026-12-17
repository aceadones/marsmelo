//! Control and trust through the real agent loop: rules, the daily budget and the request log.

use mm_core::agent::{Agent, Emit, Inbox};
use mm_core::budget::CONTINUE_ID;
use mm_core::desktop::PracticeDesktop;
use mm_core::events::{Control, Event, RunStatus};
use mm_core::Runtime;
use mm_models::{Brain, ChatRequest, ChatResponse, StreamEvent, ToolCall, ToolSpec};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Replays one scripted tool call per round, then `done`.
struct Scripted(Mutex<VecDeque<ToolCall>>);

#[async_trait::async_trait]
impl Brain for Scripted {
    fn name(&self) -> String {
        "scripted".into()
    }
    async fn chat(&self, _req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> anyhow::Result<ChatResponse> {
        let call = self.0.lock().unwrap().pop_front().unwrap_or(ToolCall { id: "d".into(), name: "done".into(), arguments: json!({"summary": "ok"}) });
        on_event(StreamEvent::ToolCall(call.clone()));
        Ok(ChatResponse { model: "s".into(), tool_calls: vec![call], ..Default::default() })
    }
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall { id: format!("c_{name}"), name: name.into(), arguments: args }
}

struct Rig {
    rt: Arc<Runtime>,
    desk: Arc<PracticeDesktop>,
    events: Arc<Mutex<Vec<Event>>>,
    inbox: Arc<Inbox>,
    agent: Agent,
}

fn rig(calls: Vec<ToolCall>) -> Rig {
    let rt = Runtime::open_in_memory().unwrap();
    let desk = Arc::new(PracticeDesktop::default());
    let events = Arc::new(Mutex::new(vec![]));
    let ev = events.clone();
    let emit: Emit = Arc::new(move |e| ev.lock().unwrap().push(e));
    let mut settings = rt.settings();
    settings.practice = true;
    settings.mouse_speed = "instant".into();
    settings.confirm_seconds = 1;
    let inbox = Arc::new(Inbox::default());
    let agent = Agent::new(
        rt.clone(),
        desk.clone(),
        Arc::new(Scripted(Mutex::new(calls.into()))),
        "scripted".into(),
        settings,
        inbox.clone(),
        emit,
        1,
        ["press", "set_text", "done", "say", "open_app", "scroll", "type_text"].map(String::from),
    );
    Rig { rt, desk, events, inbox, agent }
}

async fn run(r: &Rig) -> mm_core::agent::Outcome {
    let specs: Vec<ToolSpec> = vec![];
    r.agent.run("t", specs, "sys".into(), vec![]).await
}

fn confirms(r: &Rig) -> Vec<(u32, String)> {
    r.events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Event::Confirm { id, reason, .. } => Some((*id, reason.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_never_rule_aborts_the_step_and_says_why() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    r.rt.store.upsert_app_rule("com.apple.mail", "app", "never", "Mail").unwrap();
    // Seed the defaults first so the explicit rule is not replaced by seeding.
    let _ = r.rt.app_rules();
    r.rt.store.upsert_app_rule("com.apple.mail", "app", "never", "Mail").unwrap();
    run(&r).await;
    // The model is not even shown a screen it may not use, so the id it guesses is not on it.
    let evs = r.events.lock().unwrap().clone();
    assert!(evs.iter().any(|e| matches!(e, Event::Screen { elements: 0, .. })), "screen hidden: {evs:?}");
    assert!(r.desk.log.lock().unwrap().is_empty(), "nothing was pressed: {:?}", r.desk.log.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_rule_asks_again_for_each_press_or_typed_text() {
    // One "yes" covers one action. Pressing or typing again is a new question.
    let r = rig(vec![call("press", json!({"id": 1})), call("press", json!({"id": 1})), call("type_text", json!({"text": "x"}))]);
    let _ = r.rt.app_rules();
    r.rt.store.upsert_app_rule("com.apple.mail", "app", "ask", "Mail").unwrap();
    let out = run(&r).await;
    assert_eq!(out.status, RunStatus::Done);
    let c = confirms(&r);
    assert_eq!(c.len(), 3, "{c:?}");
    assert!(c[0].1.contains("Mail is set to ask first"), "{c:?}");
    assert_eq!(r.desk.log.lock().unwrap().len(), 3, "all three ran, each after its own countdown");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_rule_for_scrolling_covers_the_run() {
    let r = rig(vec![call("scroll", json!({"direction": "down"})), call("scroll", json!({"direction": "up"}))]);
    let _ = r.rt.app_rules();
    r.rt.store.upsert_app_rule("com.apple.mail", "app", "ask", "Mail").unwrap();
    let out = run(&r).await;
    assert_eq!(out.status, RunStatus::Done);
    assert_eq!(confirms(&r).len(), 1, "scrolling is covered by the one approval for working in the app");
    assert_eq!(r.desk.log.lock().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_an_ask_stops_that_step() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    let _ = r.rt.app_rules();
    r.rt.store.upsert_app_rule("com.apple.mail", "app", "ask", "Mail").unwrap();
    let inbox = r.inbox.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        inbox.push(Control::Cancel { id: 1 });
    });
    run(&r).await;
    assert!(r.desk.log.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_app_runs_with_no_prompt() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    let out = run(&r).await;
    assert_eq!(out.status, RunStatus::Done);
    assert!(confirms(&r).is_empty());
    assert_eq!(r.desk.log.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_website_rule_applies_to_the_page_in_front() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    let _ = r.rt.app_rules();
    // The practice browser shows chase.com; the default rule asks, the person's rule says never.
    r.rt.store.upsert_app_rule("chase.com", "site", "never", "Chase").unwrap();
    let probe = r.desk.as_ref();
    mm_core::desktop::Desktop::open_url(probe, "https://www.chase.com/login").unwrap();
    run(&r).await;
    assert!(r.desk.log.lock().unwrap().iter().all(|l| !l.starts_with("press")), "{:?}", r.desk.log.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_daily_cap_the_run_waits_and_stop_ends_it() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    let mut s = r.rt.settings();
    s.daily_cap_usd = 0.10;
    r.rt.save_settings(&s).unwrap();
    let old = r.rt.store.start_run(None, "earlier", "p", "m").unwrap();
    r.rt.store.finish_run(old, "done", "", 1, 0.25, 1, 1).unwrap();
    let inbox = r.inbox.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        inbox.push(Control::Cancel { id: CONTINUE_ID });
    });
    let out = run(&r).await;
    assert_eq!(out.status, RunStatus::Stopped);
    assert!(out.summary.contains("daily budget"), "{}", out.summary);
    assert!(r.desk.log.lock().unwrap().is_empty());
    let evs = r.events.lock().unwrap().clone();
    assert!(evs.iter().any(|e| matches!(e, Event::Budget { level: 100, paused: true, .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_anyway_lets_the_run_go_on() {
    let r = rig(vec![call("press", json!({"id": 1}))]);
    let mut s = r.rt.settings();
    s.daily_cap_usd = 0.10;
    r.rt.save_settings(&s).unwrap();
    let old = r.rt.store.start_run(None, "earlier", "p", "m").unwrap();
    r.rt.store.finish_run(old, "done", "", 1, 0.25, 1, 1).unwrap();
    let inbox = r.inbox.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        inbox.push(Control::Approve { id: CONTINUE_ID });
    });
    let out = run(&r).await;
    assert_eq!(out.status, RunStatus::Done);
    assert_eq!(r.desk.log.lock().unwrap().len(), 1);
    assert!(!r.rt.budget_status(0.0).paused);
}
