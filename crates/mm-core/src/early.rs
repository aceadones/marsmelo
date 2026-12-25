//! Early start: begin acting while the person is still talking.
//!
//! The speech sidecar streams partial transcripts. [`EarlyEngine`] is a pure state machine
//! (no clock, no threads: every call carries `now` in milliseconds) that decides, from those
//! partials, what may start right away:
//!
//! * **Rule A, instant steps.** A step that the instant matcher understands, that is `safe`
//!   (open an app, scroll, tab and media keys, volume, show/hide), runs as soon as the words
//!   have stayed the same for [`STABLE_MS`], or a boundary word ("and", "then") or a
//!   [`PAUSE_MS`] pause follows it. Steps run in order; later words add steps. When the final
//!   transcript arrives, steps that already ran are never run again (dedupe by normalised
//!   text, in order); only the rest is handed on.
//! * **Rule B, warm-up.** After [`WARM_MS`] of unchanged text with at least [`WARM_MIN_WORDS`]
//!   words that is not an instant step, the screen is read (read-only) and kept. If the final
//!   transcript still starts with the same words, the run reuses that snapshot instead of
//!   taking its own; otherwise it is thrown away. No model is called early.
//!
//! Anything that sends, deletes, pays or quits is never early: it waits for the whole sentence
//! and the countdown, exactly as before.
//!
//! [`EarlyDriver`] wires the engine to the runtime (real clock, tasks); the rest of this file
//! is the runtime side: warm snapshots, timing records and instant learning.

use crate::agent::Emit;
use crate::desktop::View;
use crate::events::Event;
use crate::tools;
use crate::{Runtime, Settings};
use anyhow::Result;
use mm_instant::steps::{StepText, normalize_key, split_steps};
use mm_instant::{Action, Instant as Cmd};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The words stayed the same this long: run the step.
pub const STABLE_MS: u64 = 300;
/// A pause in the voice this long ends a step.
pub const PAUSE_MS: u64 = 250;
/// Unchanged text this long (and enough words) starts the warm-up.
pub const WARM_MS: u64 = 600;
pub const WARM_MIN_WORDS: usize = 3;
/// A mic level above this counts as talking (same scale as call mode).
const VOICE_LEVEL: f64 = 0.35;
/// A warm snapshot older than this is stale.
const WARM_MAX_AGE: Duration = Duration::from_secs(6);

// ------------------------------------------------------------------ safety

/// Shortcuts that are harmless to press early (tab and navigation keys).
const SAFE_KEYS: &[&str] = &[
    "cmd+t", "cmd+shift+t", "ctrl+tab", "ctrl+shift+tab", "cmd+shift+]", "cmd+shift+[", "cmd+l", "cmd+r", "cmd+[", "cmd+]",
    "cmd+n", "cmd+1", "cmd+2", "cmd+3", "cmd+4", "cmd+5", "cmd+6", "cmd+7", "cmd+8", "cmd+9", "cmd+0", "cmd+=", "cmd+-",
    "cmd+f", "cmd+tab", "cmd+h", "cmd+m", "cmd+`",
    // Windows
    "alt+tab", "win+tab", "win+d", "win+down", "win+m",
];

fn action_safe(a: &Action) -> bool {
    match a {
        Action::OpenApp { .. } | Action::HideApp { .. } | Action::Scroll { .. } | Action::Media { .. } | Action::SetVolume { .. } | Action::OpenUrl { .. } => true,
        Action::System { op } => matches!(op.as_str(), "mute" | "unmute" | "zoom_window"),
        Action::Key { combo } => {
            let fold = |s: &str| tools::fold_for(&tools::normalize_combo(s), cfg!(windows));
            let c = fold(combo);
            SAFE_KEYS.iter().any(|k| fold(k) == c)
        }
        // Clicking something on screen waits for the whole sentence (it may be "Send").
        Action::Type { .. } | Action::QuitApp { .. } | Action::PressLabel { .. } => false,
    }
}

/// May this instant command run before the sentence is finished?
pub fn early_safe(i: &Cmd) -> bool {
    i.risk.is_none()
        && !i.id.starts_with("again:")
        && !i.actions.is_empty()
        && i.actions.iter().all(|a| {
            let (tool, args) = a.tool();
            action_safe(a) && tools::risk(tool, &args, None).is_none()
        })
}

fn is_browser_open(i: &Cmd) -> bool {
    matches!(i.actions.as_slice(), [Action::OpenApp { name, .. }] if ["safari", "chrome", "google chrome", "firefox", "arc", "brave browser", "microsoft edge", "edge", "brave", "opera", "vivaldi", "orion"].contains(&name.to_lowercase().as_str()))
}

// ------------------------------------------------------------------ the engine

