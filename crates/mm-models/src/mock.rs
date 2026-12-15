//! An offline "brain" for demos and tests. It understands a few plain
//! patterns ("open Safari", "go to example.com", "click New Message",
//! "type hello", "press cmd+n") and otherwise explains how to add a real model.

use crate::{Brain, ChatRequest, ChatResponse, Role, StreamEvent, ToolCall, Usage};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::json;

#[derive(Default, Clone)]
pub struct MockBrain;

/// Split a task into steps at ", then ", ";", ". " or a line break, but never
/// inside double quotes (so typed text keeps its semicolons and newlines).
fn split_steps(task: &str) -> Vec<String> {
    const SEPS: [&str; 6] = [", then ", " and then ", " then ", "; ", ". ", "\n"];
    let mut steps = vec![];
    let mut cur = String::new();
    let mut in_quote = false;
    let mut i = 0;
    while i < task.len() {
        let rest = &task[i..];
        let c = rest.chars().next().unwrap();
        if c == '"' {
            in_quote = !in_quote;
        }
        if !in_quote
            && let Some(sep) = SEPS.iter().find(|s| rest.to_lowercase().starts_with(*s))
        {
            steps.push(std::mem::take(&mut cur));
            i += sep.len();
            continue;
        }
        cur.push(c);
        i += c.len_utf8();
    }
    steps.push(cur);
    steps.into_iter().map(|p| p.trim().trim_end_matches('.').trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// The user's task out of the first user message ("Task: ...\n\nScreen:...").
fn extract_task(first_user: &str) -> String {
    let t = first_user.strip_prefix("Task: ").unwrap_or(first_user);
    let end = ["\n\nScreen:", "\n\n(older screen omitted)"].iter().filter_map(|m| t.find(m)).min();
    match end {
        Some(e) => t[..e].to_string(),
        None => t.trim_end().to_string(),
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = s.to_lowercase();
    prefixes.iter().find(|p| lower.starts_with(*p)).map(|p| s[p.len()..].trim())
}

/// Find "[12] Button "New Message"" style lines in the snapshot text.
fn find_id(snapshot: &str, label: &str) -> Option<u32> {
    let want = label.trim_matches('"').to_lowercase();
    let mut best: Option<(u32, bool)> = None;
    for line in snapshot.lines() {
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some(end) = rest.find(']') else { continue };
        let Ok(id) = rest[..end].parse::<u32>() else { continue };
        if line.contains("(text)") {
            continue;
        }
        let quoted = line.split('"').nth(1).unwrap_or("").to_lowercase();
        if quoted == want {
            return Some(id);
        }
        if best.is_none() && quoted.contains(&want) {
            best = Some((id, false));
        }
    }
    best.map(|b| b.0)
}

fn plan_step(step: &str, snapshot: &str, n: usize) -> Option<ToolCall> {
    let id = format!("mock_{n}");
    let call = |name: &str, arguments: serde_json::Value| Some(ToolCall { id: id.clone(), name: name.into(), arguments });
    if let Some(app) = strip_prefix_ci(step, &["open the app ", "open app ", "launch ", "switch to ", "open "]) {
        if app.contains('.') && !app.contains(' ') && !app.ends_with(".app") {
            let url = if app.starts_with("http") { app.to_string() } else { format!("https://{app}") };
            return call("open_url", json!({"url": url}));
        }
        return call("open_app", json!({"name": app}));
    }
    if let Some(url) = strip_prefix_ci(step, &["go to ", "visit ", "browse to "]) {
        let url = if url.starts_with("http") { url.to_string() } else { format!("https://{url}") };
        return call("open_url", json!({"url": url}));
    }
    if let Some(keys) = strip_prefix_ci(step, &["press key ", "shortcut ", "press "]) {
        if keys.contains('+') || crate_keys().contains(&keys.to_lowercase().as_str()) {
            return call("key", json!({"combo": keys.to_lowercase()}));
        }
        if let Some(id) = find_id(snapshot, keys) {
            return call("press", json!({"id": id}));
        }
    }
    if let Some(label) = strip_prefix_ci(step, &["click on ", "click ", "tap ", "choose ", "select "]) {
        return match find_id(snapshot, label) {
            Some(id) => call("press", json!({"id": id})),
            None => call("ask_user", json!({"question": format!("I can't see \"{label}\" on screen. Where is it?")})),
        };
    }
    if let Some(text) = strip_prefix_ci(step, &["type ", "write ", "enter "]) {
        return call("type_text", json!({"text": text.trim_matches('"')}));
    }
    if let Some(fact) = strip_prefix_ci(step, &["remember that ", "remember "]) {
        return call("remember", json!({"kind": "user", "content": fact}));
    }
    if let Some(s) = strip_prefix_ci(step, &["wait "]) {
        let secs: f64 = s.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(1.0);
        return call("wait", json!({"seconds": secs}));
    }
    None
}

fn is_click(step: &str) -> bool {
    strip_prefix_ci(step, &["click on ", "click ", "tap ", "choose ", "select "]).is_some()
}

fn crate_keys() -> &'static [&'static str] {
    &["return", "enter", "esc", "escape", "tab", "space", "delete", "up", "down", "left", "right"]
}

#[async_trait]
impl Brain for MockBrain {
    fn name(&self) -> String {
        "Offline demo".into()
    }

    async fn chat(&self, req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
        let task = req
            .messages
            .iter()
            .find(|m| m.role == Role::User)
            .map(|m| m.text())
            .unwrap_or_default();
        let task = extract_task(&task);
        let snapshot = req.messages.iter().rev().find(|m| m.role == Role::User).map(|m| m.text()).unwrap_or_default();
        // One step per round, so every step sees a fresh screen.
        let round = req.messages.iter().filter(|m| m.role == Role::Assistant).count();
        let mut out = ChatResponse { model: "mock".into(), usage: Usage::default(), ..Default::default() };
        let steps = split_steps(&task);
        let can_plan = |s: &String| plan_step(s, "", 0).is_some() || is_click(s);
        if round == 0
            && let Some(bad) = steps.iter().find(|s| !can_plan(s))
        {
            let t = format!(
                "I couldn't plan the step \"{bad}\". The offline demo brain only understands simple steps like \"open Safari\", \
                 \"go to example.com\", \"click New Message\" or \"type hello\". Add an OpenRouter key in Settings → Models for real tasks."
            );
            on_event(StreamEvent::Text(t.clone()));
            out.text = t;
            return Ok(out);
        }
        let planned: Vec<&String> = steps.iter().filter(|s| can_plan(s)).collect();
        if round > 0 && round >= planned.len() {
            let call = ToolCall { id: "mock_done".into(), name: "done".into(), arguments: json!({"summary": format!("Done: {task} (offline demo brain).")}) };
            on_event(StreamEvent::ToolCall(call.clone()));
            out.tool_calls.push(call);
            return Ok(out);
        }
        if let Some(c) = planned.get(round).and_then(|s| plan_step(s, &snapshot, round)) {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            on_event(StreamEvent::ToolCall(c.clone()));
            out.tool_calls.push(c);
        }
        if out.tool_calls.is_empty() {
            let t = "I'm the offline demo brain, so I only understand simple steps like \"open Safari\", \
                     \"go to example.com\", \"click New Message\" or \"type hello\". Add an OpenRouter key in \
                     Settings → Models to run real tasks.";
            on_event(StreamEvent::Text(t.into()));
            out.text = t.into();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Message;

    fn req(task: &str, snap: &str) -> ChatRequest {
        ChatRequest {
            model: "mock".into(),
            messages: vec![Message::system("s"), Message::user(format!("Task: {task}\n\nScreen:\n{snap}"))],
            tools: vec![],
            max_tokens: 100,
            temperature: 0.0,
            no_reasoning: true,
        }
    }

    fn after(mut r: ChatRequest, rounds: usize) -> ChatRequest {
        for _ in 0..rounds {
            r.messages.push(Message::assistant(None, vec![]));
        }
        r
    }

    #[tokio::test]
    async fn plans_one_step_per_round() {
        let snap = "App: Mail | Window: Inbox\n[1] Button \"New Message\"\n[2] TextField \"Search\"\n";
        let task = "open Mail, then click new message, then type hello";
        let mut names = vec![];
        for round in 0..4 {
            let r = MockBrain.chat(after(req(task, snap), round), &|_| {}).await.unwrap();
            names.push(r.tool_calls[0].name.clone());
            if round == 1 {
                assert_eq!(r.tool_calls[0].arguments["id"], 1);
            }
        }
        assert_eq!(names, vec!["open_app", "press", "type_text", "done"]);
    }

    #[tokio::test]
    async fn urls_and_keys() {
        let r = MockBrain.chat(req("go to example.com then press cmd+l", ""), &|_| {}).await.unwrap();
        assert_eq!(r.tool_calls[0].arguments["url"], "https://example.com");
        let r = MockBrain.chat(after(req("go to example.com then press cmd+l", ""), 1), &|_| {}).await.unwrap();
        assert_eq!(r.tool_calls[0].arguments["combo"], "cmd+l");
    }

    #[tokio::test]
    async fn explains_when_unknown() {
        let r = MockBrain.chat(req("solve world hunger", ""), &|_| {}).await.unwrap();
        assert!(r.tool_calls.is_empty() && r.text.contains("couldn't plan"), "{r:?}");
    }

    #[tokio::test]
    async fn unplannable_step_is_not_reported_done() {
        let r = MockBrain.chat(req("open Mail then solve world hunger", ""), &|_| {}).await.unwrap();
        assert!(r.tool_calls.is_empty() && r.text.contains("solve world hunger"), "{r:?}");
    }

    #[test]
    fn splits_only_outside_quotes() {
        assert_eq!(split_steps("type \"A; B\""), vec!["type \"A; B\""]);
        assert_eq!(split_steps("type \"A\nB\""), vec!["type \"A\nB\""]);
        assert_eq!(split_steps("open Mail, then type \"x, then y\"\nclick Send"), vec!["open Mail", "type \"x, then y\"", "click Send"]);
    }

    #[tokio::test]
    async fn typed_text_keeps_semicolons_and_newlines() {
        for (task, want) in [("type \"A; B\"", "A; B"), ("type \"A\nB\"", "A\nB")] {
            let r = MockBrain.chat(req(task, ""), &|_| {}).await.unwrap();
            assert_eq!(r.tool_calls[0].arguments["text"], want);
        }
    }

    #[test]
    fn task_survives_newlines_and_omitted_screens() {
        assert_eq!(extract_task("Task: a\nb\n\nScreen:\nx"), "a\nb");
        assert_eq!(extract_task("Task: a\nb\n\n(older screen omitted)"), "a\nb");
    }
}
