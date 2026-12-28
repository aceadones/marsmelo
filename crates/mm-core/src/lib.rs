//! mm-core: Marsmelo's runtime. Owns settings, the store, connectors and the
//! agent runs; both the app and the command-line tool sit on top of it.

pub mod agent;
pub mod applink;
pub mod away;
pub mod background;
pub mod bridge_tool;
pub mod bots;
pub mod budget;
pub mod call;
pub mod connectors;
pub mod desktop;
pub mod draw;
pub mod doctor;
pub mod dream;
pub mod early;
pub mod events;
pub mod instant;
pub mod island;
pub mod keyguard;
pub mod learn;
pub mod live;
pub mod locate;
pub mod looping;
pub mod mcp_server;
pub mod pill;
pub mod platform;
pub mod privacy;
pub mod point;
pub mod prompt;
mod routine;
pub mod rules;
pub mod selfset;
pub mod speech;
pub mod stronger;
pub mod stuck;
pub mod stt;
mod target;
pub mod skills;
pub mod timeline;
pub mod tools;
pub mod webctx;
pub mod undo;
pub mod unfinished;
pub mod wake;
pub mod watch;

use agent::{Agent, Emit, Inbox};
use anyhow::{Result, bail};
use connectors::Connectors;
use desktop::{Desktop, MacDesktop, PracticeDesktop};
use events::{Control, Event, RunStatus};
use mm_models::{Brain, MockBrain, OpenAiCompat};
use mm_store::{MemoryKind, Store};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use mm_store;
pub use mm_usage;

const KEYCHAIN_SERVICE: &str = "Marsmelo";
const KEYCHAIN_OPENROUTER: &str = "openrouter-api-key";

/// See [`Settings::version`].
const SETTINGS_VERSION: u32 = 2;

/// How Marsmelo acts on the Mac (Practice is the separate dry-run switch).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Works inside the target app; the person's pointer and focus stay theirs.
    #[default]
    Background,
    /// Real mouse and keyboard with a visible gliding cursor.
    Visual,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_lowercase().as_str() {
            "background" => Some(Mode::Background),
            "visual" => Some(Mode::Visual),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Background => "background",
            Mode::Visual => "visual",
        }
    }
}

/// Release channel, defined next to the updater that uses it.
pub use mm_update::Channel;

/// User settings, stored as one JSON value in the store.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "openrouter" | "openai-compatible" | "demo"
    pub provider: String,
    /// Friendly name of the connected provider ("DeepSeek"), set by "Connect a model".
    pub provider_name: String,
    pub base_url: String,
    pub brain_model: String,
    pub checker_model: String,
    pub grounder_model: String,
    pub locator_model: String,
    /// The model that takes over when the quick one is stuck. Empty: the best one for this provider.
    pub strong_model: String,
    /// Ask before a stronger model or a coding agent helps out, always do it, or never.
    pub stronger: stronger::AskFirst,
    pub fast_mode: bool,
    /// "slow" | "normal" | "fast" | "instant"
    pub mouse_speed: String,
    /// Background (default) or Visual. Replaces the old `move_pointer` switch.
    pub mode: Mode,
    pub confirm_seconds: u32,
    /// Wait for a click on "Do it" instead of a countdown.
    pub always_ask: bool,
    pub takeover: bool,
    /// Practice mode: a pretend Mail window instead of the real Mac.
    pub practice: bool,
    pub learn: bool,
    pub max_rounds: u32,
    pub custom_instructions: String,
    pub delegate_writes: bool,
    pub hotkey: String,
    /// Voice input language, e.g. "en-US". Empty means the system language.
    pub voice_locale: String,
    /// Start the task as soon as push-to-talk finishes transcribing.
    pub voice_auto_send: bool,
    /// Hold-to-talk shortcut. Empty disables it.
    pub push_to_talk_hotkey: String,
    /// Starts or ends call mode (continuous listening). Empty disables it.
    pub call_hotkey: String,
    /// Talk back during a call even if "Speak replies" is off.
    pub call_speak_replies: bool,
    /// The call button starts a Live call (a realtime voice model hears you and sees the screen)
    /// instead of the hands-free call (this Mac's speech recognition and the chosen model).
    pub call_live: bool,
    /// Start listening when the wake phrase is heard (on-device; off until the person turns it on).
    pub wake: bool,
    pub wake_phrase: String,
    /// Counts one-time changes to what older versions saved (see [`Settings::from_json`]).
    pub version: u32,
    /// "system" | "light" | "dark"
    pub theme: String,
    /// Colour of the Island, the bar's pill and the call pill: "#rrggbb", empty for the default.
    pub pill_color: String,
    pub onboarded: bool,
    /// Control Marsmelo from a phone (see the mm-remote crate).
    pub remote_enabled: bool,
    pub relay_url: String,
    /// Run the relay inside this app (otherwise `relay_url` is an external relay).
    pub relay_embedded: bool,
    /// Let phones on the same Wi-Fi reach the embedded relay. Off (default) keeps it on this Mac
    /// only; on opens it on the LAN over plain http (anyone on that network can tamper with the phone page).
    pub relay_lan: bool,
    /// Native notification when a task finishes or needs you while the window is in the background.
    pub notify: bool,
    /// Tidy memory (merge repeats, drop stale notes) when idle.
    pub dream: bool,
    /// After the first round, send the model only what changed on screen.
    pub screen_diff: bool,
    /// Talk back with the Mac's own voice: off, only after a spoken request (default), or always.
    pub speak_replies: speech::SpeakReplies,
    /// Name of the system voice. Empty means the system default.
    pub speech_voice: String,
    /// Speaking speed, 1.0 = normal.
    pub speech_rate: f32,
    /// Look for new Marsmelo releases on GitHub at launch and every 6 hours.
    pub auto_check_updates: bool,
    /// Which releases to follow: Stable (tested) or Beta (new features first).
    pub update_channel: Channel,
    /// Handle simple requests ("open Spotify", "new tab", "scroll down") on this Mac
    /// in about a millisecond, with no AI call. Anything else goes to the model.
    pub instant_commands: bool,
    /// Let runs started from the phone or Telegram use connector tools. Off by
    /// default: text that arrives remotely must not reach your connected services.
    /// Delegating to coding agents stays off for remote runs either way.
    pub remote_can_use_connectors: bool,
    /// How deliberately Marsmelo acts: glide, pause between steps, countdown.
    pub action_speed: island::Speed,
    /// Bring back the old cursor pill, countdown pill and minimised call pill instead of the Island.
    pub legacy_pills: bool,
    /// Only talk to models on this Mac (Ollama, LM Studio). Anything else is refused.
    pub local_only: bool,
    /// Daily spend limit in US dollars. 0 means no limit.
    pub daily_cap_usd: f64,
    /// Away mode: routines still run, but steps that need someone watching are queued as questions.
    pub away: bool,
    /// Start acting while the person is still talking: safe instant steps run as soon as the words
    /// are clear, and the screen is read ahead for longer tasks.
    pub early_start: bool,
    /// Who turns speech into text for the mic button and push-to-talk: "mac" (the Mac's own on-device
    /// dictation, the default) or "server" (an OpenAI-compatible `/v1/audio/transcriptions` endpoint).
    pub stt_provider: String,
    /// Base address of that endpoint, e.g. `http://127.0.0.1:8080/v1`.
    pub stt_base_url: String,
    /// Model name the server should use, e.g. `whisper-1`.
    pub stt_model: String,
}

impl Settings {
    /// These settings with only what changed between `old` and `new` applied: for a change that was
    /// confirmed later, when something else may have been changed in the meantime.
    pub fn with_changes(&self, old: &Settings, new: &Settings) -> Settings {
        let json = |s: &Settings| serde_json::to_value(s).unwrap_or_default();
        let (mut now, old, new) = (json(self), json(old), json(new));
        if let (Some(now), Some(new)) = (now.as_object_mut(), new.as_object()) {
            for (k, v) in new.iter().filter(|(k, v)| old.get(*k) != Some(*v)) {
                now.insert(k.clone(), v.clone());
            }
        }
        serde_json::from_value(now).unwrap_or_else(|_| self.clone())
    }

    /// Store the result of "Connect a model": OpenRouter keeps the "openrouter" provider,
    /// everything else is an OpenAI-compatible endpoint with its own base URL.
    pub fn apply_connection(&mut self, openrouter: bool, provider_name: &str, base_url: &str, model: &str) {
        self.provider = if openrouter { "openrouter" } else { "openai-compatible" }.into();
        self.provider_name = provider_name.into();
        self.base_url = base_url.trim_end_matches('/').into();
        self.brain_model = model.into();
    }

    /// How much to ask of the model in use: cloud models get everything, small models on this Mac get
    /// a shorter screen list and fewer tools (see [`mm_models::local::profile_for`]).
    pub fn model_profile(&self, model: &str) -> mm_models::local::Profile {
        if self.provider == "openai-compatible" {
            mm_models::local::profile_for(&self.base_url, model)
        } else {
            mm_models::local::profile_for(mm_models::OPENROUTER_BASE, model)
        }
    }

