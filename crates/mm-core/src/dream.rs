//! Memory dreaming: when Marsmelo has been idle for a while it asks the brain
//! to tidy the memory list (merge overlapping notes, drop stale ones). Only
//! memories Marsmelo wrote itself ("agent", "reflection") are ever changed;
//! what the person wrote ("you", "cli", chat) is touched only to remove an
//! exact duplicate.

use crate::Runtime;
use crate::agent::Emit;
use crate::events::Event;
use anyhow::{Result, anyhow, bail};
use mm_models::{Brain, ChatRequest, Message};
use mm_store::Memory;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub const IDLE_SECS: u64 = 10 * 60;
pub const EVERY_SECS: i64 = 6 * 3600;
const LOG_KEY: &str = "dream_log";
const MAX_MEMORIES: usize = 150;
const MAX_LOG: usize = 30;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ops {
    pub merge: Vec<Merge>,
    pub delete: Vec<i64>,
    pub keep: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Merge {
    pub ids: Vec<i64>,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DreamLog {
    pub at: i64,
    pub merged: usize,
    pub deleted: usize,
    pub changes: Vec<String>,
}

fn is_agent_made(m: &Memory) -> bool {
    matches!(m.source.as_str(), "agent" | "reflection")
}

fn norm(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The brain's reply may wrap the JSON in prose or a code fence.
pub fn parse_ops(text: &str) -> Result<Ops> {
    let (a, b) = (text.find('{'), text.rfind('}'));
    let (Some(a), Some(b)) = (a, b) else { bail!("the reply had no JSON") };
    if b < a {
        bail!("the reply had no JSON");
    }
    Ok(serde_json::from_str(&text[a..=b])?)
}

/// Apply operations to the store, with every safety rule. Returns the log entry.
pub fn apply(rt: &Runtime, ops: &Ops) -> Result<DreamLog> {
    let all = rt.store.list_memories(None)?;
    let by_id: HashMap<i64, &Memory> = all.iter().map(|m| (m.id, m)).collect();
    // A bad reply must not wipe the list: remove at most half of it, and at least 2 are allowed.
    let budget = (all.len() / 2).max(2);
    let mut removed = 0usize;
    let mut gone: Vec<i64> = vec![];
    let (mut merged, mut deleted) = (0usize, 0usize);
    let mut changes = vec![];

    for m in &ops.merge {
        let mut ids: Vec<i64> = vec![];
        for id in &m.ids {
            if by_id.contains_key(id) && !gone.contains(id) && !ids.contains(id) {
                ids.push(*id);
            }
        }
        let mems: Vec<&Memory> = ids.iter().map(|i| by_id[i]).collect();
        let content = m.content.trim();
        if mems.len() < 2 || removed + mems.len() - 1 > budget || mems.iter().any(|x| x.kind != mems[0].kind) {
            continue;
        }
        if mems.iter().all(|x| is_agent_made(x)) {
            if content.is_empty() || content.len() > 500 {
                continue;
            }
            rt.store.update_memory(mems[0].id, content)?;
            for x in &mems[1..] {
                rt.store.delete_memory(x.id)?;
                gone.push(x.id);
            }
            changes.push(format!("Merged {} notes into: {}", mems.len(), crate::tools::short(content, 80)));
        } else if mems.iter().all(|x| norm(&x.content) == norm(&mems[0].content)) {
            // Exact duplicates that include something the person wrote: keep that one, unchanged.
            // Agent copies go; a second person-written copy goes only because another person-written one stays.
            let keep = mems.iter().find(|x| !is_agent_made(x)).unwrap_or(&mems[0]);
            for x in mems.iter().filter(|x| x.id != keep.id) {
                rt.store.delete_memory(x.id)?;
                gone.push(x.id);
            }
            changes.push(format!("Removed a duplicate: {}", crate::tools::short(&keep.content, 80)));
        } else {
            continue;
        }
        removed += mems.len() - 1;
        merged += 1;
    }

    for id in &ops.delete {
        let Some(m) = by_id.get(id) else { continue };
        if gone.contains(id) || removed + 1 > budget {
            continue;
        }
        // A person-written memory goes only as an exact duplicate of another person-written one that stays.
        let user_dup = all.iter().any(|o| o.id != m.id && !gone.contains(&o.id) && !is_agent_made(o) && o.kind == m.kind && norm(&o.content) == norm(&m.content));
        if is_agent_made(m) || user_dup {
            rt.store.delete_memory(m.id)?;
            gone.push(m.id);
            removed += 1;
            deleted += 1;
            changes.push(format!("Forgot: {}", crate::tools::short(&m.content, 80)));
        }
    }
    Ok(DreamLog { at: chrono::Utc::now().timestamp(), merged, deleted, changes })
}

fn request(model: &str, memories: &[Memory]) -> ChatRequest {
    let list: Vec<String> = memories
        .iter()
        .take(MAX_MEMORIES)
        .map(|m| format!("[{}] ({}, {}) {}", m.id, m.kind.as_str(), if is_agent_made(m) { "yours" } else { "the person's: leave alone" }, m.content))
        .collect();
    ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message::system(
                "You tidy a personal assistant's memory list. Reply with ONLY a JSON object: \
{\"merge\":[{\"ids\":[1,2],\"content\":\"one concise memory\"}],\"delete\":[3],\"keep\":[4]}. \
Merge memories of the same kind that overlap or repeat into one concise memory. Delete memories that are \
outdated, contradicted by a newer one, trivial or one-off. Keep everything else. Use only the ids given. \
Never change memories marked \"leave alone\". When unsure, keep.",
            ),
            Message::user(list.join("\n")),
        ],
        tools: vec![],
        max_tokens: 1500,
        temperature: 0.0,
        no_reasoning: true,
    }
}

pub fn log(store: &mm_store::Store) -> Vec<DreamLog> {
    store.get_setting(LOG_KEY).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn push_log(store: &mm_store::Store, entry: &DreamLog) {
    let mut l = log(store);
    l.insert(0, entry.clone());
    l.truncate(MAX_LOG);
    if let Ok(s) = serde_json::to_string(&l) {
        let _ = store.set_setting(LOG_KEY, &s);
    }
}

/// Ask the model what to tidy. `None` when there is too little to bother.
async fn plan(memories: &[Memory], brain: &dyn Brain, model: &str, emit: &Emit) -> Result<Option<Ops>> {
    if memories.iter().filter(|m| is_agent_made(m)).count() < 2 {
        return Ok(None);
    }
    emit(Event::Status { text: "Tidying memory…".into() });
    let reply = tokio::time::timeout(Duration::from_secs(90), brain.chat(request(model, memories), &|_| {}))
        .await
        .map_err(|_| anyhow!("the model took too long"))??;
    parse_ops(&reply.text).map(Some)
}

/// One tidy pass with this brain. Always records a log entry (even "nothing to do").
pub async fn dream(rt: &Runtime, brain: &dyn Brain, model: &str, emit: &Emit) -> Result<DreamLog> {
    let ops = plan(&rt.store.list_memories(None)?, brain, model, emit).await?;
    carry_out(rt, ops, emit)
}

fn carry_out(rt: &Runtime, ops: Option<Ops>, emit: &Emit) -> Result<DreamLog> {
    let entry = match ops {
        Some(ops) => apply(rt, &ops)?,
        None => DreamLog { at: chrono::Utc::now().timestamp(), merged: 0, deleted: 0, changes: vec![] },
    };
    push_log(&rt.store, &entry);
    if !entry.changes.is_empty() {
        emit(Event::Dreamed { merged: entry.merged, deleted: entry.deleted, changes: entry.changes.clone() });
    }
    Ok(entry)
}

impl Runtime {
    /// "Tidy now": works whether or not the setting is on, but needs a real model.
    pub async fn dream_now(self: &Arc<Self>, emit: Emit) -> Result<DreamLog> {
        // The run slot is held for the whole pass: no task or second tidy can overlap it.
        let _slot = self.try_reserve().map_err(|_| anyhow!("Marsmelo is busy (a task or a tidy is running); try again when it finishes"))?;
        let (brain, model) = self.audited_brain(&self.settings(), None);
        if model == "offline-demo" {
            bail!("Tidying needs a model: add a key in Settings");
        }
        self.store.set_setting("dream_last_try", &chrono::Utc::now().timestamp().to_string())?;
        dream(self, &*brain, &model, &emit).await
    }

    /// Called from a ticker: tidies at most once per `every_secs`, after `idle_secs` with no run.
    pub async fn maybe_dream(self: &Arc<Self>, emit: Emit, idle_secs: u64, every_secs: i64) -> Result<Option<DreamLog>> {
        let s = self.settings();
        if !s.dream || self.idle_for() < Duration::from_secs(idle_secs) {
            return Ok(None);
        }
        let Ok(slot) = self.try_reserve() else { return Ok(None) };
        if self.idle_for() < Duration::from_secs(idle_secs) {
            return Ok(None);
        }
        let now = chrono::Utc::now().timestamp();
        let last = |k: &str| self.store.get_setting(k).ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let last_done = log(&self.store).first().map(|l| l.at).unwrap_or(0);
        // Checked arithmetic: a corrupt stored timestamp must not panic the ticker.
        if now.checked_sub(last_done.max(last("dream_last_try"))).map(|d| d < every_secs).unwrap_or(true) {
            return Ok(None);
        }
        let (brain, model) = self.audited_brain(&s, None);
        if model == "offline-demo" {
            return Ok(None);
        }
        // Set before the call: a failing model is retried next window, not every tick.
        self.store.set_setting("dream_last_try", &now.to_string())?;
        // The person may come back while the model thinks (up to a minute and a half). They must not be
        // told that Marsmelo is busy, so the slot is free meanwhile, and what the model said is only
        // used if nothing has happened since.
        let before = self.store.list_memories(None)?;
        drop(slot);
        let asked = std::time::Instant::now();
        let ops = plan(&before, &*brain, &model, &emit).await?;
        let Ok(_slot) = self.try_reserve() else { return Ok(None) };
        let same = |a: &[Memory], b: &[Memory]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.id == y.id && x.content == y.content);
        if self.idle_for() < asked.elapsed() || !same(&before, &self.store.list_memories(None)?) {
            return Ok(None);
        }
        carry_out(self, ops, &emit).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_models::{ChatResponse, StreamEvent};
    use mm_store::MemoryKind;
    use std::sync::{Arc, Mutex};

    struct Fake(String, Mutex<usize>);
    #[async_trait::async_trait]
    impl Brain for Fake {
        fn name(&self) -> String {
            "fake".into()
        }
        async fn chat(&self, _r: ChatRequest, _e: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
            *self.1.lock().unwrap() += 1;
            Ok(ChatResponse { text: self.0.clone(), ..Default::default() })
        }
    }

    fn seed(rt: &Runtime) -> Vec<i64> {
        let a = |k, c: &str, s: &str| rt.store.add_memory(k, c, s).unwrap().id;
        vec![
            a(MemoryKind::Note, "Sam's email is sam@example.com", "agent"),
            a(MemoryKind::Note, "Sam email: sam@example.com (work)", "reflection"),
            a(MemoryKind::User, "Prefers short replies", "you"),
            a(MemoryKind::Note, "Mail window was blue on Tuesday", "agent"),
            a(MemoryKind::Note, "Lives in Dubai", "cli"),
            a(MemoryKind::User, "Likes tea", "reflection"),
        ]
    }

    fn collect() -> (Emit, Arc<Mutex<Vec<Event>>>) {
        let v = Arc::new(Mutex::new(vec![]));
        let v2 = v.clone();
        (Arc::new(move |e| v2.lock().unwrap().push(e)), v)
    }

    #[test]
    fn parses_json_inside_prose() {
        let o = parse_ops("Sure!\n```json\n{\"merge\":[{\"ids\":[1,2],\"content\":\"x\"}],\"delete\":[3]}\n```").unwrap();
        assert_eq!((o.merge.len(), o.delete.clone()), (1, vec![3]));
        assert!(parse_ops("no json here").is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn merges_and_deletes_agent_memories_only() {
        let rt = Runtime::open_in_memory().unwrap();
        let ids = seed(&rt);
        // The model tries to merge a person's memory, delete a CLI one, and legitimately tidy its own.
        let reply = format!(
            r#"{{"merge":[{{"ids":[{0},{1}],"content":"Sam's work email is sam@example.com"}},{{"ids":[{2},{5}],"content":"hijack"}}],"delete":[{3},{4}],"keep":[]}}"#,
            ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]
        );
        let (emit, evs) = collect();
        let log = dream(&rt, &Fake(reply, Mutex::new(0)), "m", &emit).await.unwrap();
        assert_eq!((log.merged, log.deleted), (1, 1));
        let left = rt.store.list_memories(None).unwrap();
        let text: Vec<&str> = left.iter().map(|m| m.content.as_str()).collect();
        assert!(text.contains(&"Sam's work email is sam@example.com"));
        assert!(!text.iter().any(|t| t.contains("Tuesday")), "own stale note deleted");
        assert!(text.contains(&"Prefers short replies") && text.contains(&"Lives in Dubai") && text.contains(&"Likes tea"));
        assert!(!text.contains(&"hijack"));
        assert_eq!(left.len(), 4);
        assert!(evs.lock().unwrap().iter().any(|e| matches!(e, Event::Dreamed { merged: 1, deleted: 1, .. })));
        assert_eq!(super::log(&rt.store)[0], log);
    }

    #[test]
    fn exact_duplicates_of_a_persons_memory_can_go_but_the_persons_copy_stays() {
        let rt = Runtime::open_in_memory().unwrap();
        let mine = rt.store.add_memory(MemoryKind::User, "Likes tea!", "you").unwrap().id;
        let theirs = rt.store.add_memory(MemoryKind::Note, "Likes tea", "agent").unwrap().id;
        let dup = rt.store.add_memory(MemoryKind::Note, "tmp", "you").unwrap().id; // made an exact dup of `theirs` by an edit
        rt.store.update_memory(dup, "likes   TEA.").unwrap();
        rt.store.add_memory(MemoryKind::Note, "pad one", "you").unwrap();
        rt.store.add_memory(MemoryKind::Note, "pad two", "you").unwrap();
        let ops = Ops { merge: vec![Merge { ids: vec![theirs, dup], content: "ignored".into() }], delete: vec![mine], keep: vec![] };
        let log = apply(&rt, &ops).unwrap();
        let left = rt.store.list_memories(None).unwrap();
        assert_eq!(log.merged, 1);
        assert!(left.iter().any(|m| m.id == dup), "the person's copy is kept, content unchanged");
        assert!(!left.iter().any(|m| m.id == theirs));
        assert!(left.iter().any(|m| m.id == mine), "a person's unique memory is never deleted");
    }

    #[test]
    fn person_written_memories_survive_all_cleanup_paths() {
        let rt = Runtime::open_in_memory().unwrap();
        let a = rt.store.add_memory(MemoryKind::Note, "Likes tea", "you").unwrap().id;
        let b = rt.store.add_memory(MemoryKind::Note, "tmp b", "cli").unwrap().id;
        rt.store.update_memory(b, "likes tea.").unwrap(); // the store dedups on insert; an edit makes the duplicate
        let c = rt.store.add_memory(MemoryKind::Note, "Likes coffee", "you").unwrap().id;
        let d = rt.store.add_memory(MemoryKind::Note, "tmp d", "agent").unwrap().id;
        rt.store.update_memory(d, "Likes coffee").unwrap();
        let e = rt.store.add_memory(MemoryKind::Note, "Owns a cat", "you").unwrap().id;
        rt.store.add_memory(MemoryKind::Note, "pad one", "you").unwrap();
        rt.store.add_memory(MemoryKind::Note, "pad two", "you").unwrap();
        rt.store.add_memory(MemoryKind::Note, "pad three", "you").unwrap();
        // Mixed merge of a person's rows into new text, and a delete of a unique person row: refused.
        let ops = Ops { merge: vec![Merge { ids: vec![a, c, e], content: "x".into() }], delete: vec![e], keep: vec![] };
        apply(&rt, &ops).unwrap();
        assert_eq!(rt.store.list_memories(None).unwrap().len(), 8);
        // Two person-written exact duplicates: one stays. The agent copy of the other goes.
        let ops = Ops { merge: vec![Merge { ids: vec![a, b], content: "y".into() }, Merge { ids: vec![c, d], content: "y".into() }], delete: vec![], keep: vec![] };
        apply(&rt, &ops).unwrap();
        let left = rt.store.list_memories(None).unwrap();
        assert_eq!(left.iter().filter(|m| norm(&m.content) == "likes tea").count(), 1);
        assert!(left.iter().any(|m| m.id == c) && !left.iter().any(|m| m.id == d));
        assert!(left.iter().any(|m| m.id == e));
    }

    #[test]
    fn a_memory_the_person_edited_is_theirs_and_update_keeps_the_source() {
        let rt = Runtime::open_in_memory().unwrap();
        let x = rt.store.add_memory(MemoryKind::Note, "Sam is in Dubai", "agent").unwrap().id;
        let y = rt.store.add_memory(MemoryKind::Note, "Sam lives in Dubai", "agent").unwrap().id;
        rt.store.update_memory(y, "Sam lives in Dubai (confirmed)").unwrap();
        assert_eq!(rt.store.list_memories(None).unwrap().iter().find(|m| m.id == y).unwrap().source, "agent");
        rt.store.edit_memory_by_user(x, "Sam moved to Abu Dhabi").unwrap();
        assert_eq!(rt.store.list_memories(None).unwrap().iter().find(|m| m.id == x).unwrap().source, "you");
        for i in 0..4 {
            rt.store.add_memory(MemoryKind::Note, &format!("pad {i}"), "you").unwrap();
        }
        let ops = Ops { merge: vec![Merge { ids: vec![x, y], content: "overwritten".into() }], delete: vec![x], keep: vec![] };
        apply(&rt, &ops).unwrap();
        let left = rt.store.list_memories(None).unwrap();
        assert!(left.iter().any(|m| m.id == x && m.content == "Sam moved to Abu Dhabi"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_tidy_holds_the_run_slot_and_dream_now_errors_when_busy() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.provider = "openai-compatible".into();
        s.base_url = "http://localhost:1".into();
        s.brain_model = "some-model".into();
        rt.save_settings(&s).unwrap();
        let (emit, _) = collect();
        let slot = rt.try_reserve().unwrap();
        assert!(rt.dream_now(emit.clone()).await.is_err(), "busy with a task");
        assert!(rt.maybe_dream(emit.clone(), 0, 0).await.unwrap().is_none());
        drop(slot);
        // While a tidy runs (here: the reservation stands in for it), a task cannot start.
        let slot = rt.try_reserve().unwrap();
        assert!(rt.try_reserve().is_err());
        drop(slot);
    }

    #[test]
    fn a_wild_reply_cannot_wipe_the_list() {
        let rt = Runtime::open_in_memory().unwrap();
        let ids: Vec<i64> = (0..6).map(|i| rt.store.add_memory(MemoryKind::Note, &format!("fact number {i}"), "agent").unwrap().id).collect();
        let ops = Ops { merge: vec![], delete: ids.clone(), keep: vec![] };
        apply(&rt, &ops).unwrap();
        assert_eq!(rt.store.list_memories(None).unwrap().len(), 3, "at most half is removed");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn idle_and_throttle_rules() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.provider = "openai-compatible".into();
        s.base_url = "http://localhost:1".into(); // a local "model"; never called: we use dream() directly below
        rt.save_settings(&s).unwrap();
        let (emit, _) = collect();
        // Just opened: not idle long enough.
        assert!(rt.maybe_dream(emit.clone(), 600, EVERY_SECS).await.unwrap().is_none());
        // Off by setting.
        s.dream = false;
        rt.save_settings(&s).unwrap();
        assert!(rt.maybe_dream(emit.clone(), 0, 0).await.unwrap().is_none());
        // On, but within the 6h window of the last tidy.
        s.dream = true;
        rt.save_settings(&s).unwrap();
        push_log(&rt.store, &DreamLog { at: chrono::Utc::now().timestamp() - 3600, merged: 0, deleted: 0, changes: vec![] });
        assert!(rt.maybe_dream(emit.clone(), 0, EVERY_SECS).await.unwrap().is_none());
        // The demo brain never dreams.
        s.provider = "demo".into();
        rt.save_settings(&s).unwrap();
        assert!(rt.maybe_dream(emit.clone(), 0, 0).await.unwrap().is_none());
        assert!(rt.dream_now(emit).await.is_err());
    }
}