/// Turns step text into an instant command, or `None` (the model's job).
pub trait Matcher {
    fn matches(&self, text: &str) -> Option<Cmd>;
}
impl<F: Fn(&str) -> Option<Cmd>> Matcher for F {
    fn matches(&self, text: &str) -> Option<Cmd> {
        self(text)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EarlyOut {
    /// Run this step now.
    Run { text: String, instant: Cmd },
    /// Read the screen now (read-only) for a task that is still being spoken.
    Warm { text: String },
    /// The words changed under a warm-up: drop it.
    CancelWarm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WarmVerdict {
    /// No warm-up was started.
    None,
    /// The final words still start with the warm-up's words: reuse it.
    Keep,
    /// The words changed: throw it away.
    Discard,
}

/// What to do with the final transcript.
#[derive(Clone, Debug, PartialEq)]
pub struct FinalPlan {
    /// What is left for the normal path (instant parse or the model). `None`: everything already ran.
    pub remaining: Option<String>,
    /// Steps that ran early.
    pub steps_early: usize,
    /// Rule A or the warm-up did something for this utterance.
    pub fired: bool,
    /// Ms from the first heard word to the first early action.
    pub ttfa_ms: Option<u64>,
    /// When the first word was heard (engine clock).
    pub started_ms: Option<u64>,
    pub warm: WarmVerdict,
    /// An early step no longer matches the final words (the person changed their mind mid-sentence).
    pub mismatch: bool,
}

struct Done {
    keys: Vec<String>,
    actions: Vec<Action>,
}

#[derive(Default)]
pub struct EarlyEngine {
    /// Normalised identity of the current text.
    key: String,
    text: String,
    changed_at: u64,
    started: Option<u64>,
    last_voice: Option<u64>,
    done: Vec<Done>,
    /// Normalised words the warm-up was started with.
    warm: Option<String>,
    first_run: Option<u64>,
    /// Turn Rule A off (setting): only warm-ups happen.
    pub rule_a: bool,
    pub rule_b: bool,
}

impl EarlyEngine {
    pub fn new() -> Self {
        EarlyEngine { rule_a: true, rule_b: true, ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.key.is_empty()
    }

    pub fn reset(&mut self) {
        let (a, b) = (self.rule_a, self.rule_b);
        *self = EarlyEngine { rule_a: a, rule_b: b, ..Default::default() };
    }

    /// The recogniser's current guess for the utterance.
    pub fn partial(&mut self, now: u64, text: &str, m: &dyn Matcher) -> Vec<EarlyOut> {
        let key = normalize_key(text);
        let mut out = vec![];
        if key != self.key {
            if key.is_empty() {
                return out;
            }
            // The prefix a warm-up was built on changed.
            if let Some(w) = &self.warm
                && !starts_with_words(&key, w)
            {
                self.warm = None;
                out.push(EarlyOut::CancelWarm);
            }
            self.key = key;
            self.text = text.trim().to_string();
            self.changed_at = now;
            self.started.get_or_insert(now);
        }
        out.extend(self.evaluate(now, m));
        out
    }

    /// Mic level 0..1: loud input keeps the "pause" timer from firing.
    pub fn level(&mut self, now: u64, rms: f64) {
        if rms >= VOICE_LEVEL {
            self.last_voice = Some(now);
        }
    }

    /// Call often (about every 50 to 100 ms).
    pub fn tick(&mut self, now: u64, m: &dyn Matcher) -> Vec<EarlyOut> {
        self.evaluate(now, m)
    }

    fn covered(&self) -> usize {
        self.done.iter().map(|d| d.keys.len()).sum()
    }

    fn evaluate(&mut self, now: u64, m: &dyn Matcher) -> Vec<EarlyOut> {
        let mut out = vec![];
        if self.key.is_empty() {
            return out;
        }
        let parts = split_steps(&self.text);
        let stable = now.saturating_sub(self.changed_at) >= STABLE_MS;
        let quiet = self.last_voice.is_some_and(|v| now.saturating_sub(v) >= PAUSE_MS);
        let ready = |p: &StepText| p.closed || stable || quiet;
        let mut idx = self.covered();
        // Only continue while what already ran is still what was said.
        let ran: Vec<&String> = self.done.iter().flat_map(|d| d.keys.iter()).collect();
        if parts.len() < idx || ran.iter().zip(&parts).any(|(k, p)| **k != p.key) {
            return out;
        }
        while self.rule_a && idx < parts.len() {
            let part = &parts[idx];
            if !ready(part) {
                break;
            }
            let Some(mut inst) = m.matches(&part.text) else { break };
            if !early_safe(&inst) {
                break;
            }
            let mut cover = 1;
            let mut text = part.text.clone();
            if is_browser_open(&inst) && part.closed {
                // "open safari and go to youtube.com" is one step that opens the page in Safari.
                let Some(next) = parts.get(idx + 1) else { break };
                if !ready(next) {
                    break;
                }
                let joined = format!("{} and {}", part.text, next.text);
                if let Some(j) = m.matches(&joined)
                    && early_safe(&j)
                    && matches!(j.actions.as_slice(), [Action::OpenUrl { app: Some(_), .. }])
                {
                    inst = j;
                    cover = 2;
                    text = joined;
                }
            }
            self.done.push(Done { keys: parts[idx..idx + cover].iter().map(|p| p.key.clone()).collect(), actions: inst.actions.clone() });
            self.first_run.get_or_insert(now);
            idx += cover;
            out.push(EarlyOut::Run { text, instant: inst });
        }
        // Rule B: a task for the model that has been the same for a while.
        if self.rule_b
            && self.warm.is_none()
            && now.saturating_sub(self.changed_at) >= WARM_MS
            && self.key.split(' ').count() >= WARM_MIN_WORDS
            && idx < parts.len()
            && !m.matches(&parts[idx].text).is_some_and(|i| early_safe(&i))
        {
            self.warm = Some(self.key.clone());
            out.push(EarlyOut::Warm { text: self.text.clone() });
        }
        out
    }

    /// The final transcript arrived. Works out what is left to do and resets for the next utterance.
    pub fn finish(&mut self, final_text: &str, m: &dyn Matcher) -> FinalPlan {
        let parts = split_steps(final_text);
        let ran: Vec<(&String, &Vec<Action>)> = self.done.iter().flat_map(|d| d.keys.iter().map(move |k| (k, &d.actions))).collect();
        let mut i = 0;
        let mut mismatch = false;
        for (k, acts) in &ran {
            match parts.get(i) {
                Some(p) if p.key == **k => i += 1,
                // Same meaning in other words ("scroll down please" vs what ran).
                Some(p) if m.matches(&p.text).is_some_and(|c| c.actions == **acts) => i += 1,
                _ => {
                    mismatch = true;
                    break;
                }
            }
        }
        let steps_early = self.done.len();
        let remaining = if ran.is_empty() {
            let t = final_text.trim();
            (!t.is_empty()).then(|| t.to_string())
        } else if i >= parts.len() {
            None
        } else {
            Some(parts[i..].iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" and "))
        };
        let fkey = normalize_key(final_text);
        let warm = match &self.warm {
            None => WarmVerdict::None,
            Some(w) if starts_with_words(&fkey, w) => WarmVerdict::Keep,
            Some(_) => WarmVerdict::Discard,
        };
        let plan = FinalPlan {
            remaining,
            steps_early,
            fired: steps_early > 0 || warm == WarmVerdict::Keep,
            ttfa_ms: self.first_run.zip(self.started).map(|(f, s)| f.saturating_sub(s)),
            started_ms: self.started,
            warm,
            mismatch,
        };
        self.reset();
        plan
    }
}

/// `words` begins `prefix`, on word boundaries.
fn starts_with_words(words: &str, prefix: &str) -> bool {
    words == prefix || words.strip_prefix(prefix).is_some_and(|r| r.starts_with(' '))
}

// ------------------------------------------------------------------ runtime side

/// Written by the driver when it hands the rest of an utterance on, read when that run starts.
pub(crate) struct Note {
    key: String,
    at: Instant,
    t0: Instant,
    early: bool,
}

#[derive(Default)]
pub struct EarlyState {
    warm: Option<WarmView>,
    note: Option<Note>,
    warm_hit: bool,
}

struct WarmView {
    view: View,
    at: Instant,
    key: String,
}

/// Hash of everything a run's prompt prefix is built from, apart from the new words.
pub fn prefix_key(s: &Settings, model: &str, history: &[mm_models::Message]) -> String {
    let mut h = DefaultHasher::new();
    model.hash(&mut h);
    s.mode.as_str().hash(&mut h);
    s.practice.hash(&mut h);
    s.custom_instructions.hash(&mut h);
    for m in history {
        m.text().hash(&mut h);
    }
    format!("{:x}", h.finish())
}

impl Runtime {
    pub(crate) fn early_cfg(&self) -> (bool, bool) {
        let s = self.settings();
        (s.early_start, s.early_start && s.instant_commands)
    }

    /// Match one step: the person's saved shortcuts first, then the built-in instant commands.
    pub fn match_step(&self, apps: &mm_instant::apps::AppIndex, text: &str) -> Option<Cmd> {
        if let Some(i) = self.shortcut_for(text) {
            return Some(i);
        }
        let last = self.instant.lock().unwrap().last.clone();
        mm_instant::parse(text, &mm_instant::Ctx { apps, last: last.as_ref() })
    }

    /// A shortcut the person saved from a suggestion.
    pub fn shortcut_for(&self, text: &str) -> Option<Cmd> {
        let sc = self.store.find_shortcut(&normalize_key(text)).ok().flatten()?;
        let action: Action = serde_json::from_str(&sc.action_json).ok()?;
        Some(Cmd {
            id: "shortcut".into(),
            reply: format!("{}.", sc.label),
            label: sc.label,
            repeatable: matches!(action, Action::Scroll { .. }),
            actions: vec![action],
            risk: None,
        })
    }

    // ---------- warm-up ----------

    /// Read the screen now and keep it for the run that is about to start. Read-only.
    pub async fn early_warm(self: &Arc<Self>) {
        if self.is_running() {
            return;
        }
        let s = self.settings();
        let (_, model) = self.brain(&s);
        let key = prefix_key(&s, &model, &self.chat_history(self.active_chat()));
        let d = self.desktop(&s);
        d.begin_task();
        // The same rules as for every other look: a screen that is off limits is not kept.
        let rules = self.app_rules();
        let read = move || {
            let view = d.snapshot().ok()?;
            (!crate::rules::hides(&rules, &d.front_context())).then_some(view)
        };
        let Ok(Some(view)) = tokio::task::spawn_blocking(read).await else { return };
        self.early.lock().unwrap().warm = Some(WarmView { view, at: Instant::now(), key });
    }

    pub fn early_clear_warm(&self) {
        self.early.lock().unwrap().warm = None;
    }

    /// Is a fresh screen waiting for the next run?
    pub(crate) fn has_warm(&self) -> bool {
        self.early.lock().unwrap().warm.as_ref().is_some_and(|w| w.at.elapsed() <= WARM_MAX_AGE)
    }

    /// The kept screen, if it is fresh. Always forgets it.
    pub(crate) fn take_warm(&self, key: &str) -> Option<View> {
        let mut g = self.early.lock().unwrap();
        let w = g.warm.take()?;
        let fresh = w.at.elapsed() <= WARM_MAX_AGE && w.key == key;
        g.warm_hit = fresh;
        fresh.then_some(w.view)
    }

    // ---------- early steps ----------

    /// Run one early instant step as a normal (instant) run.
    pub async fn run_early_step(self: &Arc<Self>, inst: Cmd, text: &str, t0: Instant, emit: Emit) -> Result<()> {
        let slot = {
            let wait = Instant::now();
            loop {
                match self.try_reserve() {
                    Ok(s) => break s,
                    Err(e) if wait.elapsed() > Duration::from_secs(3) => return Err(e),
                    Err(_) => tokio::time::sleep(Duration::from_millis(30)).await,
                }
            }
        };
        let settings = self.settings();
        self.desktop(&settings).begin_task();
        let chat = self.resolve_chat(None, text)?;
        let emit = self.timing_emit(emit, Some(t0), true);
        self.run_instant(slot, inst, text, Some(chat), emit, (settings, crate::RunOrigin::Webview)).await.map(|_| ())
    }

    // ---------- timing ----------

    /// Remember how the rest of an utterance should be timed (see [`Runtime::timing_emit`]).
    pub fn early_note(&self, remaining: &str, t0: Instant, early: bool) {
        self.early.lock().unwrap().note = Some(Note { key: normalize_key(remaining), at: Instant::now(), t0, early });
    }

    /// Wrap an emitter so the first action of a run is timed: stored on the run, and sent as
    /// `Event::Timing`. `t0` is when the first word was heard; without it, the run's own start.
    pub fn timing_emit(self: &Arc<Self>, emit: Emit, t0: Option<Instant>, early: bool) -> Emit {
        struct T {
            run_id: i64,
            start: Instant,
            fired: bool,
        }
        let rt = self.clone();
        let st = Mutex::new(T { run_id: 0, start: Instant::now(), fired: false });
        Arc::new(move |e: Event| {
            let mut timing = None;
            match &e {
                Event::RunStarted { run_id, .. } => {
                    let mut g = st.lock().unwrap();
                    g.run_id = *run_id;
                    g.start = Instant::now();
                }
                Event::Step { status: crate::events::StepStatus::Running, .. } => {
                    let mut g = st.lock().unwrap();
                    if !g.fired && g.run_id != 0 {
                        g.fired = true;
                        let ms = t0.unwrap_or(g.start).elapsed().as_millis() as u64;
                        let warm = std::mem::take(&mut rt.early.lock().unwrap().warm_hit);
                        let early = early || warm;
                        let _ = rt.store.set_run_early(g.run_id, ms as i64, early);
                        timing = Some(Event::Timing { run_id: g.run_id, time_to_first_action_ms: ms, early });
                    }
                }
                _ => {}
            }
            emit(e);
            if let Some(t) = timing {
                emit(t);
            }
        })
    }

    /// For a run that starts from the rest of an early utterance: time it from the first word.
    pub(crate) fn timing_for_task(self: &Arc<Self>, task: &str, emit: Emit) -> Emit {
        let note = {
            let mut g = self.early.lock().unwrap();
            match g.note.take() {
                Some(n) if n.at.elapsed() < Duration::from_secs(20) && n.key == normalize_key(task) => Some(n),
                _ => None,
            }
        };
        match note {
            Some(n) => self.timing_emit(emit, Some(n.t0), n.early),
            None => self.timing_emit(emit, None, false),
        }
    }

    // ---------- learning ----------

    /// A run that went to the model and did exactly one simple thing: remember the phrase as a suggestion.
    pub(crate) fn learn_instant(&self, task: &str, calls: &[(String, Value)]) {
        if !self.settings().early_start {
            return;
        }
        let words = task.split_whitespace().count();
        if calls.len() != 1 || !(2..=10).contains(&words) {
            return;
        }
        let Some(action) = action_from_call(&calls[0].0, &calls[0].1) else { return };
        if !action_safe(&action) {
            return;
        }
        let norm = normalize_key(task);
        let Ok(json) = serde_json::to_string(&action) else { return };
        let _ = self.store.log_instant_miss(&norm, task.trim(), &json, &action.describe());
    }
}

/// The agent's own tool call as an instant action, when it is one.
pub fn action_from_call(tool: &str, args: &Value) -> Option<Action> {
    let s = |k: &str| args[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    match tool {
        "open_app" => Some(Action::OpenApp { name: s("name")?, bundle: None }),
        "key" => Some(Action::Key { combo: s("combo")? }),
        "open_url" => {
            let u = s("url")?;
            Some(Action::OpenUrl { url: if u.contains("://") { u } else { format!("https://{u}") }, app: None })
        }
        "scroll" => {
            let amount = args["amount"].as_i64().unwrap_or(3).clamp(1, 10) as i32 * 80;
            let (dx, dy) = match s("direction")?.as_str() {
                "up" => (0, amount),
                "left" => (amount, 0),
                "right" => (-amount, 0),
                _ => (0, -amount),
            };
            Some(Action::Scroll { dx, dy })
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ driver

/// Feeds partial transcripts to an [`EarlyEngine`] with a real clock and carries out what it decides.
/// Call from ordinary threads (the sidecar reader, the call tick loop), not from inside the async runtime.
pub struct EarlyDriver {
    rt: Arc<Runtime>,
    handle: tokio::runtime::Handle,
    clock0: Instant,
    eng: Mutex<EarlyEngine>,
    /// Early steps run one after the other, in the order they were sent: one worker reads this queue.
    steps: tokio::sync::mpsc::UnboundedSender<(Cmd, String, Instant)>,
    pending: Arc<AtomicUsize>,
    apps: Mutex<Option<Arc<mm_instant::apps::AppIndex>>>,
}

impl EarlyDriver {
    pub fn new(rt: Arc<Runtime>, emit: Emit, handle: tokio::runtime::Handle) -> Arc<Self> {
        // A queue and one worker, not one task per step: separate tasks can reach a lock in any
        // order under load, which ran "scroll" before "open Spotify".
        let (steps, mut queue) = tokio::sync::mpsc::unbounded_channel::<(Cmd, String, Instant)>();
        let pending = Arc::new(AtomicUsize::new(0));
        {
            let (rt, emit, pending) = (rt.clone(), emit.clone(), pending.clone());
            handle.spawn(async move {
                while let Some((instant, text, t0)) = queue.recv().await {
                    let _ = rt.run_early_step(instant, &text, t0, emit.clone()).await;
                    pending.fetch_sub(1, Ordering::SeqCst);
                }
            });
        }
        Arc::new(EarlyDriver {
            rt,
            handle,
            clock0: Instant::now(),
            eng: Mutex::new(EarlyEngine::new()),
            steps,
            pending,
            apps: Mutex::new(None),
        })
    }

    fn now(&self) -> u64 {
        self.clock0.elapsed().as_millis() as u64
    }

    fn apps(&self) -> Arc<mm_instant::apps::AppIndex> {
        if let Some(a) = self.apps.lock().unwrap().clone() {
            return a;
        }
        let a = self.handle.block_on(self.rt.app_index());
        *self.apps.lock().unwrap() = Some(a.clone());
        a
    }

    fn enabled(&self) -> Option<(bool, bool)> {
        let (b, a) = self.rt.early_cfg();
        b.then_some((a, b))
    }

    fn run_outputs(&self, outs: Vec<EarlyOut>, started_ms: Option<u64>) {
        let t0 = self.clock0 + Duration::from_millis(started_ms.unwrap_or(0));
        for o in outs {
            match o {
                EarlyOut::Run { text, instant } => {
                    self.pending.fetch_add(1, Ordering::SeqCst);
                    if self.steps.send((instant, text, t0)).is_err() {
                        self.pending.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                EarlyOut::Warm { .. } => {
                    let rt = self.rt.clone();
                    self.handle.spawn(async move { rt.early_warm().await });
                }
                EarlyOut::CancelWarm => self.rt.early_clear_warm(),
            }
        }
    }

    fn feed(&self, f: impl FnOnce(&mut EarlyEngine, u64, &dyn Matcher) -> Vec<EarlyOut>) {
        let Some((rule_a, rule_b)) = self.enabled() else { return };
        let apps = self.apps();
        let rt = self.rt.clone();
        let m = move |t: &str| rt.match_step(&apps, t);
        let (outs, started) = {
            let mut e = self.eng.lock().unwrap();
            // A task already running that is not one of ours: new words steer or queue, never start early.
            let busy = self.rt.is_running() && self.pending.load(Ordering::SeqCst) == 0;
            e.rule_a = rule_a && !busy;
            e.rule_b = rule_b && !busy;
            let outs = f(&mut e, self.now(), &m);
            (outs, e.started)
        };
        self.run_outputs(outs, started);
    }

    /// A partial transcript.
    pub fn partial(&self, text: &str) {
        self.feed(|e, now, m| e.partial(now, text, m));
    }

    /// Mic level 0..1.
    pub fn level(&self, rms: f64) {
        let now = self.now();
        self.eng.lock().unwrap().level(now, rms);
    }

    /// Call every 50 to 100 ms while listening.
    pub fn tick(&self) {
        if self.eng.lock().unwrap().is_empty() {
            return;
        }
        self.feed(|e, now, m| e.tick(now, m));
    }

    /// The utterance ended (or was dropped): forget it.
    pub fn reset(&self) {
        self.eng.lock().unwrap().reset();
    }

    /// The final transcript. Waits for early steps in flight, then says what is left.
    /// With early start off this is the identity.
    pub fn finish(&self, final_text: &str) -> FinalPlan {
        let t0 = Instant::now();
        let plain = || FinalPlan { remaining: Some(final_text.trim().to_string()).filter(|t| !t.is_empty()), steps_early: 0, fired: false, ttfa_ms: None, started_ms: None, warm: WarmVerdict::None, mismatch: false };
        if self.enabled().is_none() {
            self.eng.lock().unwrap().reset();
            return plain();
        }
        // Early steps in flight finish first (they hold the run slot).
        while self.pending.load(Ordering::SeqCst) > 0 && t0.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(15));
        }
        let apps = self.apps();
        let rt = self.rt.clone();
        let m = move |t: &str| rt.match_step(&apps, t);
        let plan = self.eng.lock().unwrap().finish(final_text, &m);
        if plan.warm == WarmVerdict::Discard {
            self.rt.early_clear_warm();
        }
        if let (Some(rest), Some(start)) = (&plan.remaining, plan.started_ms) {
            self.rt.early_note(rest, self.clock0 + Duration::from_millis(start), plan.fired);
        } else if plan.remaining.is_none() {
            self.rt.early_clear_warm();
        }
        plan
    }
}

impl Runtime {
    #[doc(hidden)]
    pub fn take_warm_for_test(&self) -> Option<String> {
        let k = self.early.lock().unwrap().warm.as_ref().map(|w| w.key.clone())?;
        self.take_warm(&k).map(|v| v.app)
    }

    #[doc(hidden)]
    pub fn learn_for_test(&self, task: &str, calls: &[(String, Value)]) {
        self.learn_instant(task, calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_instant::apps::sample_apps;
    use serde_json::json;

    /// The real instant matcher over a fixed app list.
    fn matcher() -> impl Fn(&str) -> Option<Cmd> {
        let apps = sample_apps();
        move |t: &str| mm_instant::parse(t, &mm_instant::Ctx { apps: &apps, last: None })
    }

    fn runs(o: &[EarlyOut]) -> Vec<String> {
        o.iter().filter_map(|o| if let EarlyOut::Run { text, .. } = o { Some(text.clone()) } else { None }).collect()
    }

    /// Feed (time, text) partials, ticking every 50 ms; collect (time, output).
    fn drive(e: &mut EarlyEngine, partials: &[(u64, &str)], until: u64) -> Vec<(u64, EarlyOut)> {
        let m = matcher();
        let mut out = vec![];
        let mut i = 0;
        let mut t = 0;
        while t <= until {
            while i < partials.len() && partials[i].0 <= t {
                for o in e.partial(partials[i].0, partials[i].1, &m) {
                    out.push((partials[i].0, o));
                }
                i += 1;
            }
            for o in e.tick(t, &m) {
                out.push((t, o));
            }
            t += 50;
        }
        out
    }

    #[test]
    fn a_safe_step_runs_after_300_ms_of_stable_text() {
        let mut e = EarlyEngine::new();
        let o = drive(&mut e, &[(100, "open"), (250, "open spotify")], 2000);
        let r: Vec<_> = o.iter().filter(|(_, o)| matches!(o, EarlyOut::Run { .. })).collect();
        assert_eq!(r.len(), 1);
        // Last change at 250 ms: runs on the first tick at or after 550 ms.
        assert_eq!(r[0].0, 550);
        match &r[0].1 {
            EarlyOut::Run { text, instant } => {
                assert_eq!(text, "open spotify");
                assert!(matches!(instant.actions[0], Action::OpenApp { .. }));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn changing_words_restart_the_timer() {
        let mut e = EarlyEngine::new();
        // "scroll down" keeps getting revised: nothing may run until it settles.
        let o = drive(&mut e, &[(0, "scroll"), (200, "scroll down"), (450, "scroll down a bit"), (700, "scroll down a bit more")], 990);
        assert!(runs(&o.iter().map(|x| x.1.clone()).collect::<Vec<_>>()).is_empty(), "{o:?}");
    }

    #[test]
    fn and_runs_the_first_step_at_once() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        assert!(e.partial(0, "open safari", &m).is_empty(), "open step, not stable yet");
        let o = e.partial(40, "open safari and", &m);
        // Safari is a browser: held back until its page arrives, so "go to youtube" can merge.
        assert!(runs(&o).is_empty(), "{o:?}");
        let o = e.partial(80, "open safari and go to youtube.com", &m);
        // The page step is still open (not stable): nothing yet.
        assert!(runs(&o).is_empty(), "{o:?}");
        let o = e.tick(400, &m);
        assert_eq!(runs(&o), ["open safari and go to youtube.com"]);
        match &o[0] {
            EarlyOut::Run { instant, .. } => assert!(matches!(&instant.actions[..], [Action::OpenUrl { app: Some(a), .. }] if a.to_lowercase().contains("safari"))),
            _ => panic!(),
        }
    }

    #[test]
    fn and_then_splits_non_browser_steps_immediately() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        let o = e.partial(0, "open spotify and", &m);
        assert_eq!(runs(&o), ["open spotify"], "a boundary word closes the step at once");
        let o = e.partial(100, "open spotify and then scroll down", &m);
        assert!(runs(&o).is_empty(), "the second step is still open");
        assert_eq!(runs(&e.tick(420, &m)), ["scroll down"]);
        // Nothing runs twice.
        assert!(runs(&e.tick(2000, &m)).is_empty());
    }

    #[test]
    fn a_pause_in_the_voice_ends_a_step() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        // The person stopped talking at 0; the recogniser only delivers the words at 200.
        e.level(0, 0.8);
        e.partial(200, "open spotify", &m);
        assert!(e.tick(240, &m).is_empty());
        // 250 ms of silence: no need to wait for the 300 ms text rule (500).
        assert_eq!(runs(&e.tick(250, &m)).len(), 1);
        // Still talking: the pause rule does not fire, the text rule does.
        let mut e = EarlyEngine::new();
        e.partial(0, "open spotify", &m);
        e.level(200, 0.8);
        assert!(e.tick(250, &m).is_empty());
        assert_eq!(runs(&e.tick(300, &m)).len(), 1, "text stable for 300 ms");
    }

    #[test]
    fn final_does_not_rerun_steps_and_returns_only_the_rest() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "open spotify and", &m);
        e.partial(100, "open spotify and write an email to sam", &m);
        let p = e.finish("Open Spotify and write an email to Sam.", &m);
        assert_eq!(p.steps_early, 1);
        assert!(p.fired);
        assert_eq!(p.remaining.as_deref(), Some("write an email to Sam."));
        assert!(!p.mismatch);
        assert_eq!(p.ttfa_ms, Some(0));
    }

    #[test]
    fn final_with_everything_done_has_nothing_left() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "open spotify", &m);
        assert_eq!(runs(&e.tick(350, &m)).len(), 1);
        let p = e.finish("open spotify.", &m);
        assert_eq!(p.remaining, None);
        assert_eq!(p.ttfa_ms, Some(350));
        // The engine is ready for the next utterance.
        assert!(e.is_empty());
        assert_eq!(runs(&e.partial(5000, "scroll down", &m)).len() + runs(&e.tick(5400, &m)).len(), 1);
    }

    #[test]
    fn final_without_partials_is_passed_through() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        let p = e.finish("  open the pod bay doors ", &m);
        assert_eq!(p.remaining.as_deref(), Some("open the pod bay doors"));
        assert!(!p.fired);
        assert_eq!(e.finish("", &m).remaining, None);
    }

    #[test]
    fn a_changed_mind_is_flagged_and_the_whole_final_is_handed_on() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "open spotify", &m);
        assert_eq!(runs(&e.tick(350, &m)).len(), 1);
        let p = e.finish("open slack", &m);
        assert!(p.mismatch);
        assert_eq!(p.remaining.as_deref(), Some("open slack"));
    }

    #[test]
    fn steps_stay_in_order_an_unknown_step_blocks_later_ones() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        let o = e.partial(0, "make me a sandwich and open spotify and scroll down", &m);
        assert!(runs(&o).is_empty());
        assert!(runs(&e.tick(2000, &m)).is_empty(), "nothing may jump the queue");
    }

    #[test]
    fn risky_commands_never_run_early() {
        let m = matcher();
        for t in ["quit safari", "quit", "lock screen", "empty trash", "type hello there", "press cmd+return", "press cmd+q", "press cmd+w"] {
            let mut e = EarlyEngine::new();
            let mut o = e.partial(0, t, &m);
            o.extend(e.tick(5000, &m));
            assert!(runs(&o).is_empty(), "{t}: {o:?}");
        }
        // A safe step before a risky one runs; the risky one waits for the final.
        let mut e = EarlyEngine::new();
        let o = e.partial(0, "open spotify and quit safari", &m);
        assert_eq!(runs(&o), ["open spotify"]);
        assert!(runs(&e.tick(5000, &m)).is_empty());
        let p = e.finish("open spotify and quit safari", &m);
        assert_eq!(p.remaining.as_deref(), Some("quit safari"));
    }

    #[test]
    fn safety_classification() {
        let m = matcher();
        let safe = |t: &str| m(t).is_some_and(|i| early_safe(&i));
        for t in ["open spotify", "scroll down", "new tab", "volume up", "mute", "go to youtube.com", "hide safari", "next tab"] {
            assert!(safe(t), "{t} should be early-safe: {:?}", m(t));
        }
        for t in ["quit safari", "lock screen", "empty trash", "type hello", "close tab", "close window"] {
            assert!(!safe(t), "{t} must not be early-safe: {:?}", m(t));
        }
    }

    #[test]
    fn warm_up_after_600_ms_of_stable_words_for_model_tasks() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        assert!(e.partial(0, "write an email to sam", &m).is_empty());
        assert!(e.tick(550, &m).is_empty(), "not yet");
        let o = e.tick(650, &m);
        assert_eq!(o, vec![EarlyOut::Warm { text: "write an email to sam".into() }]);
        assert!(e.tick(2000, &m).is_empty(), "once only");
        // More words extend the prefix: still warm, no cancel.
        assert!(e.partial(2100, "write an email to sam saying hi", &m).is_empty());
        let p = e.finish("Write an email to Sam saying hi.", &m);
        assert_eq!(p.warm, WarmVerdict::Keep);
        assert!(p.fired);
        assert_eq!(p.remaining.as_deref(), Some("Write an email to Sam saying hi."));
    }

