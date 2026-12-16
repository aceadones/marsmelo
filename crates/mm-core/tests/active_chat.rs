//! One ongoing conversation: the bar, the composer, voice and instant commands
//! all go through `resolve_chat`, so they land in the same chat.

use mm_core::agent::Emit;
use mm_core::{Runtime, ACTIVE_CHAT_IDLE_SECS};
use mm_instant::apps::sample_apps;
use std::sync::Arc;

fn runtime() -> Arc<Runtime> {
    let rt = Runtime::open_in_memory().unwrap();
    rt.set_app_index(sample_apps());
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "openai-compatible".into();
    s.base_url = "http://localhost:1/v1".into(); // nothing listens here
    s.confirm_seconds = 1;
    rt.save_settings(&s).unwrap();
    rt
}

fn quiet() -> Emit {
    Arc::new(|_| {})
}

#[test]
fn requests_without_a_chat_share_the_active_one() {
    let rt = runtime();
    assert_eq!(rt.active_chat(), None);
    let a = rt.resolve_chat(None, "open spotify please").unwrap();
    let b = rt.resolve_chat(None, "and now something else").unwrap();
    assert_eq!(a, b);
    assert_eq!(rt.active_chat(), Some(a));
    assert_eq!(rt.store.list_chats(10).unwrap().len(), 1);
    assert_eq!(rt.store.get_chat(a).unwrap().unwrap().title, "Open spotify please");
}

#[test]
fn explicit_new_starts_a_fresh_conversation() {
    let rt = runtime();
    let a = rt.resolve_chat(None, "one").unwrap();
    rt.new_conversation().unwrap();
    assert_eq!(rt.active_chat(), None);
    let b = rt.resolve_chat(None, "two").unwrap();
    assert_ne!(a, b);
}

#[test]
fn picking_a_chat_makes_it_active() {
    let rt = runtime();
    let a = rt.resolve_chat(None, "one").unwrap();
    let other = rt.store.create_chat("older").unwrap().id;
    assert_eq!(rt.resolve_chat(Some(other), "x").unwrap(), other);
    assert_eq!(rt.resolve_chat(None, "y").unwrap(), other);
    assert_ne!(a, other);
}

#[test]
fn idle_for_six_hours_rolls_over() {
    let rt = runtime();
    let a = rt.resolve_chat(None, "one").unwrap();
    let t = rt.store.get_chat(a).unwrap().unwrap().updated_at;
    // just under the limit: same chat; just over: a new one
    assert_eq!(rt.active_chat_for_test(t + ACTIVE_CHAT_IDLE_SECS - 1), Some(a));
    assert_eq!(rt.active_chat_for_test(t + ACTIVE_CHAT_IDLE_SECS + 1), None);
    let b = rt.resolve_chat_for_test(None, "two", t + ACTIVE_CHAT_IDLE_SECS + 1).unwrap();
    assert_ne!(a, b);
}

#[tokio::test(flavor = "multi_thread")]
async fn instant_commands_append_to_the_active_chat_and_history_is_passed() {
    let rt = runtime();
    for t in ["open spotify", "scroll down"] {
        let chat = rt.resolve_chat(None, t).unwrap();
        rt.run_task(t, Some(chat), quiet()).await.unwrap();
    }
    let chats = rt.store.list_chats(10).unwrap();
    assert_eq!(chats.len(), 1, "both commands share one chat");
    let msgs = rt.store.messages(chats[0].id).unwrap();
    assert_eq!(msgs.iter().filter(|m| m.role == "user").count(), 2);
    assert_eq!(msgs.len(), 4);
    // The model sees the recent turns of the active chat, clipped.
    let h = rt.chat_history_for_test(Some(chats[0].id));
    assert_eq!(h.len(), 4);
    assert!(rt.chat_history_for_test(None).is_empty());
}

#[test]
fn history_is_capped() {
    let rt = runtime();
    let c = rt.resolve_chat(None, "x").unwrap();
    for i in 0..30 {
        rt.store.add_message(c, if i % 2 == 0 { "user" } else { "assistant" }, &"w ".repeat(2000), None).unwrap();
    }
    let h = rt.chat_history_for_test(Some(c));
    assert_eq!(h.len(), 8);
}
