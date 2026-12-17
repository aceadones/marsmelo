//! The early-start driver through the real runtime, in practice mode, with a real clock.

use mm_core::agent::Emit;
use mm_core::early::{EarlyDriver, WarmVerdict};
use mm_core::events::{Event, RunStatus};
use mm_core::{Runtime, Settings};
use mm_instant::apps::sample_apps;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn runtime(early: bool) -> (Arc<Runtime>, Settings) {
    let rt = Runtime::open_in_memory().unwrap();
    rt.set_app_index(sample_apps());
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "demo".into();
    s.mouse_speed = "instant".into();
    s.confirm_seconds = 1;
    s.early_start = early;
    rt.save_settings(&s).unwrap();
    (rt, s)
}

fn collect() -> (Emit, Arc<Mutex<Vec<Event>>>) {
    let evs = Arc::new(Mutex::new(vec![]));
    let e = evs.clone();
    (Arc::new(move |ev| e.lock().unwrap().push(ev)), evs)
}

/// Run a closure that talks to the driver on a blocking thread, like the real sidecar reader does.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

async fn say(d: &Arc<EarlyDriver>, text: &'static str, hold_ms: u64) {
    let d2 = d.clone();
    blocking(move || {
        d2.partial(text);
        let end = std::time::Instant::now() + Duration::from_millis(hold_ms);
        while std::time::Instant::now() < end {
            d2.tick();
            std::thread::sleep(Duration::from_millis(25));
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_safe_step_runs_while_talking_and_the_final_does_not_repeat_it() {
    let (rt, _) = runtime(true);
    let (emit, evs) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    say(&d, "open spotify", 600).await;
    assert_eq!(rt.practice_log().iter().filter(|l| *l == "open app Spotify").count(), 1, "{:?}", rt.practice_log());
    let d2 = d.clone();
    let plan = blocking(move || d2.finish("Open Spotify.")).await;
    assert_eq!(plan.remaining, None);
    assert!(plan.fired);
    assert_eq!(rt.practice_log().iter().filter(|l| *l == "open app Spotify").count(), 1, "the final must not run it again");
    let run = &rt.store.list_runs(5).unwrap()[0];
    assert_eq!(run.status, "done");
    assert!(run.early, "marked as early");
    let ttfa = run.time_to_first_action_ms.expect("time to first action is recorded");
    assert!((250..2500).contains(&ttfa), "{ttfa}");
    let evs = evs.lock().unwrap();
    assert!(evs.iter().any(|e| matches!(e, Event::Timing { early: true, .. })), "{evs:?}");
    assert!(matches!(evs.last(), Some(Event::Timing { .. } | Event::Finished { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn steps_run_in_order_and_the_model_gets_only_the_rest() {
    let (rt, _) = runtime(true);
    let (emit, _) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    say(&d, "open spotify and scroll down and click New Message", 700).await;
    let log = rt.practice_log();
    let a = log.iter().position(|l| l == "open app Spotify");
    let b = log.iter().position(|l| l.starts_with("scroll"));
    assert!(a.is_some() && b.is_some() && a < b, "{log:?}");
    let d2 = d.clone();
    let plan = blocking(move || d2.finish("Open Spotify and scroll down and click New Message.")).await;
    assert_eq!(plan.steps_early, 2);
    assert_eq!(plan.remaining.as_deref(), Some("click New Message."));
    // The rest runs as a normal task; its timing is counted from the first spoken word.
    let (emit, evs) = collect();
    let out = rt.run_task("click New Message.", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
    let evs = evs.lock().unwrap();
    let t = evs.iter().find_map(|e| if let Event::Timing { time_to_first_action_ms, early, .. } = e { Some((*time_to_first_action_ms, *early)) } else { None });
    let (ms, early) = t.expect("a timing event");
    assert!(early, "the early path fired for this utterance");
    assert!(ms >= 600, "counted from the first word, not from the run start: {ms}");
}

#[tokio::test(flavor = "multi_thread")]
async fn risky_commands_wait_for_the_whole_sentence() {
    let (rt, _) = runtime(true);
    let (emit, _) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    for t in ["quit safari", "press cmd+return", "lock screen", "empty trash"] {
        say(&d, t, 450).await;
        let d2 = d.clone();
        let plan = blocking(move || d2.finish(t)).await;
        assert_eq!(plan.steps_early, 0, "{t}");
        assert_eq!(plan.remaining.as_deref(), Some(t));
    }
    assert!(rt.practice_log().is_empty(), "{:?}", rt.practice_log());
    assert!(rt.store.list_runs(5).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn early_start_off_does_nothing() {
    let (rt, _) = runtime(false);
    let (emit, _) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    say(&d, "open spotify", 600).await;
    assert!(rt.practice_log().is_empty());
    let d2 = d.clone();
    let plan = blocking(move || d2.finish("open spotify")).await;
    assert_eq!(plan.remaining.as_deref(), Some("open spotify"));
    assert!(!plan.fired);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warm_screen_is_reused_when_the_words_hold_and_dropped_when_they_change() {
    // Held: the run's first look is the warm one (no new snapshot: ms 0).
    let (rt, _) = runtime(true);
    let (emit, _) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    say(&d, "click New Message, then", 900).await;
    let d2 = d.clone();
    let plan = blocking(move || d2.finish("click New Message, then type hello")).await;
    assert_eq!(plan.warm, WarmVerdict::Keep);
    let rest = plan.remaining.clone().unwrap();
    let (emit, evs) = collect();
    let out = rt.run_task(&rest, None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
    let first_screen = evs.lock().unwrap().iter().find_map(|e| if let Event::Screen { ms, .. } = e { Some(*ms) } else { None });
    assert_eq!(first_screen, Some(0), "reused the screen read while talking");

    // Changed: thrown away, the run reads the screen itself.
    let (rt, _) = runtime(true);
    let (emit, _) = collect();
    let d = EarlyDriver::new(rt.clone(), emit, tokio::runtime::Handle::current());
    say(&d, "click New Message", 900).await;
    let d2 = d.clone();
    let plan = blocking(move || d2.finish("click Cancel")).await;
    assert_eq!(plan.warm, WarmVerdict::Discard);
    assert_eq!(rt.take_warm_for_test(), None, "a discarded screen is gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn shortcuts_match_before_the_model_and_learning_logs_simple_misses() {
    let (rt, _) = runtime(true);
    // A saved shortcut is understood as an instant command.
    let sc = rt.store.add_shortcut("jot something down", "jot something down", r#"{"do":"open_app","name":"Notes","bundle":null}"#, "Open Notes").unwrap();
    assert_eq!(sc.norm, "jot something down");
    let (emit, evs) = collect();
    let out = rt.run_task("Jot something down.", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
    assert!(rt.practice_log().contains(&"open app Notes".to_string()), "{:?}", rt.practice_log());
    assert!(!evs.lock().unwrap().iter().any(|e| matches!(e, Event::Thinking { .. })), "no model call");
    // Learning: one simple model-chosen action becomes a suggestion.
    rt.learn_for_test("bring up the notes thing", &[("open_app".into(), serde_json::json!({"name": "Notes"}))]);
    rt.learn_for_test("bring up the notes thing", &[("open_app".into(), serde_json::json!({"name": "Notes"}))]);
    rt.learn_for_test("write sam", &[("open_app".into(), serde_json::json!({"name": "Mail"})), ("type_text".into(), serde_json::json!({"text": "x"}))]);
    rt.learn_for_test("open the safe", &[("click".into(), serde_json::json!({"id": 1}))]);
    let sug = rt.store.list_suggestions(10).unwrap();
    assert_eq!(sug.len(), 1, "{sug:?}");
    assert_eq!((sug[0].count, sug[0].label.as_str()), (2, "Open Notes"));
}
