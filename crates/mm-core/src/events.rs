//! Events the agent sends to the UI, and controls the UI sends back.

use mm_ax::Rect;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    RunStarted { run_id: i64, chat_id: Option<i64>, task: String, brain: String, desktop: String },
    Status { text: String },
    Screen { app: String, window: Option<String>, elements: usize, ms: u64 },
    Thinking { round: u32 },
    BrainReply { ms: u64, first_token_ms: Option<u64>, steps: usize },
    Text { text: String },
    /// `pill` is the short cursor-pill text (28 characters at most).
    /// `progress` is (pass, passes) while a counted `repeat` loop runs: "Step 3 of 12".
    Step { index: u32, tool: String, label: String, pill: String, status: StepStatus, detail: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] progress: Option<(u32, u32)> },
    Cursor { x: f64, y: f64, phase: CursorPhase },
    Highlight { rect: Rect, label: String },
    /// `action` is a short verb for the countdown pill: "Sending".
    Confirm { id: u32, reason: String, seconds: u32, needs_click: bool, action: String },
    ConfirmResolved { id: u32, approved: bool },
    Say { text: String },
    /// `options` are ready-made answers shown as buttons; any other answer is fine too.
    AskUser {
        question: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        options: Vec<String>,
    },
    Paused { reason: String },
    Resumed,
    Remembered { kind: String, content: String, id: Option<i64> },
    Learned { skill: String },
    /// Memory was tidied while idle.
    Dreamed { merged: usize, deleted: usize, changes: Vec<String> },
    Delegate { agent: String, text: String },
    Usage { tokens_in: u64, tokens_out: u64, cost_usd: f64 },
    /// A shape for the overlay's drawing layer (see `draw::Shape`).
    Draw { shape: serde_json::Value },
    /// Remove one drawing by id, or all of them.
    DrawClear { id: Option<String> },
    /// Restyle the drawings on screen and the ones that come next.
    DrawStyle { scale: Option<f64>, color: Option<String> },
    /// This task is `show` (point at things, click nothing) or `do`.
    ModeIntent { intent: String, source: String },
    /// The 2-4 word task title for the Island (set by the model; the UI falls back to the first words).
    Title { text: String },
    /// Screen text tried to give orders and was read as content only.
    Ignored { reason: String },
    /// The speed dial moved ("faster"): deliberate | balanced | fast.
    Speed { speed: String },
    /// Marsmelo's own settings changed from a request ("make the pill red"): windows reload them.
    SettingsChanged,
    /// Show one of Marsmelo's own pages ("settings", "memory", ...).
    OpenPage { page: String },
    /// Daily budget notice: `level` is 50, 80 or 100 (percent of the cap). At 100 `paused` is true until "Continue anyway".
    Budget { level: u8, spent_usd: f64, cap_usd: f64, paused: bool, message: String },
    /// A step was stopped by the rules or a privacy switch, with the reason in plain words.
    Blocked { code: String, reason: String },
    /// Away mode skipped a step that needs someone watching and saved a question for later.
    Queued { question: String, reason: String },
    /// How fast the run started: ms from the first heard word (or the run start) to its first action.
    /// `early` is set when the early-start path fired.
    Timing { run_id: i64, time_to_first_action_ms: u64, early: bool },
    /// Something changed about a bot (a task running beside the person).
    Bot { bot: Box<crate::bots::Bot> },
    /// A watch started: Marsmelo re-reads `app` on this Mac until the rule (`says "Done"`) is met.
    WatchStarted { id: u32, app: String, rule: String },
    /// The rule was met. `line` is the one matched line of text (120 characters at most).
    WatchFired { id: u32, app: String, line: String },
    /// A watch ended: reason is fired, stopped or timeout.
    WatchStopped { id: u32, reason: String },
    Finished { run_id: i64, status: RunStatus, summary: String, steps: u32, cost_usd: f64, ms: u64 },
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Running,
    Ok,
    Failed,
    Skipped,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CursorPhase {
    Move,
    Click,
    Hide,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Done,
    Answered,
    Stopped,
    Failed,
    GaveUp,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Done => "done",
            RunStatus::Answered => "answered",
            RunStatus::Stopped => "stopped",
            RunStatus::Failed => "failed",
            RunStatus::GaveUp => "gave_up",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    Stop,
    Approve { id: u32 },
    Cancel { id: u32 },
    Answer { text: String },
    /// Extra instruction typed while the agent works ("actually use Gmail").
    Steer { text: String },
}
