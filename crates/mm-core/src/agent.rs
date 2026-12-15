//! The agent loop: look → plan (streamed) → act on each step as it arrives →
//! look again, until `done`. Steps that send, delete, buy or post wait for a
//! short countdown the person can cancel; real mouse movement pauses the run.

use crate::desktop::{Desktop, View};
use crate::events::{Control, CursorPhase, Event, RunStatus, StepStatus};
use crate::tools::{self, describe, risk};
use crate::{Runtime, Settings};
use anyhow::Result;
use mm_input::{Button, MouseSpeed};
use mm_models::{Brain, ChatRequest, Message, StreamEvent, ToolCall, ToolSpec, Usage};
use mm_store::MemoryKind;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};

pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// Controls from the UI, readable without blocking.
#[derive(Default)]
pub struct Inbox {
    stopped: AtomicBool,
    decisions: Mutex<HashMap<u32, bool>>,
    answers: Mutex<VecDeque<String>>,
    steers: Mutex<Vec<String>>,
    notify: Notify,
}

impl Inbox {
    pub fn push(&self, c: Control) {
        match c {
            Control::Stop => self.stopped.store(true, Ordering::SeqCst),
            Control::Approve { id } => {
                self.decisions.lock().unwrap().insert(id, true);
            }
            Control::Cancel { id } => {
                self.decisions.lock().unwrap().insert(id, false);
            }
            Control::Answer { text } => self.answers.lock().unwrap().push_back(text),
            Control::Steer { text } => self.steers.lock().unwrap().push(text),
        }
        self.notify.notify_waiters();
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
    /// Wait for the countdown; true = go ahead.
    async fn countdown(&self, id: u32, secs: u32, needs_ok: bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(secs as u64);
        loop {
            if self.stopped() {
                return false;
            }
            if let Some(d) = self.decisions.lock().unwrap().remove(&id) {
                return d;
            }
            let now = Instant::now();
            if !needs_ok && now >= deadline {
                return true;
            }
            let wait = if needs_ok { Duration::from_millis(500) } else { deadline.saturating_duration_since(now) };
            let _ = tokio::time::timeout(wait.min(Duration::from_millis(500)), self.notify.notified()).await;
        }
    }
    async fn answer(&self, limit: Duration) -> Option<String> {
        let deadline = Instant::now() + limit;
        loop {
            if self.stopped() {
                return None;
            }
            if let Some(a) = self.answers.lock().unwrap().pop_front() {
                return Some(a);
            }
            if Instant::now() >= deadline {
                return None;
            }
            let _ = tokio::time::timeout(Duration::from_millis(500), self.notify.notified()).await;
        }
    }
    fn take_steers(&self) -> Vec<String> {
        std::mem::take(&mut *self.steers.lock().unwrap())
    }
}

pub struct Outcome {
    pub status: RunStatus,
    pub summary: String,
    pub steps: u32,
    pub usage: Usage,
}

struct StepResult {
    text: String,
    /// The window probably changed: ignore the rest of this batch.
    stop_batch: bool,
    finished: Option<(RunStatus, String)>,
    ok: bool,
    recipe: Option<String>,
}

impl StepResult {
    fn ok(text: impl Into<String>) -> Self {
        StepResult { text: text.into(), stop_batch: false, finished: None, ok: true, recipe: None }
    }
    fn fail(text: impl Into<String>) -> Self {
        StepResult { text: text.into(), stop_batch: true, finished: None, ok: false, recipe: None }
    }
}

pub struct Agent {
    pub rt: Arc<Runtime>,
    pub desktop: Arc<dyn Desktop>,
    pub brain: Arc<dyn Brain>,
    pub model: String,
    pub settings: Settings,
    pub inbox: Arc<Inbox>,
    pub emit: Emit,
    pub run_id: i64,
    cursor: Mutex<Option<(f64, f64)>>,
    step_no: Mutex<u32>,
    recipe: Mutex<Vec<String>>,
    /// Risky actions already carried out in this run (by reason).
    risky_done: Mutex<Vec<String>>,
}

fn speed(s: &str) -> MouseSpeed {
    match s {
        "slow" => MouseSpeed::Slow,
        "fast" => MouseSpeed::Fast,
        "instant" => MouseSpeed::Instant,
        _ => MouseSpeed::Normal,
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| anyhow::anyhow!("task failed: {e}"))?
}

impl Agent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rt: Arc<Runtime>,
        desktop: Arc<dyn Desktop>,
        brain: Arc<dyn Brain>,
        model: String,
        settings: Settings,
        inbox: Arc<Inbox>,
        emit: Emit,
        run_id: i64,
    ) -> Self {
        Agent {
            rt,
            desktop,
            brain,
            model,
            settings,
            inbox,
            emit,
            run_id,
            cursor: Mutex::new(None),
            step_no: Mutex::new(0),
            recipe: Mutex::new(vec![]),
            risky_done: Mutex::new(vec![]),
        }
    }

    fn emit(&self, e: Event) {
        (self.emit)(e)
    }

    async fn look(&self) -> Result<View> {
        let d = self.desktop.clone();
        let v = blocking(move || d.snapshot()).await?;
        self.emit(Event::Screen { app: v.app.clone(), window: v.window.clone(), elements: v.nodes.len(), ms: v.took_ms });
        Ok(v)
    }

    /// Glide Marsmelo's own (overlay) cursor to a point. The person's pointer is untouched.
    async fn glide_overlay(&self, x: f64, y: f64) {
        let from = self.cursor.lock().unwrap().or_else(|| self.desktop.mouse()).unwrap_or((x, y));
        let dist = ((x - from.0).powi(2) + (y - from.1).powi(2)).sqrt();
        let ms = match speed(&self.settings.mouse_speed) {
            MouseSpeed::Slow => 520.0,
            MouseSpeed::Normal => 280.0,
            MouseSpeed::Fast => 120.0,
            MouseSpeed::Instant => 0.0,
        } * (0.45 + (dist / 1400.0).min(1.0) * 0.55);
        let frames = ((ms / 16.0) as u32).max(1);
        for i in 1..=frames {
            let t = i as f64 / frames as f64;
            let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
            let arc = (std::f64::consts::PI * t).sin() * (dist * 0.04).min(28.0);
            self.emit(Event::Cursor { x: from.0 + (x - from.0) * e, y: from.1 + (y - from.1) * e - arc, phase: CursorPhase::Move });
            if frames > 1 {
                tokio::time::sleep(Duration::from_millis(16)).await;
            }
        }
        *self.cursor.lock().unwrap() = Some((x, y));
    }

    async fn real_click(&self, x: f64, y: f64, button: Button, count: u32) -> Result<()> {
        let d = self.desktop.clone();
        let emit = self.emit.clone();
        let sp = speed(&self.settings.mouse_speed);
        blocking(move || {
            let mut last = Instant::now() - Duration::from_millis(50);
            d.move_mouse(x, y, sp, &mut |px, py| {
                if last.elapsed() >= Duration::from_millis(14) {
                    emit(Event::Cursor { x: px, y: py, phase: CursorPhase::Move });
                    last = Instant::now();
                }
            })?;
            d.click(x, y, button, count)
        })
        .await?;
        *self.cursor.lock().unwrap() = Some((x, y));
        self.emit(Event::Cursor { x, y, phase: CursorPhase::Click });
        Ok(())
    }

    /// Wait until the person stops moving the mouse for a moment.
    async fn wait_for_still(&self) {
        self.emit(Event::Paused { reason: "You moved the mouse, so I paused. I'll continue when you stop.".into() });
        let mut still_since = Instant::now();
        let mut last = self.desktop.mouse();
        loop {
            if self.inbox.stopped() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            let now = self.desktop.mouse();
            if now != last {
                still_since = Instant::now();
                last = now;
            }
            if still_since.elapsed() >= Duration::from_millis(1500) {
                break;
            }
        }
        self.desktop.reset_takeover();
        self.emit(Event::Resumed);
    }

    fn next_step_no(&self) -> u32 {
        let mut n = self.step_no.lock().unwrap();
        *n += 1;
        *n
    }

    async fn execute(&self, call: &ToolCall, view: &View) -> StepResult {
        let args = &call.arguments;
        let id = args["id"].as_u64().map(|v| v as u32);
        let node = id.and_then(|i| view.node(i)).cloned();
        let mut label = node.as_ref().and_then(|n| n.label.clone());
        if call.name == "click_at" {
            let (x, y) = (args["x"].as_f64(), args["y"].as_f64());
            if x.is_none() || y.is_none() {
                return StepResult::fail("click_at needs numeric x and y");
            }
            let d = self.desktop.clone();
            let (x, y) = (x.unwrap(), y.unwrap());
            label = tokio::task::spawn_blocking(move || d.label_at(x, y)).await.ok().flatten();
        }
        let index = self.next_step_no();
        let text = describe(&call.name, args, label.as_deref());
        let step = |status, detail: Option<String>| Event::Step {
            index,
            tool: call.name.clone(),
            label: text.clone(),
            status,
            detail,
        };

        if self.inbox.stopped() {
            self.emit(step(StepStatus::Cancelled, None));
            return StepResult::fail("stopped");
        }
        if call.arguments.is_null() {
            self.emit(step(StepStatus::Failed, Some("arguments were not valid JSON".into())));
            return StepResult::fail("Your arguments for this tool were not valid JSON. Try again.");
        }
        if id.is_some() && node.is_none() && ["press", "set_text", "click"].contains(&call.name.as_str()) {
            self.emit(step(StepStatus::Failed, Some("not on screen".into())));
            return StepResult::fail(format!("Element [{}] is not on the current screen. Look at the new screen list.", id.unwrap()));
        }
        if self.settings.takeover && self.desktop.user_moved() {
            self.emit(step(StepStatus::Skipped, Some("paused".into())));
            self.wait_for_still().await;
            return StepResult::fail("The person moved the mouse, so this step was skipped. Check the new screen before continuing.");
        }

        self.emit(step(StepStatus::Running, None));
        if let Some(f) = node.as_ref().and_then(|n| n.frame) {
            let (cx, cy) = f.center();
            self.emit(Event::Highlight { rect: f, label: label.clone().unwrap_or_default() });
            if self.settings.move_pointer && call.name != "click" {
                self.glide_overlay(cx, cy).await;
            }
        }

        if let Some(mut reason) = risk(&call.name, args, label.as_deref()) {
            let secs = self.settings.confirm_seconds.max(1);
            // Doing the same risky thing twice in one run is usually a model
            // looping (sending an email twice): always wait for a click then.
            let repeat = self.risky_done.lock().unwrap().contains(&reason);
            let key = reason.clone();
            if repeat {
                reason = format!("Again? {reason} (this already happened once in this task)");
            }
            let needs_click = self.settings.always_ask || repeat;
            self.emit(Event::Confirm { id: index, reason: reason.clone(), seconds: secs, needs_click });
            let go = self.inbox.countdown(index, secs, needs_click).await;
            if go {
                self.risky_done.lock().unwrap().push(key);
            }
            self.emit(Event::ConfirmResolved { id: index, approved: go });
            if !go {
                self.emit(step(StepStatus::Cancelled, Some("cancelled by you".into())));
                return StepResult {
                    text: "The person cancelled this action. Do not try it again; finish or ask what to do instead.".into(),
                    stop_batch: true,
                    finished: None,
                    ok: false,
                    recipe: None,
                };
            }
        }

        let result = self.act(call, view, node.as_ref().map(|n| n.id)).await;
        match &result {
            Ok(r) => {
                let st = if r.ok { StepStatus::Ok } else { StepStatus::Failed };
                self.emit(step(st, if r.ok { None } else { Some(r.text.clone()) }));
                if r.ok && !matches!(call.name.as_str(), "say" | "remember" | "done" | "ask_user" | "wait") {
                    self.recipe.lock().unwrap().push(r.recipe.clone().unwrap_or_else(|| text.clone()));
                }
            }
            Err(e) => self.emit(step(StepStatus::Failed, Some(format!("{e:#}")))),
        }
        result.unwrap_or_else(|e| StepResult::fail(format!("Failed: {e:#}")))
    }

    async fn act(&self, call: &ToolCall, view: &View, id: Option<u32>) -> Result<StepResult> {
        let args = &call.arguments;
        let d = self.desktop.clone();
        let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
        let center = id.and_then(|i| view.node(i)).and_then(|n| n.frame).map(|f| f.center());
        Ok(match call.name.as_str() {
            "press" => {
                let i = id.unwrap_or(0);
                let pressed = blocking(move || d.press(i)).await?;
                if !pressed {
                    let (x, y) = center.ok_or_else(|| anyhow::anyhow!("element has no position to click"))?;
                    self.real_click(x, y, Button::Left, 1).await?;
                } else {
                    self.emit(Event::Cursor { x: center.map(|c| c.0).unwrap_or(0.0), y: center.map(|c| c.1).unwrap_or(0.0), phase: CursorPhase::Click });
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
                StepResult { stop_batch: false, ..StepResult::ok("pressed") }
            }
            "set_text" => {
                let i = id.unwrap_or(0);
                let t = s("text");
                let t2 = t.clone();
                let d2 = d.clone();
                let done = blocking(move || d2.set_text(i, &t2)).await?;
                if !done {
                    if let Some((x, y)) = center {
                        self.real_click(x, y, Button::Left, 1).await?;
                    } else {
                        let d3 = d.clone();
                        blocking(move || d3.focus(i)).await?;
                    }
                    let d4 = d.clone();
                    blocking(move || {
                        d4.key("cmd+a")?;
                        d4.type_text(&t)
                    })
                    .await?;
                }
                StepResult::ok("text set")
            }
            "click" => {
                let (x, y) = center.ok_or_else(|| anyhow::anyhow!("element has no position"))?;
                let button = if args["right"].as_bool() == Some(true) { Button::Right } else { Button::Left };
                let count = if args["double"].as_bool() == Some(true) { 2 } else { 1 };
                self.real_click(x, y, button, count).await?;
                StepResult::ok("clicked")
            }
            "click_at" => {
                let (x, y) = (args["x"].as_f64().unwrap_or(0.0), args["y"].as_f64().unwrap_or(0.0));
                let count = if args["double"].as_bool() == Some(true) { 2 } else { 1 };
                self.real_click(x, y, Button::Left, count).await?;
                StepResult { stop_batch: true, ..StepResult::ok("clicked") }
            }
            "type_text" => {
                let t = s("text");
                blocking(move || d.type_text(&t)).await?;
                StepResult::ok("typed")
            }
            "key" => {
                let c = s("combo");
                blocking(move || d.key(&c)).await?;
                StepResult::ok("pressed keys")
            }
            "scroll" => {
                let amount = args["amount"].as_i64().unwrap_or(3).clamp(1, 10) as i32 * 80;
                let (dx, dy) = match s("direction").as_str() {
                    "up" => (0, amount),
                    "left" => (amount, 0),
                    "right" => (-amount, 0),
                    _ => (0, -amount),
                };
                blocking(move || d.scroll(dx, dy)).await?;
                StepResult { stop_batch: true, ..StepResult::ok("scrolled") }
            }
            "open_app" => {
                let n = s("name");
                blocking(move || d.open_app(&n)).await?;
                StepResult { stop_batch: true, ..StepResult::ok("opened") }
            }
            "open_url" => {
                let u = s("url");
                let u = if u.contains("://") { u } else { format!("https://{u}") };
                blocking(move || d.open_url(&u)).await?;
                StepResult { stop_batch: true, ..StepResult::ok("opened") }
            }
            "wait" => {
                let secs = args["seconds"].as_f64().unwrap_or(1.0).clamp(0.1, 5.0);
                tokio::time::sleep(Duration::from_secs_f64(secs)).await;
                StepResult { stop_batch: true, ..StepResult::ok("waited") }
            }
            "find_on_screen" => {
                let desc = s("description");
                match crate::locate::locate(&self.rt, &*self.desktop, &desc).await {
                    Ok((x, y)) => {
                        self.glide_overlay(x, y).await;
                        StepResult { stop_batch: true, ..StepResult::ok(format!("Found it at x={x:.0}, y={y:.0}. Use click_at.")) }
                    }
                    Err(e) => StepResult::fail(format!("Could not find it: {e:#}")),
                }
            }
            "say" => {
                self.emit(Event::Say { text: s("text") });
                StepResult::ok("shown")
            }
            "remember" => {
                let kind = if s("kind") == "note" { MemoryKind::Note } else { MemoryKind::User };
                let content = s("content");
                self.rt.store.add_memory(kind, &content, "agent")?;
                self.emit(Event::Remembered { kind: kind.as_str().into(), content });
                StepResult::ok("saved")
            }
            "ask_user" => {
                self.emit(Event::AskUser { question: s("question") });
                match self.inbox.answer(Duration::from_secs(600)).await {
                    Some(a) => StepResult { stop_batch: true, ..StepResult::ok(format!("The person answered: {a}")) },
                    None => StepResult {
                        finished: Some((RunStatus::Stopped, "Waiting for your answer timed out.".into())),
                        ..StepResult::fail("no answer")
                    },
                }
            }
            "done" => StepResult { finished: Some((RunStatus::Done, s("summary"))), ..StepResult::ok("done") },
            "delegate" => self.delegate(&s("agent"), &s("task"), &s("folder")).await?,
            name if name.starts_with("mcp_") => {
                let (ok, text) = self.rt.connectors.call(name, args.clone()).await?;
                let text = tools::short(&text, 4000);
                StepResult { ok, stop_batch: false, text, finished: None, recipe: Some(format!("Use {name}")) }
            }
            other => StepResult::fail(format!("Unknown tool {other}")),
        })
    }

    async fn delegate(&self, agent: &str, task: &str, folder: &str) -> Result<StepResult> {
        let kind = if agent == "claude" { mm_agents::AgentKind::ClaudeCode } else { mm_agents::AgentKind::Codex };
        let agents = self.rt.agents().await;
        let Some(info) = agents.iter().find(|a| a.kind == kind) else {
            return Ok(StepResult::fail(format!("{} is not installed on this Mac", kind.label())));
        };
        let emit = self.emit.clone();
        let label = kind.label().to_string();
        let opts = mm_agents::RunOpts {
            cwd: (!folder.is_empty()).then(|| std::path::PathBuf::from(shellexpand(folder))),
            allow_writes: self.settings.delegate_writes,
            model: None,
            timeout_secs: Some(1800),
        };
        let handle = mm_agents::run(info, task, opts, move |ev| {
            let text = match &ev {
                mm_agents::AgentEvent::Text { text } => text.clone(),
                mm_agents::AgentEvent::Tool { name, detail } => format!("{name}: {detail}"),
                mm_agents::AgentEvent::Error { message } => format!("error: {message}"),
                _ => return,
            };
            emit(Event::Delegate { agent: label.clone(), text: tools::short(&text, 400) });
        })?;
        let inbox = self.inbox.clone();
        let canceller = handle.canceller();
        let watcher = tokio::spawn(async move {
            while !inbox.stopped() {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            canceller.cancel();
        });
        struct Abort(tokio::task::JoinHandle<()>);
        impl Drop for Abort {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        let _watcher = Abort(watcher);
        let (ok, text) = handle.wait().await?;
        Ok(StepResult { ok, stop_batch: false, text: tools::short(&text, 6000), finished: None, recipe: None })
    }

    /// Run the task to the end.
    pub async fn run(&self, task: &str, tools: Vec<ToolSpec>, system: String) -> Outcome {
        let started = Instant::now();
        let mut usage = Usage::default();
        let mut steps = 0u32;
        let finish = |status: RunStatus, summary: String, steps: u32, usage: Usage| Outcome { status, summary, steps, usage };
        self.desktop.reset_takeover();

        let mut view = match self.look().await {
            Ok(v) => v,
            Err(e) => return finish(RunStatus::Failed, format!("{e:#}"), 0, usage),
        };
        let mut messages = vec![Message::system(system), Message::user(format!("Task: {task}\n\nScreen:\n{}", view.text))];
        let mut said = String::new();

        for round in 1..=self.settings.max_rounds {
            if self.inbox.stopped() {
                return finish(RunStatus::Stopped, "Stopped.".into(), steps, usage);
            }
            self.emit(Event::Thinking { round });
            let req = ChatRequest {
                model: self.model.clone(),
                messages: messages.clone(),
                tools: tools.clone(),
                max_tokens: 1200,
                temperature: 0.2,
                no_reasoning: self.settings.fast_mode,
            };

            let (tx, mut rx) = mpsc::unbounded_channel::<ToolCall>();
            let tx = Mutex::new(Some(tx));
            let emit = self.emit.clone();
            let on_event = |e: StreamEvent| match e {
                StreamEvent::ToolCall(c) => {
                    if let Some(t) = tx.lock().unwrap().as_ref() {
                        let _ = t.send(c);
                    }
                }
                StreamEvent::Text(t) => emit(Event::Text { text: t }),
            };
            let chat = async {
                let r = self.brain.chat(req, &on_event).await;
                tx.lock().unwrap().take();
                r
            };
            let exec = async {
                let mut results: Vec<(ToolCall, StepResult)> = Vec::new();
                let mut halt = false;
                while let Some(call) = rx.recv().await {
                    if halt || self.inbox.stopped() {
                        results.push((call, StepResult::fail("skipped: the screen changed, look again")));
                        continue;
                    }
                    let r = self.execute(&call, &view).await;
                    halt = r.stop_batch || r.finished.is_some();
                    results.push((call, r));
                }
                results
            };
            let (resp, results) = tokio::join!(chat, exec);
            let resp = match resp {
                Ok(r) => r,
                Err(e) => return finish(RunStatus::Failed, format!("The model failed: {e:#}"), steps, usage),
            };
            usage.add(&resp.usage);
            self.emit(Event::BrainReply { ms: resp.total_ms, first_token_ms: resp.first_token_ms, steps: resp.tool_calls.len() });
            self.emit(Event::Usage { tokens_in: usage.input_tokens, tokens_out: usage.output_tokens, cost_usd: usage.cost_usd });
            steps += results.iter().filter(|(_, r)| r.ok).count() as u32;
            said.push_str(&resp.text);

            if resp.tool_calls.is_empty() {
                // A plain answer: show it and finish.
                let text = if resp.text.trim().is_empty() { "Done.".to_string() } else { resp.text.trim().to_string() };
                return finish(RunStatus::Answered, text, steps, usage);
            }
            if let Some((status, summary)) = results.iter().find_map(|(_, r)| r.finished.clone()) {
                return finish(status, summary, steps, usage);
            }
            if self.inbox.stopped() {
                return finish(RunStatus::Stopped, "Stopped.".into(), steps, usage);
            }

            // Old screens cost tokens and confuse ids: drop them from history.
            for m in messages.iter_mut().skip(1) {
                if m.role == mm_models::Role::User {
                    let t = m.text();
                    if let Some(i) = t.find("Screen") {
                        *m = Message::user(format!("{}(older screen omitted)", &t[..i]));
                    }
                }
            }
            messages.push(Message::assistant(
                (!resp.text.is_empty()).then(|| resp.text.clone()),
                results.iter().map(|(c, _)| c.clone()).collect(),
            ));
            for (c, r) in &results {
                messages.push(Message::tool(&c.id, r.text.clone()));
            }
            view = match self.look().await {
                Ok(v) => v,
                Err(e) => return finish(RunStatus::Failed, format!("{e:#}"), steps, usage),
            };
            let mut next = String::new();
            for s in self.inbox.take_steers() {
                next.push_str(&format!("The person adds: {s}\n\n"));
            }
            let done_so_far = self.recipe();
            if !done_so_far.is_empty() {
                next.push_str(&format!(
                    "Done so far: {}.\nIf that completes the task, call done now. Never repeat a step that already worked.\n\n",
                    done_so_far.join("; ")
                ));
            }
            next.push_str(&format!("Screen now:\n{}", view.text));
            messages.push(Message::user(next));
        }
        let _ = started;
        finish(RunStatus::GaveUp, format!("I stopped after {} rounds without finishing.", self.settings.max_rounds), steps, usage)
    }

    pub fn recipe(&self) -> Vec<String> {
        self.recipe.lock().unwrap().clone()
    }
}

fn shellexpand(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Ok(h) = std::env::var("HOME") {
            return format!("{h}/{rest}");
        }
    }
    p.to_string()
}

/// After a successful run, ask the brain (cheaply) for lasting facts.
pub async fn reflect(rt: &Runtime, brain: &dyn Brain, model: &str, task: &str, summary: &str, emit: &Emit) -> Usage {
    let tools = vec![ToolSpec {
        name: "remember".into(),
        description: "Save one lasting fact about the person (preferences, people they mention, habits).".into(),
        parameters: json!({"type": "object", "properties": {"content": {"type": "string"}}, "required": ["content"]}),
    }];
    let known: Vec<String> = rt.store.list_memories(Some(MemoryKind::User)).unwrap_or_default().into_iter().map(|m| m.content).take(30).collect();
    let req = ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message::system(
                "You extract lasting facts about a person from a task they gave their computer assistant. \
Only facts likely to matter again (names and roles of people, preferred apps, writing style, recurring \
habits). Never secrets, passwords or one-off details. Call remember once per new fact (max 2). If there is \
nothing new, reply with the single word none.",
            ),
            Message::user(format!("Already known:\n- {}\n\nTask: {task}\nResult: {summary}", known.join("\n- "))),
        ],
        tools,
        max_tokens: 200,
        temperature: 0.0,
        no_reasoning: true,
    };
    match brain.chat(req, &|_| {}).await {
        Ok(r) => {
            for c in r.tool_calls.iter().filter(|c| c.name == "remember").take(2) {
                if let Some(content) = c.arguments["content"].as_str().filter(|s| s.len() > 3) {
                    if rt.store.add_memory(MemoryKind::User, content, "reflection").is_ok() {
                        emit(Event::Remembered { kind: "user".into(), content: content.into() });
                    }
                }
            }
            r.usage
        }
        Err(_) => Usage::default(),
    }
}

#[allow(dead_code)]
fn _value(_: Value) {}
