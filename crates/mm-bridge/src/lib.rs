//! App bridges: typed, ready-made actions for Mail, Notes, Calendar, Reminders,
//! Music, Spotify, Finder, Safari, Chrome, System Events and Shortcuts, run
//! through `osascript` (AppleScript or JXA) or `shortcuts`.
//!
//! Safety rules:
//! * Scripts are built only from fixed templates. Every piece of user or model
//!   text goes through [`escape`] (one function per language); nothing is
//!   formatted into a script raw.
//! * `do shell script` is never used with text from the caller.
//! * Each action declares a [`Risk`]; `Confirm` actions go through the agent's
//!   countdown before they run.
//! * Planning ([`plan`]) is pure, so tests check script text without running
//!   anything; running goes through the [`Runner`] trait, which tests mock.

pub mod actions;
pub mod catalogue;
pub mod escape;
pub mod runner;

use serde_json::Value;
use std::fmt;

/// Words that make a button, link or menu item need a pause before it is pressed. One list for
/// the agent's press/click checks and the menu_click bridge, so they cannot drift apart.
pub const RISKY_WORDS: &[&str] = &[
    "send", "delete", "remove", "erase", "trash", "buy", "purchase", "pay", "checkout", "check out", "order",
    "post", "publish", "tweet", "submit", "transfer", "confirm", "sign out", "log out", "unsubscribe",
    "empty", "format", "uninstall", "reply all", "forward", "share", "book", "subscribe", "accept",
    "wire", "withdraw", "authorize", "approve", "grant",
    "shut down", "restart", "log off", "discard", "overwrite",
    // The Trash is called Bin on a Mac set to British, Indian or Australian English.
    "move to bin",
];

pub use catalogue::{catalogue, prompt_section};
pub use runner::{OsaRunner, Runner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    Safe,
    Confirm,
}

/// What to execute. Never a shell string: arguments are passed as argv.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invocation {
    AppleScript(String),
    Jxa(String),
    Shortcuts { args: Vec<String>, input: Option<String> },
}

impl Invocation {
    /// The program and its argv.
    pub fn command(&self) -> (&'static str, Vec<String>) {
        match self {
            Invocation::AppleScript(s) => ("osascript", vec!["-l".into(), "AppleScript".into(), "-e".into(), s.clone()]),
            Invocation::Jxa(s) => ("osascript", vec!["-l".into(), "JavaScript".into(), "-e".into(), s.clone()]),
            Invocation::Shortcuts { args, .. } => ("shortcuts", args.clone()),
        }
    }
    /// Script text (empty for Shortcuts), for tests and logs.
    pub fn source(&self) -> &str {
        match self {
            Invocation::AppleScript(s) | Invocation::Jxa(s) => s,
            Invocation::Shortcuts { .. } => "",
        }
    }
}

/// Everything the agent needs to know about one bridge call before running it.
#[derive(Clone, Debug)]
pub struct Plan {
    pub app: &'static str,
    pub action: String,
    pub risk: Risk,
    /// Reason shown in the countdown, starting "This will <verb>: ..." (set when risk is Confirm).
    pub confirm_reason: Option<String>,
    /// Human sentence for the step list and Island.
    pub describe: String,
    /// Short pill text (28 characters at most).
    pub pill: String,
    pub invocation: Invocation,
    /// The window or screen probably changed (the agent should look again).
    pub changes_ui: bool,
    pub timeout_secs: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    /// Bring the app to the front. Off in Background mode.
    pub activate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeError {
    /// Stable machine code: bad_args, unknown_app, unknown_action, automation_denied,
    /// app_not_running, not_found, js_disabled, timeout, cancelled, script_error, spawn_failed.
    pub code: &'static str,
    pub message: String,
}

impl BridgeError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        BridgeError { code, message: message.into() }
    }
    pub fn bad_args(message: impl Into<String>) -> Self {
        Self::new("bad_args", message)
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BridgeError {}

/// Plan a bridge call. Pure: builds the script, runs nothing.
pub fn plan(app: &str, action: &str, args: &Value, opts: Opts) -> Result<Plan, BridgeError> {
    actions::plan(app, action, args, opts)
}

/// Plan and run. `cancelled` is polled so Stop works while a script runs.
pub fn execute(
    runner: &dyn Runner,
    app: &str,
    action: &str,
    args: &Value,
    opts: Opts,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(Plan, String), BridgeError> {
    let p = plan(app, action, args, opts)?;
    let out = runner.run(&p.invocation, p.timeout_secs, cancelled).map_err(|e| with_app(e, p.app))?;
    Ok((p, out))
}

fn with_app(mut e: BridgeError, app: &str) -> BridgeError {
    if e.code == "automation_denied" {
        e.message = format!(
            "macOS has not allowed Marsmelo to control {app}. Open System Settings > Privacy & Security > Automation and switch {app} on under Marsmelo, then try again. Until then, do it by clicking instead."
        );
    }
    e
}

/// The countdown reason for a `bridge` tool call's arguments, if it needs one.
pub fn confirm_reason(args: &Value) -> Option<String> {
    let app = args["app"].as_str()?;
    let action = args["action"].as_str()?;
    plan(app, action, &args["args"], Opts::default()).ok().and_then(|p| p.confirm_reason)
}

/// Step-list text for a `bridge` tool call.
pub fn describe(args: &Value) -> String {
    let app = args["app"].as_str().unwrap_or("?");
    let action = args["action"].as_str().unwrap_or("?");
    match plan(app, action, &args["args"], Opts::default()) {
        Ok(p) => p.describe,
        Err(_) => format!("{app} {action}"),
    }
}

/// Short pill text for a `bridge` tool call.
pub fn pill(args: &Value) -> String {
    let app = args["app"].as_str().unwrap_or("");
    let action = args["action"].as_str().unwrap_or("");
    match plan(app, action, &args["args"], Opts::default()) {
        Ok(p) => p.pill,
        Err(_) => "Using an app".into(),
    }
}
