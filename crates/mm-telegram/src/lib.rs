//! Optional Telegram bridge. Off by default. Long-polls the Bot API; only chats
//! paired with a code shown in the Mac app are obeyed, everything else is ignored.
//! Telegram-started runs never auto-proceed on risky steps: they wait for a tap
//! on "Do it" (or any approval from the Mac).

pub mod api;

use anyhow::Result;
use api::Client;
use mm_core::Runtime;
use mm_core::agent::Emit;
use mm_core::events::{Control, Event, RunStatus, StepStatus};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const SETTING: &str = "telegram";
const OFFSET: &str = "telegram_offset";
const PAIR_TTL: Duration = Duration::from_secs(600);
const MAX_PAIR_TRIES: u32 = 5;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PairedChat {
    pub id: i64,
    pub name: String,
}

/// Saved in the store (never the token).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TgSettings {
    pub enabled: bool,
    pub chats: Vec<PairedChat>,
}

pub fn load_settings(rt: &Runtime) -> TgSettings {
    rt.store.get_setting(SETTING).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_settings(rt: &Runtime, s: &TgSettings) -> Result<()> {
    rt.store.set_setting(SETTING, &serde_json::to_string(s)?)
}

#[derive(Clone)]
pub struct Config {
    pub api_base: String,
    pub poll_secs: u64,
    /// At most one batch of step lines per this long.
    pub step_interval: Duration,
    /// Messages older than this (seconds) are dropped, so a restart never replays old tasks.
    pub max_age_secs: i64,
}

impl Default for Config {
    fn default() -> Config {
        Config { api_base: api::DEFAULT_BASE.into(), poll_secs: 25, step_interval: Duration::from_secs(5), max_age_secs: 600 }
    }
}

struct Pairing {
    code: String,
    chat_id: i64,
    name: String,
    expires: Instant,
    tries: u32,
}

/// The run Telegram started, if any.
struct TgRun {
    chat_id: i64,
    run_id: Option<i64>,
    awaiting_answer: bool,
}

#[derive(Default)]
struct Shared {
    pairing: Option<Pairing>,
    run: Option<TgRun>,
    last_error: Option<String>,
}

pub struct Bridge {
    rt: Arc<Runtime>,
    client: Client,
    cfg: Config,
    mirror: Emit,
    shared: Arc<Mutex<Shared>>,
}

fn who(m: &Value) -> String {
    let c = &m["chat"];
    let name = [c["first_name"].as_str(), c["last_name"].as_str()].iter().flatten().copied().collect::<Vec<_>>().join(" ");
    if !name.is_empty() {
        name
    } else {
        c["username"].as_str().or(c["title"].as_str()).unwrap_or("Telegram chat").to_string()
    }
}

fn truncate(s: &str, n: usize) -> String {
    let mut o: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        o.push('…');
    }
    o
}

impl Bridge {
    fn new(rt: Arc<Runtime>, token: &str, cfg: Config, mirror: Emit, shared: Arc<Mutex<Shared>>) -> Arc<Bridge> {
        Arc::new(Bridge { rt, client: Client::new(&cfg.api_base, token), cfg, mirror, shared })
    }

    /// Poll forever (until the task is aborted).
    pub async fn run(self: Arc<Self>) {
        let mut backoff = 1u64;
        loop {
            match self.poll_once().await {
                Ok(()) => {
                    backoff = 1;
                    self.shared.lock().unwrap().last_error = None;
                }
                Err(e) => {
                    self.shared.lock().unwrap().last_error = Some(format!("{e:#}"));
                    tokio::time::sleep(Duration::from_secs(backoff)).await;
                    backoff = (backoff * 2).min(30);
                }
            }
        }
    }