    #[test]
    fn warm_up_needs_three_words_and_skips_instant_steps() {
        let m = matcher();
        let mut e = EarlyEngine::new();
        e.partial(0, "summarise this", &m);
        assert!(e.tick(5000, &m).iter().all(|o| !matches!(o, EarlyOut::Warm { .. })));
    }

    #[test]
    fn changed_prefix_cancels_the_warm_up_and_discards_at_final() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "write an email to sam", &m);
        assert_eq!(e.tick(700, &m).len(), 1);
        let o = e.partial(900, "write an email to anna", &m);
        assert!(o.contains(&EarlyOut::CancelWarm), "{o:?}");
        // A fresh warm-up can start for the new words.
        let o = e.tick(1600, &m);
        assert_eq!(o, vec![EarlyOut::Warm { text: "write an email to anna".into() }]);
        let p = e.finish("write an email to sam", &m);
        assert_eq!(p.warm, WarmVerdict::Discard);
        assert!(!p.fired);
    }

    #[test]
    fn rule_toggles() {
        let m = matcher();
        let mut e = EarlyEngine::new();
        e.rule_a = false;
        e.partial(0, "open spotify and", &m);
        assert!(e.tick(5000, &m).iter().all(|o| !matches!(o, EarlyOut::Run { .. })));
        let mut e = EarlyEngine::new();
        e.rule_b = false;
        e.partial(0, "write an email to sam", &m);
        assert!(e.tick(5000, &m).is_empty());
    }

    #[test]
    fn punctuation_and_case_revisions_do_not_restart_the_timer() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "open spotify", &m);
        assert!(e.partial(200, "Open Spotify.", &m).is_empty());
        assert_eq!(runs(&e.tick(310, &m)).len(), 1, "300 ms from the first time the words appeared");
    }

    #[test]
    fn same_meaning_in_other_words_counts_as_done() {
        let mut e = EarlyEngine::new();
        let m = matcher();
        e.partial(0, "scroll down", &m);
        assert_eq!(runs(&e.tick(350, &m)).len(), 1);
        let p = e.finish("please scroll down", &m);
        assert_eq!(p.remaining, None);
    }

    #[test]
    fn calls_become_actions_for_learning() {
        assert_eq!(action_from_call("open_app", &json!({"name": "Notes"})), Some(Action::OpenApp { name: "Notes".into(), bundle: None }));
        assert_eq!(action_from_call("scroll", &json!({"direction": "down", "amount": 5})), Some(Action::Scroll { dx: 0, dy: -400 }));
        assert_eq!(action_from_call("open_url", &json!({"url": "apple.com"})), Some(Action::OpenUrl { url: "https://apple.com".into(), app: None }));
        assert_eq!(action_from_call("press", &json!({"id": 3})), None);
        assert!(action_from_call("open_app", &json!({"name": " "})).is_none());
    }

    #[test]
    fn prefix_key_changes_with_history_and_model() {
        let s = Settings::default();
        let h1 = vec![mm_models::Message::user("Task: a".to_string())];
        let h2 = vec![mm_models::Message::user("Task: b".to_string())];
        let k = prefix_key(&s, "m", &h1);
        assert_eq!(k, prefix_key(&s, "m", &h1));
        assert_ne!(k, prefix_key(&s, "m", &h2));
        assert_ne!(k, prefix_key(&s, "n", &h1));
    }
}
