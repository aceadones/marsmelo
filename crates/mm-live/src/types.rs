//! Plain data shared by the adapters, the session driver and the app.

use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

/// Which service a session talks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Gemini Live with a direct Google AI key.
    Gemini,
    /// OpenAI Realtime with a direct OpenAI key.
    OpenAi,
    /// OpenRouter's realtime alpha endpoint (OpenAI Realtime events, many models).
    OpenRouter,
}

impl ProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::Gemini => "Gemini Live",
            ProviderKind::OpenAi => "OpenAI Realtime",
            ProviderKind::OpenRouter => "OpenRouter Realtime (alpha)",
        }
    }
    /// The host audio and screen frames are sent to (shown in the privacy log).
    pub fn host(self) -> &'static str {
        match self {
            ProviderKind::Gemini => "generativelanguage.googleapis.com",
            ProviderKind::OpenAi => "api.openai.com",
            ProviderKind::OpenRouter => "openrouter.ai",
        }
    }
}

/// One function the model may call. `parameters` is a JSON Schema object.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// What a session needs to start.
#[derive(Clone, Debug, Default)]
pub struct SessionConfig {
    pub system: String,
    pub tools: Vec<ToolDecl>,
    /// Model name; `None` means the adapter's default.
    pub model: Option<String>,
    /// A voice name the provider knows; `None` means the provider's default.
    pub voice: Option<String>,
}

/// Where to connect and how to authenticate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectInfo {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// A function call the model asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallReq {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// What a function call came to.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    pub ok: bool,
    pub text: String,
}

/// One server message after an adapter decoded it.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// The session is configured; audio and frames may flow.
    Ready,
    /// Spoken reply: 16-bit little-endian mono PCM at the adapter's output rate.
    Audio(Vec<u8>),
    /// Words the person said (as the service heard them).
    UserText(String),
    /// Words the model is saying.
    ModelText(String),
    /// The person started talking over the model: stop playback.
    Interrupted,
    /// The model finished its turn.
    TurnComplete,
    /// Function calls to run now.
    ToolCalls(Vec<ToolCallReq>),
    /// The service withdrew these calls (the person talked over them).
    ToolCancelled(Vec<String>),
    /// A token to continue this conversation after a reconnect.
    Resume(String),
    /// The service will hang up soon; reconnect.
    GoAway,
    /// Something went wrong. `fatal` ends the session instead of retrying.
    Error { message: String, fatal: bool },
}

/// Events for the UI (the app turns these into "live" events).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
    /// connecting | connected | reconnecting
    State { state: &'static str, detail: Option<String> },
    /// Mic level 0..1, about ten times a second.
    Level { rms: f32 },
    /// `who` is "you" or "marsmelo".
    Transcript { who: &'static str, text: String },
    /// The model started or stopped talking.
    Speaking { on: bool },
    /// The person talked over the model.
    Interrupted { local: bool },
    ToolStart { name: String },
    ToolDone { name: String, ok: bool },
    Error { message: String, fatal: bool },
    Muted { on: bool },
    Ended { reason: String },
}

/// What a session has sent so far (for the privacy log).
#[derive(Debug, Default)]
pub struct Stats {
    pub audio_bytes: std::sync::atomic::AtomicU64,
    pub frame_bytes: std::sync::atomic::AtomicU64,
    pub frames: std::sync::atomic::AtomicU64,
}

impl Stats {
    pub fn totals(&self) -> (u64, u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.audio_bytes.load(Relaxed), self.frame_bytes.load(Relaxed), self.frames.load(Relaxed))
    }
}

/// What the app can tell a running session.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Mute(bool),
    /// Typed text for the model ("also open the second tab").
    Text(String),
    /// Stop the model talking right now.
    Interrupt,
    End,
}

/// Timings and thresholds; tests shorten them.
#[derive(Clone, Debug)]
pub struct Options {
    /// Time between screen frames; `None` uses the adapter's own pace.
    pub frame_every: Option<Duration>,
    /// Send a silent audio chunk when nothing was sent for this long (keeps the socket alive).
    pub keepalive: Duration,
    /// Wait this long for the service to confirm the setup.
    pub setup_timeout: Duration,
    /// A message that cannot be handed over in this time means the connection is stuck.
    pub send_timeout: Duration,
    /// Ask the service for a sign of life this often. Once it has answered such a question, hearing
    /// nothing at all for three times as long means that the connection is gone (Wi-Fi off, laptop lid).
    pub ping_every: Duration,
    /// Pauses before reconnect attempts; when they run out the session ends.
    pub backoff: Vec<Duration>,
    /// Mic level (0..1 RMS) that counts as the person talking over the model.
    pub barge_rms: f32,
    /// Loud chunks in a row before that counts.
    pub barge_chunks: u32,
    /// Work silently: the model's voice is held back until its turn ends, and then played only
    /// when nothing was done on screen in that turn (an answer) or a step failed. Words said
    /// before a tool call ("Okay, let me open that") are dropped. See [`crate::quiet`].
    pub quiet: bool,
    /// Tools that only look or note something; using them does not count as doing something.
    pub observe: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            frame_every: None,
            keepalive: Duration::from_secs(20),
            setup_timeout: Duration::from_secs(15),
            send_timeout: Duration::from_secs(8),
            ping_every: Duration::from_secs(5),
            backoff: vec![Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8)],
            barge_rms: 0.10,
            barge_chunks: 3,
            quiet: false,
            observe: vec![],
        }
    }
}