    fn endpoint_label(&self) -> &str {
        if self.provider_name.is_empty() { "Custom endpoint" } else { &self.provider_name }
    }

    /// Apply a mode name from the command line: "background", "visual" or "practice".
    pub fn apply_mode_name(&mut self, name: &str) -> Result<()> {
        match name.trim().to_lowercase().as_str() {
            "practice" => self.practice = true,
            other => match Mode::parse(other) {
                Some(m) => self.mode = m,
                None => bail!("mode must be background, visual or practice (got '{name}')"),
            },
        }
        Ok(())
    }

    /// Read stored settings, upgrading older ones: a saved `move_pointer: true`
    /// becomes Visual mode, `false` becomes Background. Before version 2 replies were spoken by default;
    /// now they are shown on the pill, so the old default becomes silence ("always" was a choice and stays).
    pub fn from_json(raw: &str) -> Result<Settings> {
        let mut v: serde_json::Value = serde_json::from_str(raw)?;
        if let Some(o) = v.as_object_mut()
            && !o.contains_key("mode")
            && let Some(mp) = o.get("move_pointer").and_then(|m| m.as_bool())
        {
            o.insert("mode".into(), serde_json::json!(if mp { Mode::Visual } else { Mode::Background }));
        }
        if let Some(o) = v.as_object_mut()
            && o.get("version").and_then(|x| x.as_u64()).unwrap_or(1) < 2
        {
            if o.get("speak_replies").is_none_or(|m| m == "when_asked") {
                o.insert("speak_replies".into(), "off".into());
                o.insert("call_speak_replies".into(), false.into());
            }
            o.insert("version".into(), SETTINGS_VERSION.into());
        }
        let whole = serde_json::from_value(v.clone());
        if whole.is_err()
            && let Some(o) = v.as_object_mut()
        {
            // One value this version cannot read (written by another version, or by hand) must not
            // take every other choice with it, "Local only" and "Always ask" included.
            o.retain(|k, x| serde_json::from_value::<Settings>(serde_json::json!({ k.as_str(): x.clone() })).is_ok());
            return Ok(serde_json::from_value(v)?);
        }
        Ok(whole?)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "openrouter".into(),
            provider_name: String::new(),
            base_url: mm_models::OPENROUTER_BASE.into(),
            brain_model: mm_models::picks::BRAIN.into(),
            checker_model: mm_models::picks::CHECKER.into(),
            grounder_model: mm_models::picks::GROUNDER.into(),
            locator_model: mm_models::picks::LOCATOR.into(),
            strong_model: String::new(),
            stronger: Default::default(),
            fast_mode: true,
            mouse_speed: "normal".into(),
            // Background mode leans on macOS accessibility actions; Windows is more reliable with real input.
            mode: if cfg!(windows) { Mode::Visual } else { Mode::Background },
            confirm_seconds: 3,
            always_ask: false,
            takeover: true,
            practice: false,
            learn: true,
            max_rounds: 12,
            custom_instructions: String::new(),
            delegate_writes: false,
            hotkey: if cfg!(windows) { "Ctrl+Alt+Space" } else { "Alt+Space" }.into(),
            voice_locale: String::new(),
            voice_auto_send: true,
            push_to_talk_hotkey: if cfg!(windows) { "Ctrl+Alt+Shift+Space" } else { "Alt+Shift+Space" }.into(),
            call_hotkey: if cfg!(windows) { "Ctrl+Alt+Shift+C" } else { "Alt+Shift+C" }.into(),
            call_speak_replies: false,
            call_live: false,
            wake: false,
            wake_phrase: wake::DEFAULT.into(),
            version: SETTINGS_VERSION,
            theme: "system".into(),
            pill_color: String::new(),
            onboarded: false,
            remote_enabled: false,
            relay_url: "http://127.0.0.1:8787".into(),
            relay_embedded: true,
            relay_lan: false,
            notify: true,
            dream: true,
            screen_diff: true,
            speak_replies: speech::SpeakReplies::Off,
            speech_voice: String::new(),
            speech_rate: 1.0,
            auto_check_updates: true,
            update_channel: Channel::Stable,
            instant_commands: true,
            remote_can_use_connectors: false,
            action_speed: island::Speed::Balanced,
            legacy_pills: false,
            local_only: false,
            daily_cap_usd: 0.0,
            away: false,
            early_start: true,
            stt_provider: "mac".into(),
            stt_base_url: String::new(),
            stt_model: mm_models::transcribe::DEFAULT_MODEL.into(),
        }
    }
}

/// Most characters of custom instructions that are kept and sent.
pub const MAX_INSTRUCTIONS: usize = 2000;

pub fn clip_instructions(s: &str) -> String {
    s.chars().take(MAX_INSTRUCTIONS).collect()
}

const ACTIVE_CHAT_KEY: &str = "active_chat";
/// A conversation untouched for this long is closed; the next request starts a new one.
pub const ACTIVE_CHAT_IDLE_SECS: i64 = 6 * 3600;
const HISTORY_MESSAGES: usize = 8;
const HISTORY_CLIP: usize = 700;

/// A message clipped to `n` characters for a one-line preview.
pub fn short_text(s: &str, n: usize) -> String {
    tools::short(s, n)
}

/// A chat title from its first request.
pub fn chat_title(task: &str) -> String {
    let t: String = task.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "New task".into(),
    }
}

/// Where a run was started from. Phone and Telegram runs are driven by text that
/// arrives over the network, so they get fewer tools and never auto-proceed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RunOrigin {
    #[default]
    Local,
    Webview,
    Scheduled,
    Phone,
    Telegram,
    /// Started by another coding agent through `marsmelo mcp`.
    Mcp,
    /// One of the tasks that run beside the person's own (see [`bots`]).
    Bot,
}

impl RunOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            RunOrigin::Local => "local",
            RunOrigin::Webview => "webview",
            RunOrigin::Scheduled => "scheduled",
            RunOrigin::Phone => "phone",
            RunOrigin::Telegram => "telegram",
            RunOrigin::Mcp => "mcp",
            RunOrigin::Bot => "bot",
        }
    }
    /// Started by a message from outside this Mac.
    pub fn is_remote(self) -> bool {
        matches!(self, RunOrigin::Phone | RunOrigin::Telegram)
    }
    /// Asked for by something other than the person at this Mac (a phone, a chat, or another
    /// agent): every risky step waits for a real click, never a countdown that runs out.
    pub fn needs_click(self) -> bool {
        self.from_outside() || matches!(self, RunOrigin::Webview | RunOrigin::Bot)
    }
    /// Asked for by someone or something other than the person at this Mac: no coding agents,
    /// and connectors or follow-up tasks only if Settings allow it. The app's own window
    /// (Webview) is the person at this Mac, so it keeps every tool.
    pub fn from_outside(self) -> bool {
        self.is_remote() || self == RunOrigin::Mcp
    }
}

struct ActiveRun {
    inbox: Arc<Inbox>,
    run_id: i64,
    chat_id: Option<i64>,
}

/// The run slot, held from the moment a task is accepted until it ends. Dropping
/// it frees the slot. Get one with [`Runtime::try_reserve`], hand it to
/// [`Runtime::run_reserved`].
pub struct Reservation {
    rt: Arc<Runtime>,
    inbox: Arc<Inbox>,
    /// Set for a bot, which has its own place and leaves the run slot alone.
    bot: Option<u32>,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.bot.is_some() {
            return;
        }
        // Stamp the idle clock first, so no tidy can qualify between the two.
        *self.rt.last_activity.lock().unwrap() = std::time::Instant::now();
        *self.rt.active.lock().unwrap() = None;
    }
}

pub struct Runtime {
    pub store: Store,
    // Declared after the store so the SQLite connection is dropped first.
    _data_lock: Option<mm_sys::data_reset::DataLock>,
    pub data_dir: PathBuf,
    pub connectors: Connectors,
    agents_cache: tokio::sync::RwLock<Option<Vec<mm_agents::AgentInfo>>>,
    active: Mutex<Option<ActiveRun>>,
    practice_desktop: Arc<PracticeDesktop>,
    mac_desktop: Arc<MacDesktop>,
    env_key: Option<String>,
    /// Where the model key is saved: the Keychain, or memory for an in-memory runtime.
    secrets: Arc<dyn mm_store::SecretBackend>,
    /// Finished tasks that are still being learned from.
    learning: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    instant: Mutex<instant::InstantState>,
    /// Every event of every run, for listeners besides the one that started it
    /// (the phone link). See `subscribe`.
    events: tokio::sync::broadcast::Sender<Event>,
    /// When the last run ended (or the app opened): memory tidying waits for quiet.
    last_activity: Mutex<std::time::Instant>,
    /// How many of Marsmelo's own drawings are on screen (the app reports it).
    pub drawings: std::sync::atomic::AtomicUsize,
    early: Mutex<early::EarlyState>,
    watches: Mutex<watch::WatchSet>,
    /// A request that stopped in the middle, and when: what is said next completes it.
    half: Mutex<Option<(String, std::time::Instant)>>,
    bots: Mutex<bots::Bots>,
}

