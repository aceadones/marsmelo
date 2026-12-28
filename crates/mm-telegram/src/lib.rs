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
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const SETTING: &str = "telegram";
const OFFSET: &str = "telegram_offset";
const PAIR_TTL: Duration = Duration::from_secs(600);
const MAX_PAIR_TRIES: u32 = 5;
/// The pairing code is this many digits (1 in 100 million per guess).
const CODE_DIGITS: u32 = 8;
/// Remember at most this many chats that locked themselves out.
const MAX_LOCK_ENTRIES: usize = 1000;
/// At most this many chats may hold a pending challenge at once.
const MAX_PENDING_PAIRINGS: usize = 5;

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
    /// How hard pairing guesses are slowed down.
    pub pair: PairPolicy,
}

/// Pairing guesses are limited three ways: 5 wrong codes lock that chat out (longer each time it
/// happens again), too many wrong codes from anyone pause pairing for everybody, and the code
/// itself is 8 digits. Without this, repeating /start gave a fresh code and 5 fresh guesses forever.
#[derive(Clone, Debug)]
pub struct PairPolicy {
    /// A chat that used up its guesses cannot start pairing again for this long; doubles each repeat.
    pub chat_lock: Duration,
    /// ...but never longer than this.
    pub chat_lock_max: Duration,
    /// This many wrong codes from all chats within `window` pause pairing for everyone.
    pub global_max_fails: usize,
    pub window: Duration,
    /// How long that pause lasts.
    pub global_lock: Duration,
}

impl Default for PairPolicy {
    fn default() -> PairPolicy {
        PairPolicy {
            chat_lock: Duration::from_secs(15 * 60),
            chat_lock_max: Duration::from_secs(24 * 3600),
            global_max_fails: 20,
            window: Duration::from_secs(3600),
            global_lock: Duration::from_secs(3600),
        }
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            api_base: api::DEFAULT_BASE.into(),
            poll_secs: 25,
            step_interval: Duration::from_secs(5),
            max_age_secs: 600,
            pair: PairPolicy::default(),
        }
    }
}

struct Pairing {
    code: String,
    chat_id: i64,
    name: String,
    username: Option<String>,
    expires: Instant,
    tries: u32,
}

/// The run Telegram started, if any.
struct TgRun {
    /// Identity of this Telegram run; every later mutation checks it.
    key: u64,
    chat_id: i64,
    run_id: Option<i64>,
    awaiting_answer: bool,
    /// The confirmation currently on screen (a button may be used once).
    pending_confirm: Option<u32>,
    /// To cut the run off if its chat is removed before it has a run id.
    aborts: Vec<tokio::task::AbortHandle>,
}

/// A chat that used up its pairing guesses.
struct ChatLock {
    lockouts: u32,
    until: Instant,
}

#[derive(Default)]
struct Shared {
    /// One pending challenge per chat.
    pairings: HashMap<i64, Pairing>,
    /// Chats locked out of pairing (survives stopping and starting the bridge).
    locks: HashMap<i64, ChatLock>,
    /// When recent wrong codes were sent, from any chat.
    fails: std::collections::VecDeque<Instant>,
    /// Pairing is paused for everyone until then.
    paused_until: Option<Instant>,
    run: Option<TgRun>,
    next_key: u64,
    last_error: Option<String>,
}