    pub async fn poll_once(self: &Arc<Self>) -> Result<()> {
        let offset: i64 = self.rt.store.get_setting(OFFSET).ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0);
        let updates = self.client.get_updates(offset, self.cfg.poll_secs).await?;
        if let Some(max) = updates.iter().filter_map(|u| u["update_id"].as_i64()).max() {
            // Confirmed before acting: a crash mid-task never re-runs it after restart.
            self.rt.store.set_setting(OFFSET, &(max + 1).to_string())?;
        }
        for u in &updates {
            self.handle_update(u).await;
        }
        Ok(())
    }

    async fn say(&self, chat_id: i64, text: &str) {
        if let Err(e) = self.client.send_message(chat_id, text, None).await {
            self.shared.lock().unwrap().last_error = Some(format!("{e:#}"));
        }
    }

    fn is_paired(&self, chat_id: i64) -> bool {
        load_settings(&self.rt).chats.iter().any(|c| c.id == chat_id)
    }

    async fn handle_update(self: &Arc<Self>, u: &Value) {
        if u.get("callback_query").is_some() {
            self.handle_callback(&u["callback_query"]).await;
        } else if u.get("message").is_some() {
            self.handle_message(&u["message"]).await;
        }
    }

    async fn handle_message(self: &Arc<Self>, m: &Value) {
        let Some(chat_id) = m["chat"]["id"].as_i64() else { return };
        let text = m["text"].as_str().unwrap_or("").trim().to_string();
        if text.is_empty() {
            return;
        }
        let (cmd, rest) = match text.split_once(char::is_whitespace) {
            Some((c, r)) => (c.to_string(), r.trim().to_string()),
            None => (text.clone(), String::new()),
        };
        // "/stop@MyBot" in groups
        let cmd = cmd.split('@').next().unwrap_or("").to_lowercase();

        if !self.is_paired(chat_id) {
            self.handle_stranger(m, chat_id, &cmd, &rest).await;
            return;
        }
        if let Some(date) = m["date"].as_i64()
            && chrono::Utc::now().timestamp() - date > self.cfg.max_age_secs
        {
            return; // too old to be a live request
        }
        match cmd.as_str() {
            "/start" | "/help" => self.say(chat_id, "Send me a task and I will do it on your Mac. /stop cancels the current one. Risky steps wait for your tap on Do it.").await,
            "/stop" => {
                let run = self.shared.lock().unwrap().run.as_ref().and_then(|r| r.run_id);
                match run {
                    Some(id) if self.rt.control_for_run(id, Control::Stop) => self.say(chat_id, "Stopping…").await,
                    _ => self.say(chat_id, "Nothing from Telegram is running.").await,
                }
            }
            c if c.starts_with('/') => self.say(chat_id, "I only know /stop. Send a plain message to give me a task.").await,
            _ => self.handle_text(chat_id, &text).await,
        }
    }

    async fn handle_stranger(&self, m: &Value, chat_id: i64, cmd: &str, rest: &str) {
        let private = m["chat"]["type"].as_str() == Some("private");
        match cmd {
            "/start" if private => {
                let code = {
                    let mut sh = self.shared.lock().unwrap();
                    // Re-use a live code for the same chat so repeated /start cannot churn it.
                    match &sh.pairing {
                        Some(p) if p.chat_id == chat_id && p.expires > Instant::now() && p.tries < MAX_PAIR_TRIES => p.code.clone(),
                        _ => {
                            let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
                            sh.pairing = Some(Pairing { code: code.clone(), chat_id, name: who(m), expires: Instant::now() + PAIR_TTL, tries: 0 });
                            code
                        }
                    }
                };
                let _ = code; // shown only in the Mac app
                self.say(chat_id, "Hi! To pair this chat, open Marsmelo on your Mac (Settings, Telegram). It shows a 6-digit code. Send it here as /pair 123456").await;
            }
            "/pair" if private => {
                let outcome = {
                    let mut sh = self.shared.lock().unwrap();
                    match sh.pairing.as_mut() {
                        Some(p) if p.chat_id == chat_id && p.expires > Instant::now() && p.tries < MAX_PAIR_TRIES => {
                            p.tries += 1;
                            if rest.trim() == p.code {
                                let name = p.name.clone();
                                sh.pairing = None;
                                Some(Ok(name))
                            } else {
                                Some(Err(p.tries >= MAX_PAIR_TRIES))
                            }
                        }
                        _ => None,
                    }
                };
                match outcome {
                    Some(Ok(name)) => {
                        let mut s = load_settings(&self.rt);
                        s.chats.retain(|c| c.id != chat_id);
                        s.chats.push(PairedChat { id: chat_id, name });
                        if save_settings(&self.rt, &s).is_ok() {
                            self.say(chat_id, "Paired. Send me a task and I will do it on your Mac.").await;
                        }
                    }
                    Some(Err(locked)) => {
                        let msg = if locked { "Too many wrong codes. Send /start to get a new one." } else { "That code is not right." };
                        self.say(chat_id, msg).await;
                    }
                    None => {} // no /start from this chat first: ignore
                }
            }
            _ => {} // strangers get nothing
        }
    }

    async fn handle_text(self: &Arc<Self>, chat_id: i64, text: &str) {
        // While our own run is going, a message answers a question or steers it.
        let ctl = {
            let mut sh = self.shared.lock().unwrap();
            sh.run.as_mut().filter(|r| r.chat_id == chat_id).map(|r| {
                let answering = std::mem::take(&mut r.awaiting_answer);
                (r.run_id, answering)
            })
        };
        if let Some((run_id, answering)) = ctl {
            let c = if answering { Control::Answer { text: text.to_string() } } else { Control::Steer { text: text.to_string() } };
            if let Some(id) = run_id
                && self.rt.control_for_run(id, c)
            {
                self.say(chat_id, if answering { "Got it." } else { "Noted, passing that on." }).await;
                return;
            }
        }
        if text.chars().count() > 2000 {
            self.say(chat_id, "That is too long. Keep tasks under 2000 characters.").await;
            return;
        }
        let slot = match self.rt.try_reserve() {
            Ok(s) => s,
            Err(_) => {
                self.say(chat_id, "Marsmelo is already working on something. Send /stop first or wait.").await;
                return;
            }
        };
        let chat = match self.rt.store.create_chat(&format!("Telegram: {}", truncate(text, 40))) {
            Ok(c) => c.id,
            Err(e) => {
                self.say(chat_id, &format!("Could not start: {e:#}")).await;
                return;
            }
        };
        self.shared.lock().unwrap().run = Some(TgRun { chat_id, run_id: None, awaiting_answer: false });
        // Telegram runs always wait for a tap before risky steps.
        let mut settings = self.rt.settings();
        settings.always_ask = true;
        let (tx, rx) = mpsc::unbounded_channel::<Event>();
        let mirror = self.mirror.clone();
        let emit: Emit = Arc::new(move |e: Event| {
            mirror(e.clone());
            let _ = tx.send(e);
        });
        self.say(chat_id, "On it…").await;
        let me = self.clone();
        tokio::spawn(async move { me.forward(chat_id, rx).await });
        let (rt, task, me) = (self.rt.clone(), text.to_string(), self.clone());
        tokio::spawn(async move {
            if let Err(e) = rt.run_reserved(slot, &task, Some(chat), emit, Some(settings)).await {
                me.say(chat_id, &format!("Could not run that: {e:#}")).await;
            }
            me.shared.lock().unwrap().run = None;
        });
    }

    /// Turn a run's events into (throttled) Telegram messages.
    async fn forward(self: Arc<Self>, chat_id: i64, mut rx: mpsc::UnboundedReceiver<Event>) {
        let mut pending: Vec<String> = vec![];
        let mut last_sent = Instant::now() - self.cfg.step_interval;
        loop {
            let ev = if pending.is_empty() {
                rx.recv().await
            } else {
                let wait = self.cfg.step_interval.saturating_sub(last_sent.elapsed());
                match tokio::time::timeout(wait, rx.recv()).await {
                    Ok(e) => e,
                    Err(_) => {
                        self.flush(chat_id, &mut pending, &mut last_sent).await;
                        continue;
                    }
                }
            };
            let Some(ev) = ev else {
                self.flush(chat_id, &mut pending, &mut last_sent).await;
                break;
            };
            match ev {
                Event::RunStarted { run_id, .. } => {
                    if let Some(r) = self.shared.lock().unwrap().run.as_mut() {
                        r.run_id = Some(run_id);
                    }
                }
                Event::Step { status, label, detail, .. } => match status {
                    StepStatus::Ok => pending.push(format!("✓ {label}")),
                    StepStatus::Failed => pending.push(format!("✗ {label}{}", detail.map(|d| format!(" ({})", truncate(&d, 80))).unwrap_or_default())),
                    _ => {}
                },
                Event::Say { text } => pending.push(format!("💬 {text}")),
                Event::Paused { reason } => pending.push(format!("⏸ {reason}")),
                Event::AskUser { question } => {
                    self.flush(chat_id, &mut pending, &mut last_sent).await;
                    if let Some(r) = self.shared.lock().unwrap().run.as_mut() {
                        r.awaiting_answer = true;
                    }
                    self.say(chat_id, &format!("❓ {question}\n(Reply here to answer.)")).await;
                }
                Event::Confirm { id, reason, .. } => {
                    self.flush(chat_id, &mut pending, &mut last_sent).await;
                    let run_id = self.shared.lock().unwrap().run.as_ref().and_then(|r| r.run_id).unwrap_or(0);
                    let kb = json!({"inline_keyboard": [[
                        {"text": "Do it", "callback_data": format!("ok:{run_id}:{id}")},
                        {"text": "Cancel", "callback_data": format!("no:{run_id}:{id}")},
                    ]]});
                    if let Err(e) = self.client.send_message(chat_id, &format!("⚠️ {reason}\nI will not do this unless you tap Do it."), Some(kb)).await {
                        self.shared.lock().unwrap().last_error = Some(format!("{e:#}"));
                    }
                }
                Event::Finished { status, summary, steps, .. } => {
                    self.flush(chat_id, &mut pending, &mut last_sent).await;
                    let text = match status {
                        RunStatus::Done | RunStatus::Answered => format!("✅ {summary}\n({steps} steps)"),
                        RunStatus::Stopped => "⏹ Stopped.".to_string(),
                        RunStatus::Failed | RunStatus::GaveUp => format!("❌ {summary}"),
                    };
                    self.say(chat_id, &text).await;
                    break;
                }
                _ => {}
            }
            if !pending.is_empty() && last_sent.elapsed() >= self.cfg.step_interval {
                self.flush(chat_id, &mut pending, &mut last_sent).await;
            }
        }
    }

    async fn flush(&self, chat_id: i64, pending: &mut Vec<String>, last_sent: &mut Instant) {
        if pending.is_empty() {
            return;
        }
        let text = pending.join("\n");
        pending.clear();
        *last_sent = Instant::now();
        self.say(chat_id, &text).await;
    }

    async fn handle_callback(&self, q: &Value) {
        let id = q["id"].as_str().unwrap_or("").to_string();
        let chat_id = q["message"]["chat"]["id"].as_i64().unwrap_or(0);
        // Only paired chats may press buttons.
        if chat_id == 0 || !self.is_paired(chat_id) {
            return;
        }
        let data = q["data"].as_str().unwrap_or("");
        let parts: Vec<&str> = data.split(':').collect();
        let answer = match parts.as_slice() {
            [verb @ ("ok" | "no"), run, cid] => match (run.parse::<i64>(), cid.parse::<u32>()) {
                (Ok(run), Ok(cid)) => {
                    let own = self.shared.lock().unwrap().run.as_ref().is_some_and(|r| r.chat_id == chat_id && r.run_id == Some(run));
                    let c = if *verb == "ok" { Control::Approve { id: cid } } else { Control::Cancel { id: cid } };
                    if own && self.rt.control_for_run(run, c) {
                        if *verb == "ok" { "Doing it" } else { "Cancelled" }
                    } else {
                        "That task is not waiting any more"
                    }
                }
                _ => "Unknown button",
            },
            _ => "Unknown button",
        };
        let _ = self.client.answer_callback(&id, answer).await;
    }
}