/// `~/Library/Application Support/Marsmelo`, or `%APPDATA%\Marsmelo` on Windows.
pub fn default_data_dir() -> PathBuf {
    data_dir_for(cfg!(windows), |k| std::env::var(k).ok(), |p| p.join("marsmelo.db").is_file())
}

fn data_dir_for(windows: bool, env: impl Fn(&str) -> Option<String>, in_use: impl Fn(&Path) -> bool) -> PathBuf {
    let var = |k: &str| env(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    let mac_style = var("HOME").map(|h| h.join("Library/Application Support/Marsmelo"));
    if !windows {
        return mac_style.unwrap_or_else(|| PathBuf::from("/tmp/Library/Application Support/Marsmelo"));
    }
    // HOME is not a Windows variable, but Git and some editors set it, and earlier builds went by it:
    // a folder there that already holds chats stays in use.
    if let Some(old) = mac_style.filter(|p| in_use(p)) {
        return old;
    }
    // Not %LOCALAPPDATA%\Marsmelo: the installer puts the program itself there.
    var("APPDATA")
        .or_else(|| var("USERPROFILE").map(|h| h.join("AppData").join("Roaming")))
        .unwrap_or_else(std::env::temp_dir)
        .join("Marsmelo")
}

impl Runtime {
    pub fn open(data_dir: &Path) -> Result<Arc<Runtime>> {
        Self::open_inner(data_dir, true, Arc::new(keyguard::KeychainSecrets))
    }

    /// Like [`Runtime::open`], but keys are kept in memory only: for tests that need a real data folder.
    #[doc(hidden)]
    pub fn open_without_keychain(data_dir: &Path) -> Result<Arc<Runtime>> {
        Self::open_inner(data_dir, true, Arc::new(keyguard::MemorySecrets::default()))
    }

    /// Diagnostics do not migrate connector secrets or open the system credential store.
    pub fn open_for_diagnostics(data_dir: &Path) -> Result<Arc<Runtime>> {
        Self::open_inner(data_dir, false, Arc::new(keyguard::KeychainSecrets))
    }

    fn open_inner(data_dir: &Path, use_secrets: bool, secrets: Arc<dyn mm_store::SecretBackend>) -> Result<Arc<Runtime>> {
        if mm_sys::data_reset::has_pending(data_dir)? {
            bail!("Marsmelo has a pending reset. Open the desktop app to finish it.");
        }
        // Chats, step text and connector settings: for this user only.
        // Only a folder Marsmelo made, or one that already holds its database, is locked down: MARSMELO_DATA
        // may point anywhere, and a shared folder must keep its mode.
        mm_sys::data_reset::initialize_data_dir(data_dir)?;
        let ours = data_dir.join(".marsmelo-data").is_file() || data_dir.join("marsmelo.db").exists();
        if ours {
            mm_sys::fsperm::private_dir(data_dir)?;
        } else {
            std::fs::create_dir_all(data_dir)?;
        }
        let data_lock = mm_sys::data_reset::lock_runtime(data_dir)?;
        let db = data_dir.join("marsmelo.db");
        let store = if use_secrets { Store::open_with_secrets(&db, secrets.clone())? } else { Store::open(&db)? };
        if ours {
            let _ = mm_sys::fsperm::private_data_folder(data_dir);
        }
        if use_secrets && data_dir == default_data_dir() {
            mm_sys::data_reset::enroll_legacy_default(data_dir, &mm_sys::data_reset::home()?, &data_lock)?;
        }
        // A run with no end was cut off by a crash, a kill or a restart, and a routine claimed by a ticker
        // that was killed would otherwise look "running" forever. When nobody else has this data open that
        // is certain; with another Marsmelo process open (the command line, an MCP client) only old ones are.
        if data_lock.is_first() {
            let _ = store.close_unfinished_runs();
            let _ = store.interrupt_stale_schedules(-1);
        } else {
            let _ = store.close_stale_runs(2 * 3600);
            let _ = store.interrupt_stale_schedules(2 * 3600);
        }
        skills::seed_examples(&skills::skills_dir(data_dir));
        Ok(Runtime::wired(Arc::new(Runtime {
            store,
            _data_lock: Some(data_lock),
            data_dir: data_dir.to_path_buf(),
            connectors: Connectors::default(),
            agents_cache: Default::default(),
            active: Mutex::new(None),
            practice_desktop: Arc::new(PracticeDesktop::default()),
            mac_desktop: Arc::new(MacDesktop::default()),
            env_key: std::env::var("OPENROUTER_API_KEY").ok().filter(|k| !k.trim().is_empty()),
            secrets,
            learning: Mutex::default(),
            instant: Default::default(),
            events: tokio::sync::broadcast::channel(512).0,
            last_activity: Mutex::new(std::time::Instant::now()),
            drawings: Default::default(),
            early: Default::default(),
            watches: Default::default(),
            half: Mutex::default(),
            bots: Mutex::default(),
        })))
    }

    pub fn open_in_memory() -> Result<Arc<Runtime>> {
        Ok(Runtime::wired(Arc::new(Runtime {
            store: Store::open_in_memory()?,
            _data_lock: None,
            data_dir: std::env::temp_dir().join("marsmelo-test"),
            connectors: Connectors::default(),
            agents_cache: Default::default(),
            active: Mutex::new(None),
            practice_desktop: Arc::new(PracticeDesktop::default()),
            mac_desktop: Arc::new(MacDesktop::default()),
            env_key: None,
            secrets: Arc::new(keyguard::MemorySecrets::default()),
            learning: Mutex::default(),
            instant: Default::default(),
            events: tokio::sync::broadcast::channel(512).0,
            last_activity: Mutex::new(std::time::Instant::now()),
            drawings: Default::default(),
            early: Default::default(),
            watches: Default::default(),
            half: Mutex::default(),
            bots: Mutex::default(),
        })))
    }

    /// Refreshed sign-in tokens go back where the old ones were.
    fn wired(rt: Arc<Runtime>) -> Arc<Runtime> {
        let weak = Arc::downgrade(&rt);
        rt.connectors.keep_tokens_with(move |id, tokens| {
            if let Some(rt) = weak.upgrade() {
                let _ = rt.store.set_connector_secret(id, "OAUTH", tokens);
            }
        });
        rt
    }

    /// A live feed of every event emitted by any run, whoever started it.
    /// Slow listeners may miss events (`RecvError::Lagged`); runs never wait.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// How long since a run last ended (or since the app opened).
    pub fn idle_for(&self) -> std::time::Duration {
        self.last_activity.lock().unwrap().elapsed()
    }

    pub fn settings(&self) -> Settings {
        self.store
            .get_setting("settings")
            .ok()
            .flatten()
            .and_then(|s| Settings::from_json(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let mut s = s.clone();
        s.custom_instructions = clip_instructions(&s.custom_instructions);
        s.wake_phrase = wake::tidy(&s.wake_phrase).unwrap_or_else(|_| wake::DEFAULT.into());
        s.daily_cap_usd = if s.daily_cap_usd.is_finite() { s.daily_cap_usd.clamp(0.0, 100_000.0) } else { 0.0 };
        self.store.set_setting("settings", &serde_json::to_string(&s)?)
    }

    // ------------------------------------------------------------ secrets

    /// The saved key, whatever host it belongs to: env var first, then the system secret store
    /// (Keychain / Credential Manager). To send it anywhere, use [`Runtime::api_key_for`], which
    /// checks the host.
    pub fn api_key(&self) -> Option<String> {
        if let Some(k) = &self.env_key {
            return Some(k.clone());
        }
        self.saved_key()
    }

    pub fn has_api_key(&self) -> bool {
        self.env_key.is_some() || self.has_saved_key()
    }

    /// Where the model key comes from ("env", "keychain"), never the key itself.
    pub fn api_key_source(&self) -> Option<&'static str> {
        if self.env_key.is_some() {
            Some("env")
        } else if self.has_api_key() {
            Some("keychain")
        } else {
            None
        }
    }

    /// Key presence for diagnostics, with the system credential store opt-in only.
    pub fn diagnostic_key_source(&self, check_saved_key: bool) -> Option<&'static str> {
        if self.env_key.is_some() { Some("env") }
        else if check_saved_key { self.api_key_source() }
        else { None }
    }

    /// Save (or forget) the key for the connection in use now. The key then goes only to that
    /// host (see [`keyguard`]); use [`Runtime::set_api_key_for`] to name another address.
    pub fn set_api_key(&self, key: Option<&str>) -> Result<()> {
        let host = keyguard::settings_key_host(&self.settings());
        self.write_key(key.map(str::trim).filter(|k| !k.is_empty()), &host)
    }

    // ------------------------------------------------------------ parts

    pub fn brain(&self, s: &Settings) -> (Arc<dyn Brain>, String) {
        if s.provider == "demo" {
            return (Arc::new(MockBrain), "offline-demo".into());
        }
        // Ollama and LM Studio on this Mac need no key, and the saved one (for a cloud service) is never sent to them.
        if s.provider == "openai-compatible" && privacy::is_local_url(&s.base_url) && mm_models::connect::kind_for_url(&s.base_url).is_local() {
            return (Arc::new(OpenAiCompat::new(&s.base_url, "", s.endpoint_label())), s.brain_model.clone());
        }
        let compat = s.provider == "openai-compatible";
        match self.api_key_for_settings(s) {
            keyguard::KeyUse::Key(k) if compat => (Arc::new(OpenAiCompat::new(&s.base_url, k, s.endpoint_label())), s.brain_model.clone()),
            keyguard::KeyUse::Key(k) => (Arc::new(OpenAiCompat::openrouter(k)), s.brain_model.clone()),
            // Another server on this Mac (llama.cpp, LocalAI...) may or may not want a key.
            keyguard::KeyUse::NoKey if compat && privacy::is_local_url(&s.base_url) => {
                (Arc::new(OpenAiCompat::new(&s.base_url, "", s.endpoint_label())), s.brain_model.clone())
            }
            // The saved key belongs to another host, or this address has no encryption: go without a key
            // (the server answers 401) rather than hand it over.
            blocked if blocked.is_blocked() && compat => (Arc::new(OpenAiCompat::new(&s.base_url, "", s.endpoint_label())), s.brain_model.clone()),
            _ => (Arc::new(MockBrain), "offline-demo".into()),
        }
    }

    /// The same provider and key with another model, watched and limited like the everyday one.
    pub(crate) fn brain_with(&self, s: &Settings, model: &str, run_id: i64) -> (Arc<dyn Brain>, String) {
        let s = Settings { brain_model: model.to_string(), ..s.clone() };
        let (brain, model) = self.brain(&s);
        let brain = privacy::AuditedBrain::wrap(brain, self.store.clone(), Some(run_id), privacy::endpoint_of(&s, &model), s.local_only);
        (brain, model)
    }

    pub fn desktop(&self, s: &Settings) -> Arc<dyn Desktop> {
        if s.practice { self.practice_desktop.clone() } else { self.mac_desktop.clone() }
    }

    /// Messages sent in practice mode: (to, subject, body).
    pub fn practice_sent(&self) -> Vec<(String, String, String)> {
        self.practice_desktop.sent.lock().unwrap().clone()
    }

    /// Practice mode: remember a bridge mail compose or send as if it had happened.
    pub fn practice_bridge_mail(&self, action: &str, args: &serde_json::Value) {
        self.practice_desktop.bridge_mail(action, args);
    }

    pub fn practice_log(&self) -> Vec<String> {
        self.practice_desktop.log.lock().unwrap().clone()
    }

    pub async fn agents(&self) -> Vec<mm_agents::AgentInfo> {
        if let Some(a) = self.agents_cache.read().await.clone() {
            return a;
        }
        let found = mm_agents::detect().await;
        *self.agents_cache.write().await = Some(found.clone());
        found
    }

    /// Start/stop connectors to match the saved list. In practice mode nothing
    /// real is started (a later normal run starts them).
    pub async fn sync_connectors(&self) {
        if !self.settings().practice {
            self.sync_connectors_now().await;
        }
    }

    async fn sync_connectors_now(&self) {
        let mut all = self.store.list_connectors().unwrap_or_default();
        // "Local only" means nothing leaves this computer: plugins that live on a server wait.
        if self.settings().local_only {
            all.retain(|c| c.kind != "mcp-http" || mm_mcp::check_url(&c.command).is_ok_and(|u| u.scheme() == "http"));
        }
        self.connectors.sync(&all).await;
    }

    /// Get connectors ready for a task, but do not hold it up for one that is slow to start:
    /// that one goes on starting and is there for the next task.
    async fn connectors_for_task(self: &Arc<Self>) {
        let rt = self.clone();
        let sync = tokio::spawn(async move { rt.sync_connectors_now().await });
        let _ = tokio::time::timeout(std::time::Duration::from_secs(6), sync).await;
    }

    pub async fn connector_status(&self) -> Vec<connectors::ConnectorStatus> {
        let all = self.store.list_connectors_redacted().unwrap_or_default();
        self.connectors.status(&all).await
    }

    // ------------------------------------------------------------ runs

    pub fn is_running(&self) -> bool {
        self.active.lock().unwrap().is_some()
    }

    pub fn control(&self, c: Control) -> bool {
        match self.active.lock().unwrap().as_ref() {
            Some(a) => {
                a.inbox.push(c);
                true
            }
            None => false,
        }
    }

    /// Like `control`, but only if `run_id` is the run in progress: a control issued for a
    /// finished run (a stale approval, a late Stop) never lands on the next one.
    pub fn control_for_run(&self, run_id: i64, c: Control) -> bool {
        match self.active.lock().unwrap().as_ref() {
            Some(a) if a.run_id == run_id => {
                a.inbox.push(c);
                true
            }
            _ => false,
        }
    }

    /// Claim the one run slot right now, or fail with a readable message. Call
    /// this before telling anyone a task was accepted.
    pub fn try_reserve(self: &Arc<Self>) -> Result<Reservation> {
        let mut a = self.active.lock().unwrap();
        if a.is_some() {
            bail!("Marsmelo is already working on a task");
        }
        let inbox = Arc::new(Inbox::default());
        *a = Some(ActiveRun { inbox: inbox.clone(), run_id: 0, chat_id: None });
        Ok(Reservation { rt: self.clone(), inbox, bot: None })
    }

    /// Run a task to the end (the caller decides whether to spawn it).
    pub async fn run_task(self: &Arc<Self>, task: &str, chat_id: Option<i64>, emit: Emit) -> Result<agent::Outcome> {
        self.run_task_with(task, chat_id, emit, None).await
    }

    /// Like run_task, with settings for this run only (never saved).
    pub async fn run_task_with(
        self: &Arc<Self>,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
        overrides: Option<Settings>,
    ) -> Result<agent::Outcome> {
        self.run_task_from(RunOrigin::Local, task, chat_id, emit, overrides).await
    }

    /// Like run_task_with, for a run that came from `origin`.
    pub async fn run_task_from(
        self: &Arc<Self>,
        origin: RunOrigin,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
        overrides: Option<Settings>,
    ) -> Result<agent::Outcome> {
        let reservation = self.try_reserve()?;
        self.run_reserved_from(origin, reservation, task, chat_id, emit, overrides).await
    }

    /// Run a task in a slot that was reserved earlier (and free it at the end).
    pub async fn run_reserved(
        self: &Arc<Self>,
        reservation: Reservation,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
        overrides: Option<Settings>,
    ) -> Result<agent::Outcome> {
        self.run_reserved_from(RunOrigin::Local, reservation, task, chat_id, emit, overrides).await
    }

    /// [`run_reserved`](Self::run_reserved) for a run that came from `origin`.
    pub async fn run_reserved_from(
        self: &Arc<Self>,
        origin: RunOrigin,
        reservation: Reservation,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
        overrides: Option<Settings>,
    ) -> Result<agent::Outcome> {
        // Everything the run emits also goes to `subscribe()` listeners.
        let events = self.events.clone();
        let emit: Emit = Arc::new(move |e: Event| {
            let _ = events.send(e.clone());
            emit(e);
        });
        // The Timeline keeps every step of the run.
        let emit = timeline::record(self.store.clone(), emit);
        let task = task.trim();
        if task.is_empty() {
            bail!("empty task");
        }
        // "Turn off" … "the wifi": the second half of a request that was cut short.
        let whole = self.take_half(origin).map(|half| unfinished::joined(&half, task));
        let task = whole.as_deref().unwrap_or(task);
        let settings = overrides.unwrap_or_else(|| self.settings());
        // "faster" / "slow down" / "speed fast": the speed dial, no model.
        if let Some(cmd) = island::parse_speed_command(task) {
            return self.run_speed_command(reservation, cmd, task, chat_id, emit).await;
        }
        // "make the pill red", "be quiet", "talk slower": Marsmelo's own look and voice, no model.
        if let Some(change) = selfset::parse(task) {
            return self.run_self_change(origin, reservation, change, task, chat_id, emit).await;
        }
        // "where is the time on the screen?": a rectangle and a label, no model.
        if settings.instant_commands
            && matches!(origin, RunOrigin::Local | RunOrigin::Webview)
            && let Some(found) = self.plan_point(task).await
        {
            return self.run_point(reservation, found, task, chat_id, emit).await;
        }
        // "tell me when Safari says Done", "stop watching": a watch starts, no model.
        if settings.instant_commands
            && let Some(phrase) = self.plan_watch(task).await
        {
            return self.run_watch_command(reservation, phrase, origin, task, chat_id, emit).await;
        }
        // "every morning at 9, summarise my mail": a routine is added, nothing runs now.
        if settings.instant_commands
            && let Some(r) = self.plan_routine(origin, task)
        {
            return self.run_routine_command(reservation, r, origin, task, chat_id, emit).await;
        }
        // The first action of this run is timed (from the first spoken word when it began as speech).
        let emit = self.timing_for_task(task, emit);
        // Work in the app the person is in now, not where the last task worked. A screen read a moment
        // ago, while they were still talking, already did this.
        if !(settings.early_start && self.has_warm()) {
            self.desktop(&settings).begin_task();
        }
        // Simple requests run locally with no model call at all.
        if settings.instant_commands
            && let Some(plan) = self.plan_instant(task).await
        {
            return self.run_instant(reservation, plan, task, chat_id, emit, (settings, origin)).await;
        }
        // "in the background, sort my downloads": a bot does it, and the person can go on.
        if matches!(origin, RunOrigin::Local | RunOrigin::Webview)
            && let Some(job) = bots::asked(task)
        {
            let said = match self.start_bot(&job, bots::Worker::Apps, "") {
                Ok(_) => "A bot is on it. I'll tell you when it is done.".to_string(),
                Err(e) => format!("{e:#}."),
            };
            return self.answer_here(reservation, said, task, chat_id, emit).await;
        }
        // Half a request ("Turn off", "I'm feeling very") is asked about, never guessed at.
        if matches!(origin, RunOrigin::Local | RunOrigin::Webview)
            && let Some(q) = unfinished::question(task)
        {
            *self.half.lock().unwrap() = Some((task.to_string(), std::time::Instant::now()));
            return self.answer_here(reservation, q, task, chat_id, emit).await;
        }
        let desktop = self.desktop(&settings);
        self.run_with_model(reservation, desktop, settings, origin, task, chat_id, emit).await
    }

    /// The part of a run that thinks: the model, its tools, and what is learned afterwards. The person's own
    /// task and every bot go through here, each with its own desktop.
    #[allow(clippy::too_many_arguments)]
    async fn run_with_model(
        self: &Arc<Self>,
        reservation: Reservation,
        desktop: Arc<dyn Desktop>,
        settings: Settings,
        origin: RunOrigin,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
    ) -> Result<agent::Outcome> {
        let is_bot = reservation.bot.is_some();
        let (brain, model) = self.brain(&settings);
        let inbox = reservation.inbox.clone();
        let run_id = self.store.start_run(chat_id, task, &brain.name(), &model)?;
        let _ = self.store.set_run_origin(run_id, origin.as_str());
        // Every request is logged by kind, and Local only is enforced here, for every path that talks to the model.
        let brain = privacy::AuditedBrain::wrap(brain, self.store.clone(), Some(run_id), privacy::endpoint_of(&settings, &model), settings.local_only);
        if !is_bot && let Some(a) = self.active.lock().unwrap().as_mut() {
            a.run_id = run_id;
            a.chat_id = chat_id;
        }
        let slot = reservation; // freed when the run has finished, or when this function ends early
        let history = self.chat_history(chat_id);

        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted {
            run_id,
            chat_id,
            task: task.into(),
            brain: if model == "offline-demo" { "Offline demo".into() } else { model.clone() },
            desktop: desktop.kind().into(),
        });

        let started = std::time::Instant::now();
        let user_facts = self.store.relevant_memories(task, 16).unwrap_or_default();
        let (facts, notes): (Vec<_>, Vec<_>) = user_facts.into_iter().partition(|m| m.kind == MemoryKind::User);
        let recipes = self.store.find_skills(task, 3).unwrap_or_default();
        let agents = if settings.practice { vec![] } else { self.agents().await };
        // Practice mode must not reach anything real: no connectors, no delegation.
        // Remote runs (phone, Telegram) never delegate; connectors only if the person allowed it.
        let can_delegate = !agents.is_empty() && model != "offline-demo" && !settings.practice && !origin.from_outside();
        let profile = settings.model_profile(&model);
        let mut tool_specs = tools::builtin_tools(can_delegate);
        let before = history.iter().rev().find(|m| m.role == mm_models::Role::User).and_then(|m| match &m.content {
            Some(mm_models::Content::Text(t)) => Some(t.as_str()),
            _ => None,
        }).unwrap_or_default();
        tools::fitting(&mut tool_specs, &format!("{task} {before}"));
        let connector_names = if !tools::connectors_allowed(origin, &settings) {
            vec![]
        } else {
            self.connectors_for_task().await;
            tool_specs.extend(connectors::fit(self.connectors.tool_specs().await, task));
            self.connectors.names().await
        };
        // A small model on this Mac gets the core tools only: long tool lists make it pick the wrong one.
        if profile.slim {
            tool_specs = tools::slim_tools(tool_specs);
        }
        if is_bot {
            tool_specs.retain(|t| bots::fits_a_bot(&t.name));
        } else if origin.from_outside() {
            tool_specs.retain(|t| t.name != "start_bot");
        }
        let front_app = if is_bot {
            None
        } else if settings.practice { Some("Mail".to_string()) } else { desktop::front_app_name() };
        let skill_files = skills::list(&skills::skills_dir(&self.data_dir));
        let picked: Vec<skills::SkillFile> = skills::pick(&skill_files, task, front_app.as_deref(), 2).into_iter().cloned().collect();
        let intent = draw::detect_intent(task);
        let system_base = prompt::system_prompt(&prompt::PromptParts {
            user_facts: &facts,
            notes: &notes,
            recipes: &recipes,
            skills: &picked,
            custom_instructions: &settings.custom_instructions,
            connector_names: &connector_names,
            can_delegate,
            practice: settings.practice,
            mode: settings.mode,
            compact: profile.slim,
        });
        // Practice shows a pretend Mail window: guides to real apps would only confuse.
        let brief = if settings.practice { String::new() } else { self.app_brief(task, front_app.as_deref(), profile.slim) };
        let system = format!("{system_base}{brief}{}{}", draw::prompt_note(intent), if is_bot { bots::PROMPT } else { "" });

        let agent = Agent::new(self.clone(), desktop, brain.clone(), model.clone(), settings.clone(), inbox, emit.clone(), run_id, tool_specs.iter().map(|t| t.name.clone())).with_origin(origin);
        agent.set_intent(intent);
        emit(Event::ModeIntent { intent: intent.unwrap_or(draw::ModeIntent::Do).as_str().into(), source: if intent.is_some() { "rule" } else { "default" }.into() });
        // A screen read while the person was still talking, if what it was built on still holds.
        if settings.early_start && !is_bot {
            agent.set_first_view(self.take_warm(&early::prefix_key(&settings, &model, &history)));
        }
        let out = agent.run(task, tool_specs, system, history).await;

        if out.status == RunStatus::Done {
            let recipe = agent.recipe();
            if !recipe.is_empty() && recipe.len() <= 20
                && let Ok(skill) = self.store.save_skill(&tools::short(task, 60), task, &serde_json::to_string(&recipe)?) {
                    emit(Event::Learned { skill: skill.name });
                }
            for r in &recipes {
                let _ = self.store.record_skill_use(r.id, true);
            }
            self.learn_instant(task, &agent.calls());
            if settings.learn {
                agent.learn_apps();
            }
        }

        let ms = started.elapsed().as_millis() as u64;
        let _ = self.store.finish_run(
            run_id,
            out.status.as_str(),
            &out.summary,
            out.steps as i64,
            out.usage.cost_usd,
            out.usage.input_tokens as i64,
            out.usage.output_tokens as i64,
        );
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": out.status, "steps": out.steps, "cost_usd": out.usage.cost_usd, "ms": ms});
            let _ = self.store.add_message(c, "assistant", &out.summary, Some(&meta));
        }
        self.budget_check(0.0, &emit);
        emit(Event::Finished { run_id, status: out.status, summary: out.summary.clone(), steps: out.steps, cost_usd: out.usage.cost_usd, ms });
        // The next task can start now.
        drop(slot);
        // Anything worth remembering? One more question to the model, asked after the task is reported done:
        // it can take as long as any other answer, and nobody should wait for it.
        if out.status == RunStatus::Done && settings.learn && model != "offline-demo" {
            let (rt, task, summary) = (self.clone(), task.to_string(), out.summary.clone());
            let h = tokio::spawn(async move {
                let u = agent::reflect(&rt, &*brain, &model, &task, &summary, &emit).await;
                let _ = rt.store.add_run_cost(run_id, u.cost_usd, u.input_tokens as i64, u.output_tokens as i64);
                rt.budget_check(0.0, &emit);
            });
            let mut l = self.learning.lock().unwrap();
            l.retain(|h| !h.is_finished());
            l.push(h);
        }
        Ok(out)
    }

    /// The beginning of a request the person has not finished yet, if it was said a moment ago.
    fn take_half(&self, origin: RunOrigin) -> Option<String> {
        if !matches!(origin, RunOrigin::Local | RunOrigin::Webview) {
            return None;
        }
        let (half, at) = self.half.lock().unwrap().take()?;
        (at.elapsed() < std::time::Duration::from_secs(20)).then_some(half)
    }

    /// Answer on the spot, with no model and no steps.
    pub(crate) async fn answer_here(self: &Arc<Self>, reservation: Reservation, answer: String, task: &str, chat_id: Option<i64>, emit: Emit) -> Result<agent::Outcome> {
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": "answered", "steps": 0, "cost_usd": 0.0, "ms": 0});
            let _ = self.store.add_message(c, "assistant", &answer, Some(&meta));
        }
        let _ = self.store.finish_run(run_id, "answered", &answer, 0, 0.0, 0, 0);
        emit(Event::Finished { run_id, status: RunStatus::Answered, summary: answer.clone(), steps: 0, cost_usd: 0.0, ms: 0 });
        Ok(agent::Outcome { status: RunStatus::Answered, summary: answer, steps: 0, usage: Default::default() })
    }

    /// Wait for what finished tasks are still being learned from. For a program that ends right after its
    /// task (the command line); the app just goes on.
    pub async fn finish_learning(&self) {
        let all = std::mem::take(&mut *self.learning.lock().unwrap());
        for h in all {
            let _ = h.await;
        }
    }

    // ---------- the one ongoing conversation ----------

    /// The chat everything the user says continues, if there is a fresh one
    /// (used within the last 6 hours). Stored, so it survives a restart.
    pub fn active_chat(&self) -> Option<i64> {
        self.active_chat_at(chrono::Utc::now().timestamp())
    }

    fn active_chat_at(&self, now: i64) -> Option<i64> {
        let id: i64 = self.store.get_setting(ACTIVE_CHAT_KEY).ok()??.parse().ok()?;
        let chat = self.store.get_chat(id).ok()??;
        (now - chat.updated_at < ACTIVE_CHAT_IDLE_SECS).then_some(id)
    }

    /// Which chat a request belongs to. An explicit chat (picked in the main
    /// window) becomes the active one; no chat means the active one, or a new one
    /// (titled from the task) when there is none or it went idle.
    pub fn resolve_chat(&self, requested: Option<i64>, task: &str) -> Result<i64> {
        self.resolve_chat_at(requested, task, chrono::Utc::now().timestamp())
    }

    fn resolve_chat_at(&self, requested: Option<i64>, task: &str, now: i64) -> Result<i64> {
        let id = match requested {
            Some(id) => id,
            None => match self.active_chat_at(now) {
                Some(id) => id,
                None => self.store.create_chat(&chat_title(task))?.id,
            },
        };
        self.store.set_setting(ACTIVE_CHAT_KEY, &id.to_string())?;
        Ok(id)
    }

    #[doc(hidden)]
    pub fn active_chat_for_test(&self, now: i64) -> Option<i64> {
        self.active_chat_at(now)
    }
    #[doc(hidden)]
    pub fn resolve_chat_for_test(&self, requested: Option<i64>, task: &str, now: i64) -> Result<i64> {
        self.resolve_chat_at(requested, task, now)
    }
    #[doc(hidden)]
    pub fn chat_history_for_test(&self, chat_id: Option<i64>) -> Vec<mm_models::Message> {
        self.chat_history(chat_id)
    }

    /// Start over: the next request opens a fresh conversation.
    pub fn new_conversation(&self) -> Result<()> {
        self.store.set_setting(ACTIVE_CHAT_KEY, "")
    }

    /// Recent turns of a chat as model messages, kept small: the last few
    /// messages, each clipped.
    pub(crate) fn chat_history(&self, chat_id: Option<i64>) -> Vec<mm_models::Message> {
        let Some(c) = chat_id else { return vec![] };
        let msgs = self.store.recent_messages(c, HISTORY_MESSAGES).unwrap_or_default();
        let mut out: Vec<mm_models::Message> = vec![];
        for m in msgs {
            let t = tools::short(&m.content, HISTORY_CLIP);
            if t.trim().is_empty() {
                continue;
            }
            match m.role.as_str() {
                "user" => out.push(mm_models::Message::user(format!("Task: {t}"))),
                "assistant" => out.push(mm_models::Message::assistant(Some(t), vec![])),
                _ => {}
            }
        }
        out
    }

    pub fn active_run_id(&self) -> Option<i64> {
        self.active.lock().unwrap().as_ref().map(|a| a.run_id).filter(|id| *id != 0)
    }

    /// (run id, chat id) of the task in progress, if any.
    pub fn active_run(&self) -> Option<(i64, Option<i64>)> {
        self.active.lock().unwrap().as_ref().filter(|a| a.run_id != 0).map(|a| (a.run_id, a.chat_id))
    }

    /// Marsmelo is quitting: a task still going ends here, so say so now instead of leaving it "running".
    pub fn cut_off_active_run(&self) {
        if let Some(id) = self.active_run_id() {
            self.control(Control::Stop);
            let _ = self.store.cut_off_run(id);
        }
    }

    /// Run any schedules that are due (one at a time, only when idle).
    pub async fn tick_schedules(self: &Arc<Self>, emit: Emit) -> Result<usize> {
        if self.is_running() {
            return Ok(0);
        }
        let now = chrono::Local::now();
        let due = self.store.due_schedules(now)?;
        let mut ran = 0;
        for s in due {
            let Some(expected) = s.next_run else { continue };
            // Take the run slot first: never claim an occurrence we cannot start.
            let Ok(slot) = self.try_reserve() else { break };
            if !self.store.claim_schedule(s.id, now, expected)? {
                continue; // another Marsmelo process took it
            }
            let chat = self.store.create_chat(&format!("⏰ {}", s.name))?;
            let status = match self.run_reserved_from(RunOrigin::Scheduled, slot, &s.task, Some(chat.id), emit.clone(), None).await {
                Ok(o) => o.status.as_str().to_string(),
                Err(e) => format!("failed: {e}"),
            };
            self.store.set_schedule_status(s.id, &status)?;
            ran += 1;
        }
        Ok(ran)
    }

    /// Local AI usage plus Marsmelo's own spend and the OpenRouter balance.
    pub async fn usage(&self) -> serde_json::Value {
        self.usage_with_saved_key(true).await
    }

    pub async fn usage_with_saved_key(&self, check_saved_key: bool) -> serde_json::Value {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_default();
        let local = tokio::task::spawn_blocking(move || mm_usage::collect_local(&home)).await.unwrap_or_default();
        let key = if check_saved_key { self.api_key_for("openrouter.ai") } else { self.env_key.clone() };
        let credits = match key {
            Some(k) => mm_usage::openrouter_credits(&k).await.ok(),
            None => None,
        };
        let today = self.store.spend_summary(1).ok();
        let week = self.store.spend_summary(7).ok();
        let month = self.store.spend_summary(30).ok();
        serde_json::json!({"local": local, "openrouter": credits, "marsmelo": {"today": today, "week": week, "month": month}})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_cut_off_by_a_restart_never_stays_running() {
        let dir = std::env::temp_dir().join(format!("mm-cutoff-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros()));
        let status = |rt: &Runtime, id: i64| rt.store.list_runs(20).unwrap().into_iter().find(|r| r.id == id).unwrap().status;
        let app = Runtime::open_without_keychain(&dir).unwrap();
        let chat = app.store.create_chat("c").unwrap().id;
        let run = app.store.start_run(Some(chat), "open Notes", "p", "m").unwrap();
        app.store.add_message(chat, "user", "open Notes", None).unwrap();
        // A second process (the command line) opens the same data while the app works: hands off.
        let cli = Runtime::open_without_keychain(&dir).unwrap();
        assert_eq!(status(&cli, run), "running");
        // Both gone, as after a crash and restart a second later: the run is over.
        drop((app, cli));
        let app = Runtime::open_without_keychain(&dir).unwrap();
        assert_eq!(status(&app, run), "interrupted");
        assert_eq!(app.chat_history(Some(chat)).len(), 2, "the old task has an answer, so it is not done again");
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pretend model on this Mac: finishes the task at once, and takes a second to say what it learned.
    async fn model_that_learns_slowly() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                tokio::spawn(async move {
                    let (mut buf, mut tmp) = (Vec::new(), [0u8; 16384]);
                    let text = loop {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        buf.extend_from_slice(&tmp[..n]);
                        let t = String::from_utf8_lossy(&buf).to_string();
                        let len = t.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                        if n == 0 || t.find("\r\n\r\n").is_some_and(|p| buf.len() >= p + 4 + len) {
                            break t;
                        }
                    };
                    let (name, args) = if text.contains("You extract lasting facts") {
                        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                        ("remember", r#"{\"content\":\"Likes short mails\"}"#)
                    } else {
                        ("done", r#"{\"summary\":\"All done\"}"#)
                    };
                    let body = format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"a\",\"function\":{{\"name\":\"{name}\",\"arguments\":\"{args}\"}}}}]}}}}],\"usage\":{{\"prompt_tokens\":10,\"completion_tokens\":1}}}}\n\ndata: [DONE]\n\n");
                    let _ = s.write_all(format!("HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                });
            }
        });
        base
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_task_is_reported_done_before_anything_is_learned_from_it() {
        // It used to stay "running" for one more model call, where Stop did nothing and a new request was
        // taken for a remark about the finished task.
        let rt = Runtime::open_in_memory().unwrap();
        let s = Settings { practice: true, learn: true, provider: "openai-compatible".into(), base_url: model_that_learns_slowly().await, brain_model: "m".into(), ..rt.settings() };
        rt.save_settings(&s).unwrap();
        let t = std::time::Instant::now();
        let out = rt.run_task("write to Sam", None, Arc::new(|_| {})).await.unwrap();
        assert!(t.elapsed() < std::time::Duration::from_millis(900), "waited {:?}", t.elapsed());
        assert_eq!((out.status, out.summary.as_str()), (events::RunStatus::Done, "All done"));
        assert!(!rt.is_running());
        let run = |rt: &Runtime| rt.store.list_runs(1).unwrap().remove(0);
        assert_eq!((run(&rt).status.as_str(), run(&rt).tokens_in), ("done", 10));
        rt.finish_learning().await;
        let known: Vec<String> = rt.store.list_memories(None).unwrap().into_iter().map(|m| m.content).collect();
        assert_eq!(known, vec!["Likes short mails"]);
        assert_eq!(run(&rt).tokens_in, 20, "what learning cost is counted too");
    }

    #[test]
    fn a_change_confirmed_late_keeps_what_was_changed_meanwhile() {
        let old = Settings { always_ask: true, mode: Mode::Background, ..Default::default() };
        let asked = Settings { always_ask: false, ..old.clone() };
        // While the box was open, the menu bar switched to Visual.
        let now = Settings { mode: Mode::Visual, ..old.clone() };
        let merged = now.with_changes(&old, &asked);
        assert!(!merged.always_ask);
        assert_eq!(merged.mode, Mode::Visual);
        assert_eq!(serde_json::to_value(old.with_changes(&old, &old)).unwrap(), serde_json::to_value(&old).unwrap());
    }

    #[test]
    fn background_is_the_default_mode() {
        let home = if cfg!(windows) { Mode::Visual } else { Mode::Background };
        assert_eq!(Settings::default().mode, home);
        assert_eq!(Settings::from_json("{}").unwrap().mode, home);
    }

    #[test]
    fn update_channel_defaults_to_stable_and_old_settings_migrate() {
        assert_eq!(Settings::default().update_channel, Channel::Stable);
        // Settings saved before channels existed have no such key and keep everything else.
        let old = Settings::from_json(r#"{"mode":"visual","auto_check_updates":false,"hotkey":"Alt+X"}"#).unwrap();
        assert_eq!(old.update_channel, Channel::Stable);
        assert_eq!((old.mode, old.auto_check_updates, old.hotkey.as_str()), (Mode::Visual, false, "Alt+X"));
        let b = Settings::from_json(r#"{"update_channel":"beta"}"#).unwrap();
        assert_eq!(b.update_channel, Channel::Beta);
        let json = serde_json::to_string(&b).unwrap();
        assert!(json.contains(r#""update_channel":"beta""#));
        assert_eq!(Settings::from_json(&json).unwrap().update_channel, Channel::Beta);
        // A value from some future build never wipes the other settings.
        assert_eq!(Settings::from_json(r#"{"update_channel":"nightly","hotkey":"Alt+X"}"#).unwrap().update_channel, Channel::Stable);
    }

    #[test]
    fn replies_became_silent_once() {
        let s = Settings::from_json(r#"{"speak_replies": "when_asked", "call_speak_replies": true}"#).unwrap();
        assert_eq!((s.speak_replies, s.call_speak_replies), (speech::SpeakReplies::Off, false));
        let s = Settings::from_json(r#"{"speak_replies": "always", "call_speak_replies": true}"#).unwrap();
        assert_eq!((s.speak_replies, s.call_speak_replies), (speech::SpeakReplies::Always, true));
        // Chosen again later: it stays.
        let s = Settings::from_json(r#"{"version": 2, "speak_replies": "when_asked", "call_speak_replies": true}"#).unwrap();
        assert_eq!((s.speak_replies, s.call_speak_replies), (speech::SpeakReplies::WhenAsked, true));
    }

    #[test]
    fn old_move_pointer_settings_migrate() {
        assert_eq!(Settings::from_json(r#"{"move_pointer":true}"#).unwrap().mode, Mode::Visual);
        // One unreadable value costs that value, not every choice.
        let odd = Settings::from_json(r#"{"local_only":true,"always_ask":true,"confirm_seconds":"soon","mode":"telepathy","hotkey":"Alt+X"}"#).unwrap();
        assert!(odd.local_only && odd.always_ask && odd.hotkey == "Alt+X");
        assert_eq!((odd.confirm_seconds, odd.mode), (3, Settings::default().mode));
        assert!(Settings::from_json("not json").is_err());
        assert_eq!(Settings::from_json(r#"{"move_pointer":false}"#).unwrap().mode, Mode::Background);
        // An explicit mode wins over the old switch.
        assert_eq!(Settings::from_json(r#"{"move_pointer":true,"mode":"background"}"#).unwrap().mode, Mode::Background);
        assert_eq!(Settings::from_json(r#"{"mode":"visual"}"#).unwrap().mode, Mode::Visual);
        // Round trip.
        let s = Settings { mode: Mode::Visual, ..Settings::default() };
        let back = Settings::from_json(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.mode, Mode::Visual);
    }

    #[test]
    fn saved_old_settings_load_through_the_runtime() {
        let rt = Runtime::open_in_memory().unwrap();
        rt.store.set_setting("settings", r#"{"move_pointer":true,"hotkey":"Alt+X"}"#).unwrap();
        let s = rt.settings();
        assert_eq!((s.mode, s.hotkey.as_str()), (Mode::Visual, "Alt+X"));
    }

    #[test]
    fn connect_a_model_persists_provider_url_and_model() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.apply_connection(false, "DeepSeek", "https://api.deepseek.com/", "deepseek-chat");
        rt.save_settings(&s).unwrap();
        let back = rt.settings();
        assert_eq!(
            (back.provider.as_str(), back.provider_name.as_str(), back.base_url.as_str(), back.brain_model.as_str()),
            ("openai-compatible", "DeepSeek", "https://api.deepseek.com", "deepseek-chat")
        );
        let mut s = back;
        s.apply_connection(true, "OpenRouter", mm_models::OPENROUTER_BASE, "google/gemma-4-26b-a4b-it");
        rt.save_settings(&s).unwrap();
        assert_eq!(rt.settings().provider, "openrouter");
        // Settings saved before this feature load with an empty provider name.
        assert_eq!(Settings::from_json(r#"{"provider":"openai-compatible"}"#).unwrap().provider_name, "");
    }

    #[test]
    fn cli_mode_names() {
        let mut s = Settings::default();
        s.apply_mode_name("visual").unwrap();
        assert_eq!((s.mode, s.practice), (Mode::Visual, false));
        s.apply_mode_name("Practice").unwrap();
        assert!(s.practice);
        assert!(s.apply_mode_name("stealth").is_err());
    }

    #[test]
    fn mode_names_parse() {
        assert_eq!(Mode::parse("Background"), Some(Mode::Background));
        assert_eq!(Mode::parse(" visual "), Some(Mode::Visual));
        assert_eq!(Mode::parse("practice"), None);
        assert_eq!(Mode::Visual.as_str(), "visual");
    }

    #[test]
    fn the_prompt_names_the_mode() {
        let note = |practice, mode| {
            prompt::system_prompt(&prompt::PromptParts {
                user_facts: &[],
                notes: &[],
                recipes: &[],
                skills: &[],
                custom_instructions: "",
                connector_names: &[],
                can_delegate: false,
                practice,
                mode,
                compact: false,
            })
        };
        assert!(note(false, Mode::Background).contains("Mode: Background"));
        assert!(note(false, Mode::Visual).contains("Mode: Visual"));
        let p = note(true, Mode::Background);
        assert!(p.contains("practice mode") && !p.contains("Mode: Background"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn practice_run_with_demo_brain() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.practice = true;
        s.provider = "demo".into();
        s.mouse_speed = "instant".into();
        s.confirm_seconds = 1;
        rt.save_settings(&s).unwrap();
        let events = Arc::new(Mutex::new(Vec::<Event>::new()));
        let ev = events.clone();
        let emit: Emit = Arc::new(move |e| ev.lock().unwrap().push(e));
        let chat = rt.store.create_chat("test").unwrap();
        let out = rt
            .run_task("click New Message, then type hello", Some(chat.id), emit)
            .await
            .unwrap();
        assert_eq!(out.status, RunStatus::Done, "{}", out.summary);
        let log = rt.practice_log();
        assert!(log.iter().any(|l| l == "press New Message"), "{log:?}");
        assert!(log.iter().any(|l| l == "type hello"), "{log:?}");
        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(e, Event::Cursor { .. })));
        assert!(evs.iter().any(|e| matches!(e, Event::Learned { .. })));
        // The run, the chat messages and a learned recipe are stored.
        assert_eq!(rt.store.list_runs(5).unwrap()[0].status, "done");
        assert_eq!(rt.store.messages(chat.id).unwrap().len(), 2);
        assert!(!rt.store.find_skills("click new message and type", 3).unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn send_waits_for_countdown_and_can_be_cancelled() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.practice = true;
        s.provider = "demo".into();
        s.mouse_speed = "instant".into();
        s.confirm_seconds = 5;
        rt.save_settings(&s).unwrap();
        let rt2 = rt.clone();
        let emit: Emit = Arc::new(move |e| {
            if let Event::Confirm { id, .. } = e {
                rt2.control(Control::Cancel { id });
            }
        });
        let out = rt.run_task("click New Message, then click Send", None, emit).await.unwrap();
        let log = rt.practice_log();
        assert!(log.iter().any(|l| l == "press New Message"));
        assert!(!log.iter().any(|l| l == "press Send"), "send must not run: {log:?}");
        assert!(matches!(out.status, RunStatus::Done | RunStatus::Answered | RunStatus::GaveUp));
    }

    /// Run "click New Message, then click Send" from `origin`; returns what each Confirm said.
    async fn send_run_confirms(origin: RunOrigin) -> (Vec<bool>, Arc<Runtime>, i64) {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.practice = true;
        s.provider = "demo".into();
        s.mouse_speed = "instant".into();
        s.confirm_seconds = 1;
        s.always_ask = false;
        rt.save_settings(&s).unwrap();
        let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
        let (rt2, seen2) = (rt.clone(), seen.clone());
        let emit: Emit = Arc::new(move |e| {
            if let Event::Confirm { id, needs_click, .. } = e {
                seen2.lock().unwrap().push(needs_click);
                // Hold the approval back past the 1 s countdown: a remote run must still be waiting.
                let rt3 = rt2.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1600));
                    rt3.control(Control::Approve { id });
                });
            }
        });
        let started = std::time::Instant::now();
        rt.run_task_from(origin, "click New Message, then click Send", None, emit, None).await.unwrap();
        let waited = started.elapsed();
        let run_id = rt.store.list_runs(1).unwrap()[0].id;
        if origin.needs_click() {
            assert!(waited >= std::time::Duration::from_millis(1500), "remote run must wait for approval, took {waited:?}");
        }
        let v = seen.lock().unwrap().clone();
        (v, rt, run_id)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn phone_run_waits_for_a_click_on_risky_steps_and_records_its_origin() {
        let (seen, rt, run_id) = send_run_confirms(RunOrigin::Phone).await;
        assert_eq!(seen, vec![true]);
        assert_eq!(rt.store.run_origin(run_id).unwrap(), "phone");
        assert!(rt.practice_log().iter().any(|l| l == "press Send"), "approved send runs");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn telegram_run_waits_for_a_click_on_risky_steps_and_records_its_origin() {
        let (seen, rt, run_id) = send_run_confirms(RunOrigin::Telegram).await;
        assert_eq!(seen, vec![true]);
        assert_eq!(rt.store.run_origin(run_id).unwrap(), "telegram");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_started_over_mcp_waits_for_a_click_too() {
        let (seen, rt, run_id) = send_run_confirms(RunOrigin::Mcp).await;
        assert_eq!(seen, vec![true]);
        assert_eq!(rt.store.run_origin(run_id).unwrap(), "mcp");
        assert!(RunOrigin::Mcp.needs_click() && !RunOrigin::Mcp.is_remote());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn local_run_keeps_the_countdown() {
        let (seen, rt, run_id) = send_run_confirms(RunOrigin::Local).await;
        assert_eq!(seen, vec![false]);
        assert_eq!(rt.store.run_origin(run_id).unwrap(), "local");
    }

    #[test]
    fn the_data_folder_belongs_to_the_person_on_both_systems() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let (empty, used) = (|_: &Path| false, |_: &Path| true);
        assert_eq!(data_dir_for(false, env(&[("HOME", "/Users/me")]), empty), Path::new("/Users/me/Library/Application Support/Marsmelo"));
        // A normal Windows PC has no HOME: never a shared folder like \\tmp.
        let win = data_dir_for(true, env(&[("APPDATA", "C:/Users/me/AppData/Roaming"), ("USERPROFILE", "C:/Users/me")]), empty);
        assert_eq!(win, Path::new("C:/Users/me/AppData/Roaming/Marsmelo"));
        assert_eq!(data_dir_for(true, env(&[("USERPROFILE", "C:/Users/me")]), empty), Path::new("C:/Users/me/AppData/Roaming/Marsmelo"));
        // HOME set by Git: ignored for a new install, kept when chats are already there.
        const GIT: &[(&str, &str)] = &[("HOME", "C:/Users/me"), ("APPDATA", "C:/Users/me/AppData/Roaming")];
        assert_eq!(data_dir_for(true, env(GIT), empty), Path::new("C:/Users/me/AppData/Roaming/Marsmelo"));
        assert_eq!(data_dir_for(true, env(GIT), used), Path::new("C:/Users/me/Library/Application Support/Marsmelo"));
    }

    #[test]
    fn remote_runs_only_see_connectors_when_allowed() {
        let mut s = Settings::default();
        assert!(tools::connectors_allowed(RunOrigin::Local, &s));
        assert!(tools::connectors_allowed(RunOrigin::Scheduled, &s));
        // Typed or spoken in the app itself.
        assert!(tools::connectors_allowed(RunOrigin::Webview, &s));
        assert!(!tools::connectors_allowed(RunOrigin::Mcp, &s));
        assert!(!tools::connectors_allowed(RunOrigin::Phone, &s));
        assert!(!tools::connectors_allowed(RunOrigin::Telegram, &s));
        s.remote_can_use_connectors = true;
        assert!(tools::connectors_allowed(RunOrigin::Phone, &s));
        assert!(tools::connectors_allowed(RunOrigin::Telegram, &s));
        s.practice = true;
        assert!(!tools::connectors_allowed(RunOrigin::Local, &s));
    }

    #[test]
    fn a_due_routine_is_claimed_once() {
        let rt = Runtime::open_in_memory().unwrap();
        let s = rt.store.add_schedule("r", "open Mail", "every 2h").unwrap();
        let next = s.next_run.unwrap();
        let later = chrono::Local::now() + chrono::Duration::hours(3);
        assert!(rt.store.claim_schedule(s.id, later, next).unwrap());
        assert!(!rt.store.claim_schedule(s.id, later, next).unwrap(), "second claim must fail");
    }

    #[test]
    fn raw_click_on_send_is_risky() {
        let d = PracticeDesktop::default();
        d.press(1).unwrap(); // open compose
        let v = d.snapshot().unwrap();
        let send = v.nodes.iter().find(|n| n.label.as_deref() == Some("Send")).unwrap();
        let (x, y) = send.frame.unwrap().center();
        let label = d.label_at(x, y);
        assert_eq!(label.as_deref(), Some("Send"));
        assert!(tools::risk("click_at", &serde_json::json!({"x": x, "y": y}), label.as_deref()).is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn subscribers_see_every_event_of_a_run() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.practice = true;
        s.provider = "demo".into();
        s.mouse_speed = "instant".into();
        rt.save_settings(&s).unwrap();
        let mut rx = rt.subscribe();
        let own = Arc::new(Mutex::new(0usize));
        let own2 = own.clone();
        let emit: Emit = Arc::new(move |_| *own2.lock().unwrap() += 1);
        rt.run_task("click New Message", None, emit).await.unwrap();
        let mut seen = Vec::new();
        while let Ok(e) = rx.try_recv() {
            seen.push(e);
        }
        // The starter's own emitter still gets everything, and so does the feed.
        assert_eq!(seen.len(), *own.lock().unwrap());
        assert!(matches!(seen.first(), Some(Event::RunStarted { .. })));
        assert!(matches!(seen.last(), Some(Event::Finished { .. })));
        assert!(seen.iter().any(|e| matches!(e, Event::Step { .. })));
    }

    #[test]
    fn old_settings_json_gets_remote_defaults() {
        let s: Settings = serde_json::from_str(r#"{"provider":"demo"}"#).unwrap();
        assert!(!s.remote_enabled && s.relay_embedded);
        assert!(!s.relay_lan, "the relay is on this Mac only unless the person opts in");
        assert_eq!(s.relay_url, "http://127.0.0.1:8787");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reservation_blocks_a_second_task_until_dropped() {
        let rt = Runtime::open_in_memory().unwrap();
        let slot = rt.try_reserve().unwrap();
        assert!(rt.is_running());
        assert!(rt.try_reserve().is_err(), "double start must be refused up front");
        let emit: Emit = Arc::new(|_| {});
        let err = rt.run_task("click a", None, emit).await.err().unwrap();
        assert!(err.to_string().contains("already working"), "{err}");
        assert!(rt.store.list_runs(5).unwrap().is_empty(), "a refused task leaves no run row");
        drop(slot);
        assert!(!rt.is_running());
        assert!(rt.try_reserve().is_ok());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_run_at_a_time() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.practice = true;
        s.provider = "demo".into();
        rt.save_settings(&s).unwrap();
        assert!(!rt.is_running());
        assert!(!rt.control(Control::Stop));
    }
}