/// Stop the Telegram run (of `chat`, or any) and drop its state at once.
fn cancel_runs(rt: &Runtime, shared: &Mutex<Shared>, chat: Option<i64>) {
    let taken = {
        let mut sh = shared.lock().unwrap();
        if sh.run.as_ref().is_some_and(|r| chat.is_none_or(|c| r.chat_id == c)) { sh.run.take() } else { None }
    };
    let Some(r) = taken else { return };
    match r.run_id {
        Some(id) => {
            rt.control_for_run(id, Control::Stop);
            // Only the forwarder must go quiet; the run ends itself on Stop.
            if let Some(f) = r.aborts.first() {
                f.abort();
            }
        }
        None => r.aborts.iter().for_each(|a| a.abort()),
    }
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

/// What a wrong pairing code led to.
enum Lockout {
    None,
    /// This chat used up its guesses.
    Chat,
    /// Too many wrong codes overall: pairing is paused for everyone.
    Everyone,
}

/// Compare codes without stopping at the first different character.
fn codes_equal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn username(m: &Value) -> Option<String> {
    m["chat"]["username"].as_str().or(m["from"]["username"].as_str()).map(|u| truncate(u, 40))
}

fn is_forwarded(m: &Value) -> bool {
    ["forward_origin", "forward_from", "forward_from_chat", "forward_date", "forward_sender_name", "forward_from_message_id", "is_automatic_forward"].iter().any(|k| m.get(*k).is_some_and(|v| !v.is_null()))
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
        // Only updates at or after the cursor, once each, even if upstream misbehaves.
        let mut seen = std::collections::HashSet::new();
        let updates: Vec<&Value> = updates.iter().filter(|u| u["update_id"].as_i64().is_some_and(|id| id >= offset && seen.insert(id))).collect();
        if let Some(next) = updates.iter().filter_map(|u| u["update_id"].as_i64()).max().and_then(|m| m.checked_add(1)) {
            // Confirmed before acting: a crash mid-task never re-runs it after restart.
            self.rt.store.set_setting(OFFSET, &next.to_string())?;
        }
        for u in updates {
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
        // A live request has a date inside a sane window; missing, old or future dates are dropped.
        let now = chrono::Utc::now().timestamp();
        match m["date"].as_i64() {
            Some(d) if d <= now.saturating_add(120) && now.checked_sub(d).is_some_and(|age| age <= self.cfg.max_age_secs) => {}
            _ => return,
        }
        // Forwarded text was written by someone else: never a task, answer or steer.
        if is_forwarded(m) {
            self.say(chat_id, "That message was forwarded, so I will not treat it as a task: someone else may have written it. Type the task yourself.").await;
            return;
        }
        match cmd.as_str() {
            "/start" | "/help" => self.say(chat_id, "Send me a task and I will do it on your Mac. /stop cancels the current one. Risky steps wait for your tap on Do it.").await,
            "/stop" => {
                // Only the chat that started the run may stop it.
                let run = self.shared.lock().unwrap().run.as_ref().filter(|r| r.chat_id == chat_id).and_then(|r| r.run_id);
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
        if !private || !matches!(cmd, "/start" | "/pair") {
            return; // strangers get nothing
        }
        // Locked out (this chat) or paused (everyone): silence. The Mac's Settings shows why.
        if self.pairing_blocked(chat_id) {
            return;
        }
        match cmd {
            "/start" => {
                let reply = {
                    let mut sh = self.shared.lock().unwrap();
                    let now = Instant::now();
                    sh.pairings.retain(|_, p| p.expires > now && p.tries < MAX_PAIR_TRIES);
                    if sh.pairings.contains_key(&chat_id) {
                        None // this chat already has a live challenge: repeated /start cannot churn it
                    } else if sh.pairings.len() >= MAX_PENDING_PAIRINGS {
                        Some("Pairing is busy right now. Try again in a few minutes.")
                    } else {
                        let code = format!("{:0width$}", rand::thread_rng().gen_range(0..10u64.pow(CODE_DIGITS)), width = CODE_DIGITS as usize);
                        sh.pairings.insert(chat_id, Pairing { code, chat_id, name: who(m), username: username(m), expires: now + PAIR_TTL, tries: 0 });
                        None
                    }
                };
                // The code is shown only in the Mac app.
                let text = reply.unwrap_or("Hi! To pair this chat, open Marsmelo on your Mac (Settings, Telegram). It shows an 8-digit code next to this chat's name. Send it here as /pair 12345678");
                self.say(chat_id, text).await;
            }
            _ => {
                let outcome = {
                    let mut sh = self.shared.lock().unwrap();
                    let now = Instant::now();
                    // Only this chat's own challenge is looked at; others are untouched.
                    let verdict = match sh.pairings.get_mut(&chat_id) {
                        Some(p) if p.expires > now && p.tries < MAX_PAIR_TRIES => {
                            p.tries += 1;
                            if codes_equal(rest.trim(), &p.code) { Ok(p.name.clone()) } else { Err(p.tries >= MAX_PAIR_TRIES) }
                        }
                        _ => return, // no /start from this chat first: ignore
                    };
                    match verdict {
                        Ok(name) => {
                            sh.pairings.remove(&chat_id);
                            Some(Ok(name))
                        }
                        Err(out_of_tries) => Some(Err(self.record_wrong_code(&mut sh, chat_id, out_of_tries, now))),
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
                    Some(Err(Lockout::None)) => self.say(chat_id, "That code is not right.").await,
                    Some(Err(Lockout::Chat)) => self.say(chat_id, "Too many wrong codes. Pairing is locked for this chat for a while.").await,
                    Some(Err(Lockout::Everyone)) => {} // paused for everyone: stay silent
                    None => {}
                }
            }
        }
    }

    /// Is this chat locked out of pairing, or is pairing paused for everyone?
    fn pairing_blocked(&self, chat_id: i64) -> bool {
        let mut sh = self.shared.lock().unwrap();
        let now = Instant::now();
        if sh.paused_until.is_some_and(|t| t > now) {
            return true;
        }
        sh.paused_until = None;
        sh.locks.get(&chat_id).is_some_and(|l| l.until > now)
    }

    /// Count a wrong code against the chat and against everyone. Returns what that triggered.
    fn record_wrong_code(&self, sh: &mut Shared, chat_id: i64, out_of_tries: bool, now: Instant) -> Lockout {
        let pol = &self.cfg.pair;
        while sh.fails.front().is_some_and(|t| now.duration_since(*t) > pol.window) {
            sh.fails.pop_front();
        }
        sh.fails.push_back(now);
        if sh.fails.len() >= pol.global_max_fails {
            // Somebody is guessing: stop all pairing for a while and drop every open challenge.
            sh.paused_until = Some(now + pol.global_lock);
            sh.fails.clear();
            sh.pairings.clear();
            return Lockout::Everyone;
        }
        if out_of_tries {
            if sh.locks.len() >= MAX_LOCK_ENTRIES {
                sh.locks.retain(|_, l| l.until > now);
            }
            let lock = sh.locks.entry(chat_id).or_insert(ChatLock { lockouts: 0, until: now });
            lock.lockouts = lock.lockouts.saturating_add(1);
            let factor = 1u32.checked_shl(lock.lockouts.saturating_sub(1).min(16)).unwrap_or(u32::MAX);
            lock.until = now + pol.chat_lock.saturating_mul(factor).min(pol.chat_lock_max);
            sh.pairings.remove(&chat_id);
            return Lockout::Chat;
        }
        Lockout::None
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
        let key = {
            let mut sh = self.shared.lock().unwrap();
            sh.next_key += 1;
            let key = sh.next_key;
            sh.run = Some(TgRun { key, chat_id, run_id: None, awaiting_answer: false, pending_confirm: None, aborts: vec![] });
            key
        };
        // Telegram runs always wait for a tap before risky steps.
        let mut settings = self.rt.settings();
        settings.always_ask = true;
        let (tx, rx) = mpsc::unbounded_channel::<Event>();
        let mirror = self.mirror.clone();
        let emit: Emit = Arc::new(move |e: Event| {
            mirror(e.clone());
            let _ = tx.send(e);
        });
        // The acknowledgment goes out from the forwarder, never on the polling path,
        // so /stop is handled while it is in flight.
        let me = self.clone();
        let fwd = tokio::spawn(async move {
            me.say(chat_id, "On it…").await;
            me.forward(chat_id, key, rx).await
        });
        let (rt, task, me) = (self.rt.clone(), text.to_string(), self.clone());
        let runner = tokio::spawn(async move {
            if let Err(e) = rt.run_reserved_from(mm_core::RunOrigin::Telegram, slot, &task, Some(chat), emit, Some(settings)).await
                && me.run_is(key)
            {
                me.say(chat_id, &format!("Could not run that: {e:#}")).await;
            }
            let mut sh = me.shared.lock().unwrap();
            if sh.run.as_ref().is_some_and(|r| r.key == key) {
                sh.run = None;
            }
        });
        if let Some(r) = self.shared.lock().unwrap().run.as_mut().filter(|r| r.key == key) {
            r.aborts = vec![fwd.abort_handle(), runner.abort_handle()];
        }
    }

    /// Turn a run's events into (throttled) Telegram messages.
    async fn forward(self: Arc<Self>, chat_id: i64, key: u64, mut rx: mpsc::UnboundedReceiver<Event>) {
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
                    if let Some(r) = self.shared.lock().unwrap().run.as_mut().filter(|r| r.key == key) {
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
                Event::AskUser { question, .. } => {
                    self.flush(chat_id, &mut pending, &mut last_sent).await;
                    if let Some(r) = self.shared.lock().unwrap().run.as_mut().filter(|r| r.key == key) {
                        r.awaiting_answer = true;
                    }
                    self.say(chat_id, &format!("❓ {question}\n(Reply here to answer.)")).await;
                }
                Event::Confirm { id, reason, .. } => {
                    self.flush(chat_id, &mut pending, &mut last_sent).await;
                    let run_id = {
                        let mut sh = self.shared.lock().unwrap();
                        match sh.run.as_mut().filter(|r| r.key == key) {
                            Some(r) => {
                                r.pending_confirm = Some(id);
                                r.run_id.unwrap_or(0)
                            }
                            None => break, // revoked or replaced: say nothing more
                        }
                    };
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

    fn run_is(&self, key: u64) -> bool {
        self.shared.lock().unwrap().run.as_ref().is_some_and(|r| r.key == key)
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
        let private = q["message"]["chat"]["type"].as_str().is_none_or(|t| t == "private");
        // Only a paired chat, pressed by that chat's own user, in a private chat.
        if chat_id == 0 || !private || q["from"]["id"].as_i64() != Some(chat_id) || !self.is_paired(chat_id) {
            return;
        }
        let data = q["data"].as_str().unwrap_or("");
        let parts: Vec<&str> = data.split(':').collect();
        let answer = match parts.as_slice() {
            [verb @ ("ok" | "no"), run, cid] => match (run.parse::<i64>(), cid.parse::<u32>()) {
                (Ok(run), Ok(cid)) => {
                    // Single use: the confirmation must still be the pending one of this chat's run.
                    let own = {
                        let mut sh = self.shared.lock().unwrap();
                        match sh.run.as_mut() {
                            Some(r) if r.chat_id == chat_id && r.run_id == Some(run) && r.pending_confirm == Some(cid) => {
                                r.pending_confirm = None;
                                true
                            }
                            _ => false,
                        }
                    };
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
    /// Is a token saved, without reading it. None: look at `token` itself.
    has_token: Option<fn() -> bool>,
    shared: Arc<Mutex<Shared>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl TelegramService {
    /// `mirror` also receives every event of Telegram-started runs (so the Mac UI shows them).
    pub fn new(rt: Arc<Runtime>, mirror: Emit) -> Arc<TelegramService> {
        Self::build(rt, mirror, Config::default(), Box::new(api::keychain_token), Some(api::has_keychain_token))
    }

    pub fn with(rt: Arc<Runtime>, mirror: Emit, cfg: Config, token: Box<dyn Fn() -> Option<String> + Send + Sync>) -> Arc<TelegramService> {
        Self::build(rt, mirror, cfg, token, None)
    }

    fn build(rt: Arc<Runtime>, mirror: Emit, cfg: Config, token: Box<dyn Fn() -> Option<String> + Send + Sync>, has_token: Option<fn() -> bool>) -> Arc<TelegramService> {
        Arc::new(TelegramService { rt, cfg, mirror, token, has_token, shared: Arc::default(), task: Mutex::new(None) })
    }

    /// Start polling when enabled and a token exists, otherwise stop. Call from a tokio context.
    pub fn apply(&self) {
        let mut t = self.task.lock().unwrap();
        if let Some(h) = t.take() {
            h.abort();
        }
        // Stopping or restarting the bridge drops pending pairings and cuts off any run it started.
        self.shared.lock().unwrap().pairings.clear();
        cancel_runs(&self.rt, &self.shared, None);
        if !load_settings(&self.rt).enabled {
            return;
        }
        let token = (self.token)();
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
        save_settings(&self.rt, &s)?;
        // Removing a chat revokes it now: its run is stopped and its state released.
        self.shared.lock().unwrap().pairings.remove(&id);
        cancel_runs(&self.rt, &self.shared, Some(id));
        Ok(())
    }

    pub fn status(&self) -> Value {
        let s = load_settings(&self.rt);
        let running = self.task.lock().unwrap().is_some();
        let has_token = self.has_token.map_or_else(|| (self.token)().is_some(), |f| f());
        let sh = self.shared.lock().unwrap();
        let mut live: Vec<&Pairing> = sh.pairings.values().filter(|p| p.expires > Instant::now() && p.tries < MAX_PAIR_TRIES).collect();
        live.sort_by_key(|p| (p.expires, p.chat_id));
        let pairings: Vec<Value> = live.iter().map(|p| json!({"chat_id": p.chat_id, "code": p.code, "name": p.name, "username": p.username, "expires_in": p.expires.saturating_duration_since(Instant::now()).as_secs()})).collect();
        // `pairing` is the oldest pending one, for older callers.
        let pairing = pairings.first().cloned();
        // Seconds pairing stays paused for everyone after too many wrong codes (0 = not paused).
        let paused = sh.paused_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs()).unwrap_or(0);
        json!({"enabled": s.enabled, "has_token": has_token, "running": running, "error": sh.last_error, "pairing": pairing, "pairings": pairings, "pairing_paused": paused, "chats": s.chats})
    }
}

#[cfg(test)]
mod tests;