/// Starts and stops the bridge as settings change; the app holds one of these.
pub struct TelegramService {
    rt: Arc<Runtime>,
    cfg: Config,
    mirror: Emit,
    token: Box<dyn Fn() -> Option<String> + Send + Sync>,
    shared: Arc<Mutex<Shared>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl TelegramService {
    /// `mirror` also receives every event of Telegram-started runs (so the Mac UI shows them).
    pub fn new(rt: Arc<Runtime>, mirror: Emit) -> Arc<TelegramService> {
        Self::with(rt, mirror, Config::default(), Box::new(api::keychain_token))
    }

    pub fn with(rt: Arc<Runtime>, mirror: Emit, cfg: Config, token: Box<dyn Fn() -> Option<String> + Send + Sync>) -> Arc<TelegramService> {
        Arc::new(TelegramService { rt, cfg, mirror, token, shared: Arc::default(), task: Mutex::new(None) })
    }

    /// Start polling when enabled and a token exists, otherwise stop. Call from a tokio context.
    pub fn apply(&self) {
        let mut t = self.task.lock().unwrap();
        if let Some(h) = t.take() {
            h.abort();
        }
        {
            let mut sh = self.shared.lock().unwrap();
            sh.pairing = None;
        }
        let token = (self.token)();
        if !load_settings(&self.rt).enabled {
            return;
        }
        match token {
            Some(tok) => {
                let b = Bridge::new(self.rt.clone(), &tok, self.cfg.clone(), self.mirror.clone(), self.shared.clone());
                *t = Some(tokio::spawn(b.run()));
            }
            None => self.shared.lock().unwrap().last_error = Some("Paste your bot token first.".into()),
        }
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<()> {
        let mut s = load_settings(&self.rt);
        s.enabled = enabled;
        save_settings(&self.rt, &s)?;
        self.apply();
        Ok(())
    }

    pub fn remove_chat(&self, id: i64) -> Result<()> {
        let mut s = load_settings(&self.rt);
        s.chats.retain(|c| c.id != id);
        save_settings(&self.rt, &s)
    }

    pub fn status(&self) -> Value {
        let s = load_settings(&self.rt);
        let running = self.task.lock().unwrap().is_some();
        let sh = self.shared.lock().unwrap();
        let pairing = sh.pairing.as_ref().filter(|p| p.expires > Instant::now() && p.tries < MAX_PAIR_TRIES).map(|p| json!({"code": p.code, "name": p.name, "expires_in": p.expires.saturating_duration_since(Instant::now()).as_secs()}));
        json!({"enabled": s.enabled, "has_token": (self.token)().is_some(), "running": running, "error": sh.last_error, "pairing": pairing, "chats": s.chats})
    }
}

#[cfg(test)]
mod tests;
