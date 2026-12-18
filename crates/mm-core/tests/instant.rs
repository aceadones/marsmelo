//! Instant commands through the real runtime, in practice mode, with a model
//! endpoint that cannot be reached: if any request went to the model it would fail.

use mm_core::agent::Emit;
use mm_core::events::{Control, Event, RunStatus, StepStatus};
use mm_core::{Runtime, Settings};
use mm_instant::apps::sample_apps;
use std::sync::{Arc, Mutex};

fn runtime() -> (Arc<Runtime>, Settings) {
    let rt = Runtime::open_in_memory().unwrap();
    rt.set_app_index(sample_apps());
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "openai-compatible".into();
    s.base_url = "http://localhost:1/v1".into(); // nothing listens here
    s.confirm_seconds = 1;
    rt.save_settings(&s).unwrap();
    (rt, s)
}

fn collect() -> (Emit, Arc<Mutex<Vec<Event>>>) {
    let evs = Arc::new(Mutex::new(vec![]));
    let e = evs.clone();
    (Arc::new(move |ev| e.lock().unwrap().push(ev)), evs)
}

fn never_asked_the_model(evs: &[Event]) {
    assert!(!evs.iter().any(|e| matches!(e, Event::Thinking { .. } | Event::BrainReply { .. } | Event::Usage { .. } | Event::Screen { .. })), "{evs:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn open_app_runs_without_a_model() {
    let (rt, _) = runtime();
    let (emit, evs) = collect();
    let out = rt.run_task("open spotify", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
    assert_eq!(out.summary, "Opening Spotify.");
    assert!(rt.practice_log().contains(&"open app Spotify".to_string()), "{:?}", rt.practice_log());
    let evs = evs.lock().unwrap();
    never_asked_the_model(&evs);
    assert!(evs.iter().any(|e| matches!(e, Event::Step { label, status: StepStatus::Ok, .. } if label == "Opening Spotify")));
    assert!(matches!(evs.last(), Some(Event::Finished { status: RunStatus::Done, cost_usd, .. }) if *cost_usd == 0.0));
    let run = &rt.store.list_runs(1).unwrap()[0];
    assert_eq!((run.provider.as_str(), run.status.as_str(), run.cost_usd), ("instant", "done", 0.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_scroll_type_and_urls() {
    let (rt, _) = runtime();
    for t in ["new tab", "scroll down", "type hello there", "go to youtube.com", "press cmd+shift+t", "volume up", "mute"] {
        let (emit, evs) = collect();
        let out = rt.run_task(t, None, emit).await.unwrap();
        assert_eq!(out.status, RunStatus::Done, "{t}: {}", out.summary);
        never_asked_the_model(&evs.lock().unwrap());
    }
    let log = rt.practice_log();
    for want in ["key cmd+t", "scroll 0,-400", "type hello there", "open url https://youtube.com", "key shift+cmd+t", "system media volume_up", "system mute"] {
        assert!(log.iter().any(|l| l == want), "missing {want:?} in {log:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn again_repeats_the_last_one() {
    let (rt, _) = runtime();
    let (emit, _) = collect();
    rt.run_task("scroll down", None, emit.clone()).await.unwrap();
    rt.run_task("again", None, emit.clone()).await.unwrap();
    rt.run_task("a little more", None, emit).await.unwrap();
    let scrolls: Vec<_> = rt.practice_log().into_iter().filter(|l| l.starts_with("scroll")).collect();
    assert_eq!(scrolls, ["scroll 0,-400", "scroll 0,-400", "scroll 0,-200"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_waits_for_the_countdown_and_can_be_cancelled() {
    let (rt, _) = runtime();
    let rt2 = rt.clone();
    let seen = Arc::new(Mutex::new(vec![]));
    let s2 = seen.clone();
    let emit: Emit = Arc::new(move |e| {
        if let Event::Confirm { id, reason, .. } = &e {
            s2.lock().unwrap().push(reason.clone());
            rt2.control(Control::Cancel { id: *id });
        }
    });
    let out = rt.run_task("quit spotify", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Stopped);
    assert_eq!(seen.lock().unwrap().as_slice(), ["This quits Spotify"]);
    assert!(!rt.practice_log().iter().any(|l| l.contains("quit_app")), "{:?}", rt.practice_log());

    // Approved: it runs.
    let rt3 = rt.clone();
    let emit: Emit = Arc::new(move |e| {
        if let Event::Confirm { id, .. } = &e {
            rt3.control(Control::Approve { id: *id });
        }
    });
    let out = rt.run_task("quit spotify", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
    assert!(rt.practice_log().contains(&"system quit_app Spotify".to_string()), "{:?}", rt.practice_log());
}

#[tokio::test(flavor = "multi_thread")]
async fn lock_screen_and_close_keys_use_the_same_rules() {
    let (rt, _) = runtime();
    let confirms = Arc::new(Mutex::new(0));
    let c = confirms.clone();
    let rt2 = rt.clone();
    let emit: Emit = Arc::new(move |e| {
        if let Event::Confirm { id, .. } = &e {
            *c.lock().unwrap() += 1;
            rt2.control(Control::Cancel { id: *id });
        }
    });
    rt.run_task("lock screen", None, emit.clone()).await.unwrap();
    rt.run_task("press cmd+q", None, emit.clone()).await.unwrap();
    rt.run_task("empty the trash", None, emit.clone()).await.unwrap();
    assert_eq!(*confirms.lock().unwrap(), 3);
    assert!(rt.practice_log().is_empty(), "{:?}", rt.practice_log());
    // A harmless one never asks.
    rt.run_task("close window", None, emit).await.unwrap();
    assert_eq!(*confirms.lock().unwrap(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_setting_turns_it_off_and_unknown_requests_go_to_the_model() {
    let (rt, mut s) = runtime();
    // Partly unknown: goes to the model, which cannot be reached here -> the demo brain answers instead.
    s.provider = "demo".into();
    rt.save_settings(&s).unwrap();
    let (emit, evs) = collect();
    let _ = rt.run_task("open the email from Sam and reply", None, emit).await.unwrap();
    assert!(evs.lock().unwrap().iter().any(|e| matches!(e, Event::Thinking { .. })), "the model should have been used");

    // Off: even "new tab" goes to the model.
    s.instant_commands = false;
    rt.save_settings(&s).unwrap();
    let (emit, evs) = collect();
    let _ = rt.run_task("new tab", None, emit).await.unwrap();
    assert!(evs.lock().unwrap().iter().any(|e| matches!(e, Event::Thinking { .. })));
    assert!(Settings::default().instant_commands);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_stored_in_the_chat_and_is_fast() {
    let (rt, _) = runtime();
    let chat = rt.store.create_chat("t").unwrap();
    let (emit, evs) = collect();
    let t = std::time::Instant::now();
    rt.run_task("new tab", Some(chat.id), emit).await.unwrap();
    assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
    let m = rt.store.messages(chat.id).unwrap();
    assert_eq!(m.len(), 2);
    assert!(matches!(evs.lock().unwrap().last(), Some(Event::Finished { ms, .. }) if *ms < 100));
}

#[tokio::test(flavor = "multi_thread")]
async fn untrusted_origins_do_not_auto_approve_risky_instant_commands() {
    use mm_core::RunOrigin;
    for origin in [RunOrigin::Webview, RunOrigin::Phone, RunOrigin::Telegram, RunOrigin::Mcp] {
        let (rt, _) = runtime();
        let (emit, events) = collect();
        let running = rt.clone();
        let task = tokio::spawn(async move { running.run_task_from(origin, "quit spotify", None, emit, None).await.unwrap() });
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        assert!(!task.is_finished());
        assert!(events.lock().unwrap().iter().any(|e| matches!(e, Event::Confirm { needs_click: true, .. })));
        assert!(rt.practice_log().is_empty());
        rt.control(Control::Stop);
        assert_eq!(task.await.unwrap().status, RunStatus::Stopped);
        let run = &rt.store.list_runs(1).unwrap()[0];
        assert_eq!(rt.store.run_origin(run.id).unwrap(), origin.as_str());
    }
    let (rt, _) = runtime();
    let (emit, events) = collect();
    let out = rt.run_task_from(RunOrigin::Scheduled, "empty the trash", None, emit, None).await.unwrap();
    assert_eq!(out.status, RunStatus::Stopped);
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, Event::Queued { .. })));
    assert!(rt.practice_log().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_changed_during_instant_confirmation_is_rechecked() {
    let (rt, _) = runtime();
    let runtime = rt.clone();
    let emit: Emit = Arc::new(move |event| {
        if let Event::Confirm { id, .. } = event {
            runtime.store.upsert_app_rule("com.spotify.client", "app", "never", "Spotify").unwrap();
            runtime.control(Control::Approve { id });
        }
    });
    let out = rt.run_task("quit spotify", None, emit).await.unwrap();
    assert_eq!(out.status, RunStatus::Stopped);
    assert!(rt.practice_log().is_empty());
}
