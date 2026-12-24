//! Watch mode: "tell me when it's done".
//!
//! The person points Marsmelo at an app window and a rule. Every couple of seconds Marsmelo
//! re-reads that window's visible text through Accessibility, on this Mac, and speaks up
//! once when the rule is met. There are no model calls and no screenshots; the text lives
//! in memory only, is never written to disk or logged, and only the one matched line
//! (at most [`LINE_MAX`] characters) leaves this module.
//!
//! Shape: target + condition + tracker + outcome.
//!
//! * [`WatchTarget`]: which app (and, optionally, which window title).
//! * [`WatchCondition`]: `Changes`, `Settles`, `Contains`, `Reaches`.
//! * [`WatchTracker::feed`]: pure. Give it the time and the text, get `Some(outcome)` once.
//! * [`parse_phrase`]: the plain spoken forms ("tell me when Safari says Done").
//! * [`Runtime::start_watch`] and friends: the polling tasks, the three-watch limit, the
//!   hard stop, events, and the optional follow-up task.
//!
//! Noise rule (kept simple on purpose): clock-like tokens (`10:41`, `3:05:22 PM`) are removed
//! before comparing text for `Changes` and `Settles` and before extracting numbers, so a
//! ticking clock never counts as activity. Other changing numbers do count.

use crate::agent::Emit;
use crate::events::Event;
use crate::{RunOrigin, Runtime};
use anyhow::{Result, anyhow, bail};
use mm_input::system::RunningApp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest line a watch ever shows or sends anywhere.
pub const LINE_MAX: usize = 120;
/// Watches that may run at once.
pub const MAX_WATCHES: usize = 3;
/// Poll every 2 seconds at first, then every 5 after 10 minutes, and stop after 6 hours.
pub const POLL_FAST: Duration = Duration::from_secs(2);
pub const POLL_SLOW: Duration = Duration::from_secs(5);
pub const SLOW_AFTER: Duration = Duration::from_secs(10 * 60);
pub const MAX_RUNTIME: Duration = Duration::from_secs(6 * 3600);
pub const DEFAULT_QUIET_SECS: u64 = 10;
const MAX_THEN: usize = 500;

// ------------------------------------------------------------------ types

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchTarget {
    /// App name or bundle id. Empty means "the app in front right now" (resolved at start).
    pub app: String,
    #[serde(default)]
    pub window_title: Option<String>,
}

fn default_quiet() -> u64 {
    DEFAULT_QUIET_SECS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WatchCondition {
    /// Any change in the visible text (clock-like text is ignored).
    Changes,
    /// The text changed at least once and then stayed the same for `quiet_secs`.
    Settles {
        #[serde(default = "default_quiet")]
        quiet_secs: u64,
    },
    /// The text contains this (case-insensitive).
    Contains { text: String },
    /// A number on screen crosses `value`, rising or falling.
    Reaches { value: f64 },
}

impl WatchCondition {
    /// Check and tidy the condition before a watch starts.
    pub fn validated(self) -> Result<WatchCondition> {
        Ok(match self {
            WatchCondition::Contains { text } => {
                let t = text.trim();
                if t.is_empty() {
                    bail!("Tell me which words to wait for.");
                }
                WatchCondition::Contains { text: t.chars().take(200).collect() }
            }
            WatchCondition::Reaches { value } => {
                if !value.is_finite() {
                    bail!("That number is not usable.");
                }
                WatchCondition::Reaches { value }
            }
            WatchCondition::Settles { quiet_secs } => WatchCondition::Settles { quiet_secs: quiet_secs.clamp(2, 3600) },
            c => c,
        })
    }

    /// The rule in plain words, after the app name: `says "Done"`, `reaches 100`.
    pub fn describe(&self) -> String {
        match self {
            WatchCondition::Changes => "changes".into(),
            WatchCondition::Settles { quiet_secs } => format!("stops changing for {quiet_secs} s"),
            WatchCondition::Contains { text } => format!("says \"{}\"", clip_line(text, 40)),
            WatchCondition::Reaches { value } => format!("reaches {}", fmt_num(*value)),
        }
    }
}

/// What a watch found. The string is a short human line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchOutcome {
    Changed(String),
    Settled(String),
    Matched(String),
    Reached(String),
}

impl WatchOutcome {
    pub fn line(&self) -> &str {
        match self {
            WatchOutcome::Changed(l) | WatchOutcome::Settled(l) | WatchOutcome::Matched(l) | WatchOutcome::Reached(l) => l,
        }
    }
}

/// A watch the person asked for, before it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchRequest {
    pub target: WatchTarget,
    pub condition: WatchCondition,
    /// A task to run through the normal agent path once the rule is met.
    pub then_task: Option<String>,
}

impl WatchRequest {
    pub fn summary(&self) -> String {
        let app = if self.target.app.is_empty() { "the front app" } else { &self.target.app };
        format!("{app} until it {}", self.condition.describe())
    }
}

/// One active watch, as the UI lists it. Never holds window text.
#[derive(Clone, Debug, Serialize)]
pub struct WatchInfo {
    pub id: u32,
    pub app: String,
    pub window_title: Option<String>,
    pub rule: String,
    pub then_task: Option<String>,
    /// "watching" or "hidden" (minimised, closed or the screen is locked; it keeps going).
    pub state: String,
    pub running_secs: u64,
}

// ------------------------------------------------------------------ text helpers

/// Cut to `n` characters on one line, ending in an ellipsis when cut.
pub fn clip_line(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        while t.ends_with(' ') {
            t.pop();
        }
        t.push('…');
        t
    }
}

/// 100 -> "100", 87.5 -> "87.5".
pub fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

/// Remove clock-like tokens: `h:mm`, `h:mm:ss`, each with an optional AM/PM.
pub fn strip_clock(line: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    let n = c.len();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < n {
        if c[i].is_ascii_digit() && (i == 0 || !(c[i - 1].is_alphanumeric() || c[i - 1] == ':' || c[i - 1] == '.')) {
            let mut j = i;
            while j < n && c[j].is_ascii_digit() && j - i < 2 {
                j += 1;
            }
            let two = |k: usize| k + 2 < n && c[k + 1].is_ascii_digit() && c[k + 2].is_ascii_digit();
            if j < n && c[j] == ':' && two(j) {
                let mut e = j + 3;
                if e < n && c[e] == ':' && two(e) {
                    e += 3;
                }
                if e >= n || !c[e].is_ascii_digit() {
                    // optional AM / PM
                    let mut k = e;
                    while k < n && c[k] == ' ' {
                        k += 1;
                    }
                    if k + 1 < n && matches!(c[k].to_ascii_lowercase(), 'a' | 'p') && c[k + 1].eq_ignore_ascii_case(&'m') && (k + 2 >= n || !c[k + 2].is_alphanumeric()) {
                        e = k + 2;
                    }
                    i = e;
                    continue;
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// Visible text as comparable lines: clock-like tokens gone, whitespace collapsed, blanks dropped.
fn norm_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| strip_clock(l).split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

/// Parse a whole string as one number: `87`, `-5`, `1,204.5`, `1.204,5`, `3,5`.
pub fn parse_number_str(s: &str) -> Option<f64> {
    let s = s.trim();
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s),
    };
    if body.is_empty() || !body.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') || !body.starts_with(|c: char| c.is_ascii_digit()) || !body.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let dots = body.matches('.').count();
    let commas = body.matches(',').count();
    let after_last = |ch: char| body.rsplit(ch).next().map_or(0, str::len);
    let cleaned: String = if dots > 0 && commas > 0 {
        // Both: the one that comes last is the decimal mark.
        let (dec, thou) = if body.rfind('.') > body.rfind(',') { ('.', ',') } else { (',', '.') };
        if body.matches(dec).count() > 1 {
            return None;
        }
        body.replace(thou, "").replace(dec, ".")
    } else if commas > 0 {
        if commas > 1 || after_last(',') == 3 { body.replace(',', "") } else { body.replace(',', ".") }
    } else if dots > 1 {
        // 1.204.567 is thousands; 1.2.3 is a version number, not a number.
        let groups: Vec<&str> = body.split('.').collect();
        if groups[1..].iter().all(|g| g.len() == 3) { body.replace('.', "") } else { return None }
    } else {
        body.to_string()
    };
    let v: f64 = cleaned.parse().ok()?;
    Some(if neg { -v } else { v })
}

#[derive(Debug, PartialEq)]
struct NumTok {
    value: f64,
    start: usize,
    end: usize,
}

/// Numbers in one line (char indices). `87%` is 87, `3/10` is 3 (its numerator), dates and
/// versions are skipped, and digits glued to letters (`mp4`, `x264`) are not numbers.
fn scan_numbers(line: &str) -> Vec<NumTok> {
    let c: Vec<char> = line.chars().collect();
    let n = c.len();
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let neg = c[i] == '-' && i + 1 < n && c[i + 1].is_ascii_digit() && (i == 0 || !c[i - 1].is_alphanumeric());
        if !(c[i].is_ascii_digit() || neg) {
            i += 1;
            continue;
        }
        let start = i;
        if neg {
            i += 1;
        }
        while i < n && (c[i].is_ascii_digit() || ((c[i] == '.' || c[i] == ',') && i + 1 < n && c[i + 1].is_ascii_digit())) {
            i += 1;
        }
        if start > 0 && (c[start - 1].is_alphabetic() || c[start - 1] == '/') {
            continue;
        }
        let raw: String = c[start..i].iter().collect();
        let Some(value) = parse_number_str(&raw) else { continue };
        let mut end = i;
        if i + 1 < n && c[i] == '/' && c[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < n && c[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < n && c[j] == '/' && c[j + 1].is_ascii_digit() {
                // a/b/c is a date: no numbers from it.
                while j + 1 < n && c[j] == '/' && c[j + 1].is_ascii_digit() {
                    j += 1;
                    while j < n && c[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                i = j;
                continue;
            }
            end = j;
            i = j;
        }
        out.push(NumTok { value, start, end });
    }
    out
}

/// Every number in the text with a key that stays the same while its value changes: the line with
/// its numbers masked as `#`, which occurrence of that line it is, and which number in the line.
fn extract_numbers(text: &str) -> Vec<(String, f64, String)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for raw in text.lines() {
        let line = strip_clock(raw);
        let line = line.trim();
        let toks = scan_numbers(line);
        if toks.is_empty() {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut ctx = String::new();
        let mut at = 0;
        for t in &toks {
            ctx.extend(&chars[at..t.start]);
            ctx.push('#');
            at = t.end;
        }
        ctx.extend(&chars[at..]);
        let ctx: String = ctx.split_whitespace().collect::<Vec<_>>().join(" ");
        let nth = seen.entry(ctx.clone()).or_insert(0);
        let occ = *nth;
        *nth += 1;
        for (ord, t) in toks.iter().enumerate() {
            out.push((format!("{ctx}\u{1}{occ}\u{1}{ord}"), t.value, line.to_string()));
            if out.len() >= 600 {
                return out;
            }
        }
    }
    out
}

/// Numbers in the text, in reading order (for tests and the phrase parser).
pub fn numbers_in(text: &str) -> Vec<f64> {
    text.lines().flat_map(|l| scan_numbers(&strip_clock(l)).into_iter().map(|t| t.value)).collect()
}

// ------------------------------------------------------------------ the tracker

/// Decides, from successive reads of a window's text, when the rule is met. Pure: it never
/// reads the clock or the Mac, so it is tested with injected `Instant`s.
#[derive(Debug)]
pub struct WatchTracker {
    cond: WatchCondition,
    fired: bool,
    base: Option<Vec<String>>,
    last_change: Option<Instant>,
    changed: bool,
    nums: Option<HashMap<String, f64>>,
}

impl WatchTracker {
    pub fn new(cond: WatchCondition) -> Self {
        WatchTracker { cond, fired: false, base: None, last_change: None, changed: false, nums: None }
    }

    pub fn condition(&self) -> &WatchCondition {
        &self.cond
    }

    pub fn has_fired(&self) -> bool {
        self.fired
    }

    /// One read of the window. Returns the outcome once, the first time the rule is met; every
    /// later call returns `None`. Empty text counts as "could not read it" and is skipped.
    pub fn feed(&mut self, now: Instant, text: &str) -> Option<WatchOutcome> {
        if self.fired || text.trim().is_empty() {
            return None;
        }
        let out = match self.cond.clone() {
            WatchCondition::Contains { text: needle } => self.feed_contains(&needle, text),
            WatchCondition::Changes => self.feed_changes(now, text),
            WatchCondition::Settles { quiet_secs } => self.feed_settles(now, text, quiet_secs),
            WatchCondition::Reaches { value } => self.feed_reaches(text, value),
        };
        if out.is_some() {
            self.fired = true;
        }
        out
    }

    fn feed_contains(&mut self, needle: &str, text: &str) -> Option<WatchOutcome> {
        let n = needle.trim().to_lowercase();
        if n.is_empty() {
            return None;
        }
        // Match on the whole text so a phrase split over a line break still counts, but show one line.
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let flat_l = flat.to_lowercase();
        let n_flat = n.split_whitespace().collect::<Vec<_>>().join(" ");
        if !flat_l.contains(&n_flat) {
            return None;
        }
        let line = text
            .lines()
            .find(|l| l.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").contains(&n_flat))
            .map(str::to_string)
            .unwrap_or_else(|| needle.to_string());
        Some(WatchOutcome::Matched(clip_line(&line, LINE_MAX)))
    }

    /// Update the baseline; true when the (noise-free) text differs from the last one. Also
    /// returns the first line that is new, to show.
    fn observe(&mut self, now: Instant, text: &str) -> (bool, Option<String>) {
        let cur = norm_lines(text);
        let Some(base) = self.base.take() else {
            self.base = Some(cur);
            self.last_change = Some(now);
            return (false, None);
        };
        if base == cur {
            self.base = Some(base);
            return (false, None);
        }
        let new_line = cur.iter().find(|l| !base.contains(l)).cloned();
        self.base = Some(cur);
        self.last_change = Some(now);
        self.changed = true;
        (true, new_line)
    }

    fn feed_changes(&mut self, now: Instant, text: &str) -> Option<WatchOutcome> {
        match self.observe(now, text) {
            (true, line) => Some(WatchOutcome::Changed(match line {
                Some(l) => format!("Changed: {}", clip_line(&l, LINE_MAX - 9)),
                None => "Changed".into(),
            })),
            _ => None,
        }
    }

    fn feed_settles(&mut self, now: Instant, text: &str, quiet_secs: u64) -> Option<WatchOutcome> {
        let (moved, _) = self.observe(now, text);
        if moved || !self.changed {
            return None;
        }
        let since = now.saturating_duration_since(self.last_change?);
        (since >= Duration::from_secs(quiet_secs)).then(|| WatchOutcome::Settled(format!("Stopped changing for {quiet_secs} s")))
    }

    fn feed_reaches(&mut self, text: &str, target: f64) -> Option<WatchOutcome> {
        let cur = extract_numbers(text);
        let prev = self.nums.take();
        let mut hit: Option<&(String, f64, String)> = None;
        for item in &cur {
            let (key, v, _) = item;
            let crossed = match prev.as_ref().and_then(|p| p.get(key)) {
                Some(p) => (*p < target && *v >= target) || (*p > target && *v <= target) || (*v == target && *p != target),
                None => *v == target,
            };
            if crossed {
                hit = Some(item);
                break;
            }
        }
        let out = hit.map(|(_, _, line)| WatchOutcome::Reached(clip_line(&format!("Reached {}: {line}", fmt_num(target)), LINE_MAX)));
        self.nums = Some(cur.into_iter().map(|(k, v, _)| (k, v)).collect());
        out
    }
}

// ------------------------------------------------------------------ plain spoken forms

/// What a spoken or typed request means for Watch.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchPhrase {
    Start(WatchRequest),
    /// "stop watching": end every watch.
    StopAll,
}

const LEADS: &[&str] = &["tell me when ", "tell me once ", "let me know when ", "let me know once ", "ping me when ", "ping me once ", "notify me when ", "alert me when "];
const FILLERS: &[&str] = &["hey marsmelo ", "marsmelo ", "please ", "ok ", "okay ", "can you ", "could you ", "would you "];
const SAYS: &[&str] = &[" says ", " say ", " shows ", " show ", " displays ", " display ", " contains ", " contain "];
const GENERIC: &[&str] = &[
    "it", "this", "that", "page", "window", "screen", "tab", "app", "progress", "progress bar", "download", "build", "install", "installation", "upload", "export", "render",
    "counter", "number", "value", "bar", "percentage", "they", "everything", "things", "thing", "result", "output", "status", "message", "text",
];

fn trim_quotes(s: &str) -> &str {
    let s = s.trim();
    let pairs = [('"', '"'), ('“', '”'), ('\'', '\''), ('‘', '’'), ('`', '`')];
    for (a, b) in pairs {
        if s.chars().count() >= 2 && s.starts_with(a) && s.ends_with(b) {
            return s[a.len_utf8()..s.len() - b.len_utf8()].trim();
        }
    }
    s
}

/// "Safari", "the Safari window", "it", "the download in Safari" to an app name (empty = front app).
/// `None` when the subject is not a plain app name.
fn app_from_subject(subject: &str) -> Option<String> {
    let mut s = subject.trim().trim_matches(|c: char| c == ',' || c == '.').trim().to_string();
    let low = s.to_lowercase();
    // "<thing> in Safari" / "<thing> on Safari"
    for sep in [" in ", " on "] {
        if let Some(i) = low.rfind(sep) {
            let app = s[i + sep.len()..].trim().to_string();
            let before = low[..i].trim().to_string();
            let before = strip_determiner(&before);
            if !app.is_empty() && app.split_whitespace().count() <= 3 && (GENERIC.contains(&before.as_str()) || before.split_whitespace().count() <= 2) {
                s = app;
                break;
            }
        }
    }
    let mut low = s.to_lowercase();
    for suffix in [" app", " window", " page", " tab"] {
        if low.ends_with(suffix) && low.len() > suffix.len() + 1 {
            s.truncate(s.len() - suffix.len());
            low = s.to_lowercase();
        }
    }
    let low = strip_determiner(&low);
    if low.is_empty() || GENERIC.contains(&low.as_str()) {
        return Some(String::new());
    }
    if low.split_whitespace().count() > 3 || low.chars().any(|c| matches!(c, ',' | ';' | '?' | '!')) {
        return None;
    }
    // Keep the original spelling, without the determiner.
    let orig = s.trim();
    let drop = orig.len() - orig.trim_start_matches(|c: char| c.is_alphabetic()).len();
    let first = orig[..drop].to_lowercase();
    Some(if matches!(first.as_str(), "the" | "my" | "this" | "that" | "our") { orig[drop..].trim().to_string() } else { orig.to_string() })
}

fn strip_determiner(s: &str) -> String {
    let s = s.trim();
    for d in ["the ", "my ", "this ", "that ", "our ", "a "] {
        if let Some(r) = s.strip_prefix(d) {
            return r.trim().to_string();
        }
    }
    s.to_string()
}

/// Parse "for 30 seconds" / "for 2 minutes" at the end of a settle phrase.
fn split_quiet(s: &str) -> (String, Option<u64>) {
    let low = s.to_lowercase();
    if let Some(i) = low.rfind(" for ") {
        let tail: Vec<&str> = low[i + 5..].split_whitespace().collect();
        if let [n, unit] = tail.as_slice()
            && let Ok(n) = n.parse::<u64>()
        {
            let mult = match *unit {
                "s" | "sec" | "secs" | "second" | "seconds" => Some(1),
                "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
                _ => None,
            };
            if let Some(m) = mult {
                return (s[..i].to_string(), Some(n * m));
            }
        }
    }
    (s.to_string(), None)
}

/// Recognise the plain forms of a watch request. Anything not clearly one of these returns
/// `None` and goes to the model, which has the `watch` tool.
///
/// * `tell me when <app> says <text>` (also `shows`, `displays`; `… says <text> in <App>`)
/// * `tell me when it stops changing [for 30 seconds]`
/// * `tell me when it changes`
/// * `tell me when it reaches 50` (also `hits`, `gets to`)
/// * any of those followed by `then <task>`
/// * `stop watching`
pub fn parse_phrase(text: &str) -> Option<WatchPhrase> {
    let t = text.trim().trim_end_matches(['.', '!', '?']).trim();
    if t.is_empty() || t.chars().count() > 240 {
        return None;
    }
    let mut rest = t;
    // `to_ascii_lowercase` keeps byte offsets, so the same index works on both strings.
    let strip = |s: &str, prefixes: &[&str]| -> Option<usize> {
        let l = s.to_ascii_lowercase();
        prefixes.iter().find(|p| l.starts_with(**p)).map(|p| p.len())
    };
    while let Some(n) = strip(rest, FILLERS) {
        rest = rest[n..].trim_start();
    }
    let low_all = rest.to_ascii_lowercase();
    let stop_words = ["stop watching", "cancel the watch", "cancel watch", "stop the watch", "stop all watches", "cancel all watches", "stop watching everything", "stop the watches"];
    if stop_words.contains(&low_all.as_str()) {
        return Some(WatchPhrase::StopAll);
    }
    let n = strip(rest, LEADS)?;
    let mut body = rest[n..].trim();
    // a dangling "then" (nothing after it) is just dropped
    if body.to_ascii_lowercase().ends_with(" then") {
        body = body[..body.len() - 5].trim();
    }

    // "... then <task>"
    let mut then_task = None;
    let low = body.to_ascii_lowercase();
    for sep in [" and then ", ", then ", " then "] {
        if let Some(i) = low.find(sep) {
            let task = body[i + sep.len()..].trim();
            if !task.is_empty() {
                then_task = Some(clip_line(task, MAX_THEN));
            }
            body = body[..i].trim();
            break;
        }
    }
    let low = body.to_ascii_lowercase();
    let req = |app: String, condition: WatchCondition| {
        Some(WatchPhrase::Start(WatchRequest { target: WatchTarget { app, window_title: None }, condition, then_task: then_task.clone() }))
    };

    // reaches
    for verb in [" reaches ", " reach ", " hits ", " hit ", " gets to ", " get to ", " is at ", " passes ", " crosses ", " goes to "] {
        if let Some(i) = low.find(verb) {
            let app = app_from_subject(&body[..i])?;
            let num = body[i + verb.len()..].trim();
            let num = num.trim_end_matches('%').trim();
            let num = num.strip_suffix("percent").or_else(|| num.strip_suffix("per cent")).unwrap_or(num).trim();
            let value = parse_number_str(num)?;
            return req(app, WatchCondition::Reaches { value });
        }
    }
    // stops changing
    for end in [" stops changing", " stop changing", " has stopped changing", " is done changing", " finishes changing", " stops updating", " settles down", " settles", " stops moving"] {
        let (core, quiet) = split_quiet(body);
        let core_l = core.to_ascii_lowercase();
        if core_l.ends_with(end) {
            let app = app_from_subject(&core[..core.len() - end.len()])?;
            return req(app, WatchCondition::Settles { quiet_secs: quiet.unwrap_or(DEFAULT_QUIET_SECS).clamp(2, 3600) });
        }
    }
    // changes
    for end in [" changes at all", " changes", " has changed", " changed", " updates", " is updated", " gets updated"] {
        if low.ends_with(end) {
            let app = app_from_subject(&body[..body.len() - end.len()])?;
            return req(app, WatchCondition::Changes);
        }
    }
    // says
    for verb in SAYS {
        if let Some(i) = low.find(verb) {
            let mut app = app_from_subject(&body[..i])?;
            let mut needle = trim_quotes(&body[i + verb.len()..]).to_string();
            for lead in ["the word ", "the words ", "the text ", "the message ", "word ", "text "] {
                if needle.to_ascii_lowercase().starts_with(lead) {
                    needle = needle[lead.len()..].trim().to_string();
                    break;
                }
            }
            // "... says Done in Safari": a trailing " in <Capitalised app>" names the app.
            if app.is_empty()
                && let Some(j) = needle.to_ascii_lowercase().rfind(" in ")
            {
                let tail = needle[j + 4..].trim();
                let words: Vec<&str> = tail.split_whitespace().collect();
                if !words.is_empty() && words.len() <= 2 && words.iter().all(|w| w.starts_with(|c: char| c.is_uppercase())) {
                    app = tail.to_string();
                    needle = needle[..j].trim().to_string();
                }
            }
            let needle = trim_quotes(&needle).to_string();
            if needle.is_empty() {
                return None;
            }
            return req(app, WatchCondition::Contains { text: needle });
        }
    }
    None
}

/// Build a request from the `watch` tool's arguments (or the UI's form).
pub fn request_from_args(args: &Value) -> Result<WatchRequest> {
    let s = |k: &str| args[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    let until = s("until").unwrap_or_default().to_lowercase().replace([' ', '-'], "_");
    let condition = match until.as_str() {
        "changes" | "change" | "changed" => WatchCondition::Changes,
        "settles" | "settle" | "stops_changing" | "stop_changing" | "idle" => WatchCondition::Settles { quiet_secs: args["quiet_seconds"].as_u64().unwrap_or(DEFAULT_QUIET_SECS) },
        "contains" | "says" | "shows" | "text" => WatchCondition::Contains { text: s("text").ok_or_else(|| anyhow!("watch: `contains` needs `text`."))? },
        "reaches" | "reach" | "hits" | "number" => {
            let v = args["number"].as_f64().or_else(|| s("number").and_then(|n| parse_number_str(&n))).ok_or_else(|| anyhow!("watch: `reaches` needs `number`."))?;
            WatchCondition::Reaches { value: v }
        }
        other => bail!("watch: `until` must be changes, settles, contains or reaches (got \"{other}\")."),
    };
    Ok(WatchRequest {
        target: WatchTarget { app: s("app").unwrap_or_default(), window_title: s("window") },
        condition: condition.validated()?,
        then_task: s("then").map(|t| clip_line(&t, MAX_THEN)),
    })
}

// ------------------------------------------------------------------ reading the window

/// What one look at the target gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    Text(String),
    /// Nothing to read right now: minimised, no window, app closed, or the screen is locked.
    Hidden(String),
}

/// The Mac side of a watch, behind a trait so the polling is tested without a Mac.
pub trait WatchReader: Send + Sync {
    fn apps(&self) -> Vec<RunningApp>;
    fn front_app(&self) -> Option<String>;
    fn read(&self, pid: i32, window_title: Option<&str>) -> ReadOutcome;
    fn locked(&self) -> bool;
}

/// The real thing: Accessibility on this Mac.
pub struct MacReader;

impl WatchReader for MacReader {
    fn apps(&self) -> Vec<RunningApp> {
        mm_input::system::running_apps()
    }
    fn front_app(&self) -> Option<String> {
        crate::desktop::front_app_name()
    }
    fn read(&self, pid: i32, window_title: Option<&str>) -> ReadOutcome {
        match mm_ax::window_text(pid, window_title) {
            Ok(mm_ax::WindowRead::Text { text, .. }) => ReadOutcome::Text(text),
            Ok(mm_ax::WindowRead::Minimised) => ReadOutcome::Hidden("minimised".into()),
            Ok(mm_ax::WindowRead::NoWindow) => ReadOutcome::Hidden("no window".into()),
            Err(e) => ReadOutcome::Hidden(format!("{e}")),
        }
    }
    fn locked(&self) -> bool {
        crate::away::screen_locked()
    }
}

/// Find the running app a name refers to: exact name or bundle id, then a prefix, then a part.
pub fn pick_app<'a>(apps: &'a [RunningApp], want: &str) -> Option<&'a RunningApp> {
    let w = want.trim().to_lowercase();
    if w.is_empty() {
        return None;
    }
    let name = |a: &RunningApp| a.name.to_lowercase();
    apps.iter()
        .find(|a| name(a) == w || a.bundle_id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(&w)))
        .or_else(|| if w.chars().count() >= 3 { apps.iter().find(|a| name(a).starts_with(&w)) } else { None })
        .or_else(|| if w.chars().count() >= 3 { apps.iter().find(|a| name(a).contains(&w)) } else { None })
}

// ------------------------------------------------------------------ the polling tasks

#[derive(Clone, Copy, Debug)]
pub struct WatchTiming {
    pub fast: Duration,
    pub slow: Duration,
    pub slow_after: Duration,
    pub max: Duration,
}

impl Default for WatchTiming {
    fn default() -> Self {
        WatchTiming { fast: POLL_FAST, slow: POLL_SLOW, slow_after: SLOW_AFTER, max: MAX_RUNTIME }
    }
}

struct Entry {
    id: u32,
    app: String,
    window_title: Option<String>,
    cond: WatchCondition,
    then_task: Option<String>,
    started: Instant,
    stop: Arc<AtomicBool>,
    wake: Arc<tokio::sync::Notify>,
    hidden: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct WatchSet {
    next: u32,
    items: Vec<Entry>,
    emit: Option<Emit>,
    reader: Option<Arc<dyn WatchReader>>,
    timing: Option<WatchTiming>,
}

impl WatchSet {
    fn take(&mut self, id: u32) -> Option<Entry> {
        let i = self.items.iter().position(|e| e.id == id)?;
        Some(self.items.remove(i))
    }
}

impl Runtime {
    /// Where watch events go besides `subscribe()`: the app's own emitter (notifications, Island).
    pub fn set_watch_emit(&self, emit: Emit) {
        self.watches.lock().unwrap().emit = Some(emit);
    }

    #[doc(hidden)]
    pub fn set_watch_reader_for_test(&self, r: Arc<dyn WatchReader>, timing: WatchTiming) {
        let mut w = self.watches.lock().unwrap();
        w.reader = Some(r);
        w.timing = Some(timing);
    }

    fn watch_reader(&self) -> Arc<dyn WatchReader> {
        self.watches.lock().unwrap().reader.clone().unwrap_or_else(|| Arc::new(MacReader))
    }

    fn emit_watch(&self, e: Event) {
        let _ = self.events.send(e.clone());
        let f = self.watches.lock().unwrap().emit.clone();
        if let Some(f) = f {
            f(e);
        }
    }

    /// Names of the apps that can be watched (running, with a Dock icon).
    pub fn watchable_apps(&self) -> Vec<String> {
        let mut names: Vec<String> = self.watch_reader().apps().into_iter().map(|a| a.name).collect();
        names.dedup();
        names
    }

    pub fn watch_list(&self) -> Vec<WatchInfo> {
        self.watches
            .lock()
            .unwrap()
            .items
            .iter()
            .map(|e| WatchInfo {
                id: e.id,
                app: e.app.clone(),
                window_title: e.window_title.clone(),
                rule: e.cond.describe(),
                then_task: e.then_task.clone(),
                state: if e.hidden.load(Ordering::Relaxed) { "hidden" } else { "watching" }.into(),
                running_secs: e.started.elapsed().as_secs(),
            })
            .collect()
    }

    /// Stop one watch. False when there is no such watch (already fired or stopped).
    pub fn watch_stop(&self, id: u32) -> bool {
        let e = self.watches.lock().unwrap().take(id);
        match e {
            Some(e) => {
                e.stop.store(true, Ordering::SeqCst);
                e.wake.notify_one();
                self.emit_watch(Event::WatchStopped { id, reason: "stopped".into() });
                true
            }
            None => false,
        }
    }

    pub fn watch_stop_all(&self) -> usize {
        let ids: Vec<u32> = self.watches.lock().unwrap().items.iter().map(|e| e.id).collect();
        ids.into_iter().filter(|id| self.watch_stop(*id)).count()
    }

    /// Resolve the app of a request against what is running (without starting anything).
    /// `Err` carries a sentence for the person.
    pub fn resolve_watch_app(&self, target: &WatchTarget) -> Result<RunningApp> {
        let reader = self.watch_reader();
        let apps = reader.apps();
        let want = if target.app.trim().is_empty() {
            reader.front_app().ok_or_else(|| anyhow!("Tell me which app to watch: I can't tell which one is in front."))?
        } else {
            target.app.trim().to_string()
        };
        pick_app(&apps, &want).cloned().ok_or_else(|| anyhow!("I can't see {want} running. Open it first, then ask me again."))
    }

    /// Start a watch. Checks the limit, the app rules and (for runs that began on the phone or
    /// Telegram) whether a follow-up task is allowed, then polls in the background. No model is
    /// ever called by a watch itself.
    pub async fn start_watch(self: &Arc<Self>, req: WatchRequest, origin: RunOrigin) -> Result<WatchInfo> {
        let settings = self.settings();
        let condition = req.condition.clone().validated()?;
        let then_task = req.then_task.clone().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        if then_task.is_some() && origin.from_outside() && !settings.remote_can_use_connectors {
            bail!("A watch started from your phone can't run a follow-up task unless \"phone can use connectors\" is on in Settings. I can still tell you when it happens.");
        }
        let rt = self.clone();
        let target = req.target.clone();
        let app = tokio::task::spawn_blocking(move || rt.resolve_watch_app(&target)).await.map_err(|e| anyhow!("{e}"))??;
        // The rules say where Marsmelo may work; an app set to Never is not read either.
        let rules = self.app_rules();
        let proc = crate::rules::ProcInfo { name: app.name.clone(), pid: Some(app.pid), bundle_id: app.bundle_id.clone(), window: None };
        if let Some(r) = crate::rules::strictest(&rules, Some(&proc), None)
            && r.level == crate::rules::Level::Never
        {
            bail!("Your rules say Marsmelo never works in {}. You can change this under Apps.", app.name);
        }
        let window_title = req.target.window_title.clone().map(|w| w.trim().to_string()).filter(|w| !w.is_empty());
        let (id, stop, wake, hidden, reader, timing) = {
            let mut w = self.watches.lock().unwrap();
            if w.items.len() >= MAX_WATCHES {
                bail!("You already have {MAX_WATCHES} watches running. Stop one first.");
            }
            if w.items.iter().any(|e| e.app.eq_ignore_ascii_case(&app.name) && e.cond == condition && e.window_title == window_title) {
                bail!("Already watching {} for that.", app.name);
            }
            w.next += 1;
            let id = w.next;
            let (stop, wake, hidden) = (Arc::new(AtomicBool::new(false)), Arc::new(tokio::sync::Notify::new()), Arc::new(AtomicBool::new(false)));
            w.items.push(Entry {
                id,
                app: app.name.clone(),
                window_title: window_title.clone(),
                cond: condition.clone(),
                then_task: then_task.clone(),
                started: Instant::now(),
                stop: stop.clone(),
                wake: wake.clone(),
                hidden: hidden.clone(),
            });
            (id, stop, wake, hidden, w.reader.clone().unwrap_or_else(|| Arc::new(MacReader)), w.timing.unwrap_or_default())
        };
        let info = WatchInfo {
            id,
            app: app.name.clone(),
            window_title: window_title.clone(),
            rule: condition.describe(),
            then_task: then_task.clone(),
            state: "watching".into(),
            running_secs: 0,
        };
        self.emit_watch(Event::WatchStarted { id, app: app.name.clone(), rule: condition.describe() });
        self.spawn_watch_loop(id, app.name.clone(), window_title, condition, origin, stop, wake, hidden, reader, timing);
        Ok(info)
    }

    /// A plain function (not async) so the follow-up task, which can itself start a watch, does not
    /// make the compiler chase an endless chain of futures.
    #[allow(clippy::too_many_arguments)]
    fn spawn_watch_loop(
        self: &Arc<Self>,
        id: u32,
        app: String,
        window_title: Option<String>,
        condition: WatchCondition,
        origin: RunOrigin,
        stop: Arc<AtomicBool>,
        wake: Arc<tokio::sync::Notify>,
        hidden: Arc<AtomicBool>,
        reader: Arc<dyn WatchReader>,
        timing: WatchTiming,
    ) {
        let rt = self.clone();
        tokio::spawn(async move {
            rt.watch_loop(id, app, window_title, condition, origin, stop, wake, hidden, reader, timing).await;
        });
    }

    #[allow(clippy::too_many_arguments)]
    async fn watch_loop(
        self: Arc<Self>,
        id: u32,
        app: String,
        window_title: Option<String>,
        condition: WatchCondition,
        origin: RunOrigin,
        stop: Arc<AtomicBool>,
        wake: Arc<tokio::sync::Notify>,
        hidden: Arc<AtomicBool>,
        reader: Arc<dyn WatchReader>,
        timing: WatchTiming,
    ) {
        let mut tracker = WatchTracker::new(condition);
        let started = Instant::now();
        let mut polls: u64 = 0;
        let mut locked = false;
        let (reason, outcome): (&str, Option<WatchOutcome>) = loop {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let elapsed = started.elapsed();
            if elapsed >= timing.max {
                break ("timeout", None);
            }
            let (r, a, w) = (reader.clone(), app.clone(), window_title.clone());
            let check_lock = polls.is_multiple_of(5);
            let was_locked = locked;
            let (is_locked, read) = tokio::task::spawn_blocking(move || {
                // Asking the system costs a process; once every five reads (10 s) is plenty.
                let lock = if check_lock { r.locked() } else { was_locked };
                if lock {
                    return (lock, ReadOutcome::Hidden("screen locked".into()));
                }
                let pid = r.apps().into_iter().find(|x| x.name.eq_ignore_ascii_case(&a)).map(|x| x.pid);
                (lock, match pid {
                    Some(p) => r.read(p, w.as_deref()),
                    None => ReadOutcome::Hidden("not running".into()),
                })
            })
            .await
            .unwrap_or((false, ReadOutcome::Hidden("read failed".into())));
            locked = is_locked;
            polls += 1;
            match read {
                ReadOutcome::Text(text) if !locked => {
                    hidden.store(false, Ordering::Relaxed);
                    if let Some(o) = tracker.feed(Instant::now(), &text) {
                        break ("fired", Some(o));
                    }
                }
                _ => hidden.store(true, Ordering::Relaxed),
            }
            let every = if elapsed >= timing.slow_after { timing.slow } else { timing.fast };
            tokio::select! {
                _ = tokio::time::sleep(every) => {}
                _ = wake.notified() => {}
            }
        };
        // Whoever takes the entry out announces the end; if the person already stopped it, say nothing.
        let entry = {
            let mut w = self.watches.lock().unwrap();
            w.take(id)
        };
        let Some(entry) = entry else { return };
        if let Some(o) = outcome {
            self.emit_watch(Event::WatchFired { id, app: app.clone(), line: clip_line(o.line(), LINE_MAX) });
        }
        self.emit_watch(Event::WatchStopped { id, reason: reason.into() });
        if let (Some(task), "fired") = (entry.then_task, reason) {
            self.run_follow_up(&app, task, origin).await;
        }
    }

    /// The task that follows a watch runs through the normal agent path, so the rules gate and
    /// the confirm countdown apply. It waits (up to two minutes) for a free run slot.
    async fn run_follow_up(self: &Arc<Self>, app: &str, task: String, origin: RunOrigin) {
        if origin.from_outside() && !self.settings().remote_can_use_connectors {
            self.emit_watch(Event::Blocked { code: "watch_remote".into(), reason: "The follow-up for your watch was not run: tasks that start from the phone need \"phone can use connectors\" switched on.".into() });
            return;
        }
        for _ in 0..120 {
            if let Ok(slot) = self.try_reserve() {
                let emit: Emit = self.watches.lock().unwrap().emit.clone().unwrap_or_else(|| Arc::new(|_| {}));
                let chat = self.resolve_chat(None, &task).ok();
                let _ = self.run_reserved_from(origin, slot, &task, chat, emit, None).await;
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        self.emit_watch(Event::Blocked { code: "watch_busy".into(), reason: format!("Marsmelo stayed busy, so the follow-up for the {app} watch did not run.") });
    }

    /// Would this request be a plain watch command? Parses it and checks that the app is running,
    /// so a phrase about something else falls through to the model instead of failing here.
    pub async fn plan_watch(self: &Arc<Self>, text: &str) -> Option<WatchPhrase> {
        let phrase = parse_phrase(text)?;
        if let WatchPhrase::Start(req) = &phrase {
            let rt = self.clone();
            let target = req.target.clone();
            let ok = tokio::task::spawn_blocking(move || rt.resolve_watch_app(&target).is_ok()).await.unwrap_or(false);
            if !ok {
                return None;
            }
        }
        Some(phrase)
    }

    /// Run a plain watch command as a tiny run: events, stored run, chat messages. No model.
    pub(crate) async fn run_watch_command(
        self: &Arc<Self>,
        reservation: crate::Reservation,
        phrase: WatchPhrase,
        origin: RunOrigin,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
    ) -> Result<crate::agent::Outcome> {
        use crate::events::RunStatus;
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _ = self.store.set_run_origin(run_id, origin.as_str());
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        let practice = self.settings().practice;
        let (status, summary) = match phrase {
            WatchPhrase::StopAll => {
                let n = self.watch_stop_all();
                (RunStatus::Done, if n == 0 { "Nothing was being watched.".to_string() } else { format!("Stopped {n} watch{}.", if n == 1 { "" } else { "es" }) })
            }
            WatchPhrase::Start(req) if practice => (RunStatus::Done, format!("Practice mode: would watch {}. Nothing was started.", req.summary())),
            WatchPhrase::Start(req) => match self.start_watch(req, origin).await {
                Ok(i) => (RunStatus::Done, format!("Watching {} until it {}. I'll tell you when it happens.", i.app, i.rule)),
                Err(e) => (RunStatus::Failed, e.to_string()),
            },
        };
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": status, "steps": 0, "cost_usd": 0.0, "ms": 0, "instant": "watch"});
            let _ = self.store.add_message(c, "assistant", &summary, Some(&meta));
        }
        let _ = self.store.finish_run(run_id, status.as_str(), &summary, 0, 0.0, 0, 0);
        emit(Event::Finished { run_id, status, summary: summary.clone(), steps: 0, cost_usd: 0.0, ms: 0 });
        Ok(crate::agent::Outcome { status, summary, steps: 0, usage: Default::default() })
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }
    fn at(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }
    fn tracker(c: WatchCondition) -> WatchTracker {
        WatchTracker::new(c)
    }

    // ---- numbers

    #[test]
    fn number_formats() {
        assert_eq!(parse_number_str("87"), Some(87.0));
        assert_eq!(parse_number_str("-5"), Some(-5.0));
        assert_eq!(parse_number_str("1,204.5"), Some(1204.5));
        assert_eq!(parse_number_str("1.204,5"), Some(1204.5));
        assert_eq!(parse_number_str("1,204"), Some(1204.0));
        assert_eq!(parse_number_str("3,5"), Some(3.5));
        assert_eq!(parse_number_str("1,204,567"), Some(1_204_567.0));
        assert_eq!(parse_number_str("1.204.567"), Some(1_204_567.0));
        assert_eq!(parse_number_str("1.2.3"), None);
        assert_eq!(parse_number_str("abc"), None);
        assert_eq!(parse_number_str(""), None);
        assert_eq!(parse_number_str("12."), None);
    }

    #[test]
    fn numbers_in_text() {
        assert_eq!(numbers_in("Downloading 87% of the file"), vec![87.0]);
        assert_eq!(numbers_in("Step 3/10"), vec![3.0]);
        assert_eq!(numbers_in("Total 1,204.5 MB"), vec![1204.5]);
        assert_eq!(numbers_in("Temp -5 degrees"), vec![-5.0]);
        assert_eq!(numbers_in("no digits here"), Vec::<f64>::new());
        // glued to letters, dates, versions and clocks are not numbers
        assert_eq!(numbers_in("encoded as mp4 x264"), Vec::<f64>::new());
        assert_eq!(numbers_in("on 17/12/2026"), Vec::<f64>::new());
        assert_eq!(numbers_in("version 1.2.3"), Vec::<f64>::new());
        assert_eq!(numbers_in("it is 10:41 PM now, 5 left"), vec![5.0]);
    }

    #[test]
    fn clock_tokens_are_stripped() {
        assert_eq!(strip_clock("Updated 10:41"), "Updated ");
        assert_eq!(strip_clock("at 3:05:22 PM ok").trim(), "at  ok".trim());
        assert_eq!(strip_clock("12:30pm"), "");
        assert_eq!(strip_clock("v1:2:3 x"), "v1:2:3 x");
        assert_eq!(strip_clock("ratio 3:1"), "ratio 3:1");
    }

    // ---- contains

    #[test]
    fn contains_is_case_insensitive_and_shows_one_line() {
        let mut t = tracker(WatchCondition::Contains { text: "done".into() });
        let n = t0();
        assert_eq!(t.feed(n, "Downloading file.zip\n87%"), None);
        let out = t.feed(at(n, 2), "file.zip\nDOWNLOAD DONE  \nOpen").unwrap();
        assert_eq!(out, WatchOutcome::Matched("DOWNLOAD DONE".into()));
    }

    #[test]
    fn contains_matches_across_a_line_break_and_may_fire_on_the_first_read() {
        let mut t = tracker(WatchCondition::Contains { text: "build succeeded".into() });
        assert!(matches!(t.feed(t0(), "Build\nsucceeded"), Some(WatchOutcome::Matched(_))));
    }

    #[test]
    fn contains_fires_once_only() {
        let mut t = tracker(WatchCondition::Contains { text: "ok".into() });
        let n = t0();
        assert!(t.feed(n, "ok").is_some());
        assert!(t.has_fired());
        assert_eq!(t.feed(at(n, 2), "ok"), None);
    }

    #[test]
    fn contains_long_line_is_clipped_to_120() {
        let mut t = tracker(WatchCondition::Contains { text: "done".into() });
        let long = format!("done {}", "x".repeat(400));
        let out = t.feed(t0(), &long).unwrap();
        assert!(out.line().chars().count() <= LINE_MAX, "{}", out.line().chars().count());
        assert!(out.line().ends_with('…'));
    }

    #[test]
    fn empty_text_and_empty_needle_never_fire() {
        let mut t = tracker(WatchCondition::Contains { text: "done".into() });
        assert_eq!(t.feed(t0(), ""), None);
        assert_eq!(t.feed(t0(), "  \n \n"), None);
        let mut e = tracker(WatchCondition::Contains { text: "  ".into() });
        assert_eq!(e.feed(t0(), "anything at all"), None);
        // an unreadable (empty) read does not disturb a change baseline
        let mut c = tracker(WatchCondition::Changes);
        let n = t0();
        assert_eq!(c.feed(n, "same"), None);
        assert_eq!(c.feed(at(n, 2), ""), None);
        assert_eq!(c.feed(at(n, 4), "same"), None);
        assert!(c.feed(at(n, 6), "different").is_some());
    }

    // ---- changes

    #[test]
    fn changes_ignores_the_first_read_and_whitespace_and_the_clock() {
        let mut t = tracker(WatchCondition::Changes);
        let n = t0();
        assert_eq!(t.feed(n, "Inbox  (3)\nUpdated 10:41"), None);
        assert_eq!(t.feed(at(n, 2), "Inbox (3)\nUpdated 10:42"), None, "clock tick is noise");
        assert_eq!(t.feed(at(n, 4), "Inbox (3)\n\nUpdated 10:43 AM"), None, "blank lines and AM/PM are noise");
        let out = t.feed(at(n, 6), "Inbox (4)\nUpdated 10:44").unwrap();
        assert_eq!(out, WatchOutcome::Changed("Changed: Inbox (4)".into()));
    }

    #[test]
    fn changes_when_a_line_only_goes_away() {
        let mut t = tracker(WatchCondition::Changes);
        let n = t0();
        t.feed(n, "a\nb");
        assert_eq!(t.feed(at(n, 2), "a"), Some(WatchOutcome::Changed("Changed".into())));
    }

    // ---- settles

    #[test]
    fn settles_needs_a_change_first_then_quiet() {
        let mut t = tracker(WatchCondition::Settles { quiet_secs: 10 });
        let n = t0();
        // static from the start: never fires (nothing was changing)
        for s in (0..60).step_by(2) {
            assert_eq!(t.feed(at(n, s), "idle"), None);
        }
        // now it changes
        assert_eq!(t.feed(at(n, 62), "building 1"), None);
        assert_eq!(t.feed(at(n, 64), "building 2"), None);
        assert_eq!(t.feed(at(n, 66), "building 2"), None);
        assert_eq!(t.feed(at(n, 72), "building 2"), None, "8 s quiet is not enough");
        let out = t.feed(at(n, 74), "building 2").unwrap();
        assert_eq!(out, WatchOutcome::Settled("Stopped changing for 10 s".into()));
        assert_eq!(t.feed(at(n, 90), "building 2"), None, "once only");
    }

    #[test]
    fn settles_timer_restarts_on_every_change_and_ignores_the_clock() {
        let mut t = tracker(WatchCondition::Settles { quiet_secs: 6 });
        let n = t0();
        t.feed(n, "log a\n10:00");
        assert_eq!(t.feed(at(n, 2), "log b\n10:00"), None);
        assert_eq!(t.feed(at(n, 6), "log b\n10:01"), None, "clock only: still quiet but 4 s");
        assert_eq!(t.feed(at(n, 7), "log c\n10:01"), None, "changed again");
        assert_eq!(t.feed(at(n, 12), "log c\n10:02"), None, "5 s");
        assert!(t.feed(at(n, 13), "log c\n10:02").is_some(), "6 s since the last real change");
    }

    #[test]
    fn settles_clamps_quiet_time() {
        assert_eq!(WatchCondition::Settles { quiet_secs: 0 }.validated().unwrap(), WatchCondition::Settles { quiet_secs: 2 });
        assert_eq!(WatchCondition::Settles { quiet_secs: 99999 }.validated().unwrap(), WatchCondition::Settles { quiet_secs: 3600 });
    }

    // ---- reaches

    #[test]
    fn reaches_rising() {
        let mut t = tracker(WatchCondition::Reaches { value: 100.0 });
        let n = t0();
        assert_eq!(t.feed(n, "Downloading 87%"), None);
        assert_eq!(t.feed(at(n, 2), "Downloading 99%"), None);
        let out = t.feed(at(n, 4), "Downloading 100%").unwrap();
        assert_eq!(out, WatchOutcome::Reached("Reached 100: Downloading 100%".into()));
    }

    #[test]
    fn reaches_crosses_without_landing_exactly() {
        let mut t = tracker(WatchCondition::Reaches { value: 100.0 });
        let n = t0();
        t.feed(n, "Copied 90 files");
        assert!(matches!(t.feed(at(n, 2), "Copied 120 files"), Some(WatchOutcome::Reached(_))));
    }

    #[test]
    fn reaches_falling() {
        let mut t = tracker(WatchCondition::Reaches { value: 0.0 });
        let n = t0();
        assert_eq!(t.feed(n, "Time left: 12"), None);
        assert_eq!(t.feed(at(n, 2), "Time left: 3"), None);
        assert!(matches!(t.feed(at(n, 4), "Time left: 0"), Some(WatchOutcome::Reached(_))));
        let mut d = tracker(WatchCondition::Reaches { value: 50.0 });
        d.feed(n, "Battery 80%");
        assert!(d.feed(at(n, 2), "Battery 44%").is_some(), "falling past 50 counts");
    }

    #[test]
    fn reaches_needs_a_crossing_not_just_being_beyond() {
        let mut t = tracker(WatchCondition::Reaches { value: 50.0 });
        let n = t0();
        assert_eq!(t.feed(n, "Level 80%"), None);
        assert_eq!(t.feed(at(n, 2), "Level 85%"), None);
        assert_eq!(t.feed(at(n, 4), "Level 90%"), None);
    }

    #[test]
    fn reaches_fraction_uses_the_numerator_and_unrelated_numbers_do_not_confuse_it() {
        let mut t = tracker(WatchCondition::Reaches { value: 10.0 });
        let n = t0();
        assert_eq!(t.feed(n, "Item 3/10\nOpened 2 windows\nv1.2.3"), None);
        assert_eq!(t.feed(at(n, 2), "Item 7/10\nOpened 2 windows"), None);
        assert!(t.feed(at(n, 4), "Item 10/10\nOpened 2 windows").is_some());
    }

    #[test]
    fn reaches_handles_thousands_and_decimals() {
        let mut t = tracker(WatchCondition::Reaches { value: 1204.5 });
        let n = t0();
        t.feed(n, "Total 1,000.25 MB");
        assert!(t.feed(at(n, 2), "Total 1,204.5 MB").is_some());
    }

    #[test]
    fn reaches_already_at_the_target_on_the_first_read_fires() {
        let mut t = tracker(WatchCondition::Reaches { value: 100.0 });
        assert!(t.feed(t0(), "Progress 100%").is_some());
        let mut u = tracker(WatchCondition::Reaches { value: 100.0 });
        assert_eq!(u.feed(t0(), "Progress 150%"), None, "no start side to cross from");
    }

    #[test]
    fn reaches_with_no_numbers_is_quiet() {
        let mut t = tracker(WatchCondition::Reaches { value: 5.0 });
        assert_eq!(t.feed(t0(), "Hello world"), None);
        assert_eq!(t.feed(t0(), ""), None);
    }

    #[test]
    fn reaches_tells_rows_with_the_same_text_apart() {
        let mut t = tracker(WatchCondition::Reaches { value: 100.0 });
        let n = t0();
        t.feed(n, "Uploading 40%\nUploading 99%");
        assert!(t.feed(at(n, 2), "Uploading 45%\nUploading 100%").is_some());
    }

    // ---- validation

    #[test]
    fn conditions_are_validated() {
        assert!(WatchCondition::Contains { text: "  ".into() }.validated().is_err());
        assert!(WatchCondition::Reaches { value: f64::NAN }.validated().is_err());
        assert_eq!(WatchCondition::Contains { text: " Done ".into() }.validated().unwrap(), WatchCondition::Contains { text: "Done".into() });
    }

    #[test]
    fn condition_json_from_the_ui() {
        let c: WatchCondition = serde_json::from_str(r#"{"kind":"contains","text":"Done"}"#).unwrap();
        assert_eq!(c, WatchCondition::Contains { text: "Done".into() });
        let c: WatchCondition = serde_json::from_str(r#"{"kind":"settles"}"#).unwrap();
        assert_eq!(c, WatchCondition::Settles { quiet_secs: 10 });
        let c: WatchCondition = serde_json::from_str(r#"{"kind":"reaches","value":87.5}"#).unwrap();
        assert_eq!(c.describe(), "reaches 87.5");
        assert!(serde_json::from_str::<WatchCondition>(r#"{"kind":"nope"}"#).is_err());
        assert_eq!(WatchCondition::Changes.describe(), "changes");
        assert_eq!(WatchCondition::Contains { text: "Done".into() }.describe(), "says \"Done\"");
    }

    // ---- phrases

    fn start(text: &str) -> WatchRequest {
        match parse_phrase(text) {
            Some(WatchPhrase::Start(r)) => r,
            other => panic!("{text:?} -> {other:?}"),
        }
    }

    #[test]
    fn phrase_says() {
        let r = start("tell me when Safari says Done");
        assert_eq!(r.target.app, "Safari");
        assert_eq!(r.condition, WatchCondition::Contains { text: "Done".into() });
        assert_eq!(r.then_task, None);
        let r = start("Tell me when the Safari window shows \"Download complete\".");
        assert_eq!((r.target.app.as_str(), r.condition), ("Safari", WatchCondition::Contains { text: "Download complete".into() }));
        let r = start("let me know when Xcode displays Build Succeeded");
        assert_eq!(r.target.app, "Xcode");
        let r = start("ping me when it says finished");
        assert_eq!((r.target.app.as_str(), r.condition), ("", WatchCondition::Contains { text: "finished".into() }));
        let r = start("tell me when it says Done in Safari");
        assert_eq!((r.target.app.as_str(), r.condition), ("Safari", WatchCondition::Contains { text: "Done".into() }));
        let r = start("please tell me when the download in Safari says Done");
        assert_eq!(r.target.app, "Safari");
    }

    #[test]
    fn phrase_settles_and_changes() {
        let r = start("tell me when it stops changing");
        assert_eq!((r.target.app.as_str(), r.condition), ("", WatchCondition::Settles { quiet_secs: 10 }));
        let r = start("ping me when this page stops changing");
        assert_eq!((r.target.app.as_str(), r.condition), ("", WatchCondition::Settles { quiet_secs: 10 }));
        let r = start("tell me when Terminal stops changing for 30 seconds");
        assert_eq!((r.target.app.as_str(), r.condition), ("Terminal", WatchCondition::Settles { quiet_secs: 30 }));
        let r = start("tell me when Slack stops changing for 2 minutes");
        assert_eq!(r.condition, WatchCondition::Settles { quiet_secs: 120 });
        let r = start("tell me when Mail changes");
        assert_eq!((r.target.app.as_str(), r.condition), ("Mail", WatchCondition::Changes));
        let r = start("let me know when it updates");
        assert_eq!(r.condition, WatchCondition::Changes);
    }

    #[test]
    fn phrase_reaches() {
        let r = start("let me know when the progress hits 100");
        assert_eq!((r.target.app.as_str(), r.condition), ("", WatchCondition::Reaches { value: 100.0 }));
        let r = start("tell me when it reaches 50%");
        assert_eq!(r.condition, WatchCondition::Reaches { value: 50.0 });
        let r = start("tell me when Transmit gets to 1,204.5");
        assert_eq!((r.target.app.as_str(), r.condition), ("Transmit", WatchCondition::Reaches { value: 1204.5 }));
        let r = start("tell me when it reaches 80 percent");
        assert_eq!(r.condition, WatchCondition::Reaches { value: 80.0 });
    }

    #[test]
    fn phrase_then_task() {
        let r = start("tell me when Safari says Done and then open Mail");
        assert_eq!(r.condition, WatchCondition::Contains { text: "Done".into() });
        assert_eq!(r.then_task.as_deref(), Some("open Mail"));
        let r = start("tell me when it stops changing, then play my liked songs");
        assert_eq!(r.then_task.as_deref(), Some("play my liked songs"));
        assert_eq!(start("tell me when it changes then").then_task, None);
    }

    #[test]
    fn phrase_stop() {
        assert_eq!(parse_phrase("stop watching"), Some(WatchPhrase::StopAll));
        assert_eq!(parse_phrase("Please cancel all watches."), Some(WatchPhrase::StopAll));
    }

    #[test]
    fn phrase_leaves_everything_else_to_the_model() {
        for t in [
            "tell me when the build finishes",
            "tell me a joke",
            "tell me when",
            "tell me when it reaches",
            "tell me when it reaches the top",
            "tell me when it says",
            "what does Safari say",
            "watch the download in Safari and tell me when it says Done",
            "",
        ] {
            assert_eq!(parse_phrase(t), None, "{t:?}");
        }
    }

    #[test]
    fn phrase_rejects_subjects_that_are_not_apps() {
        assert_eq!(parse_phrase("tell me when my package from the post office says delivered"), None);
    }

    // ---- args and apps

    #[test]
    fn tool_args() {
        let r = request_from_args(&serde_json::json!({"app": "Safari", "until": "contains", "text": "Done", "then": "open Mail"})).unwrap();
        assert_eq!(r.target.app, "Safari");
        assert_eq!(r.condition, WatchCondition::Contains { text: "Done".into() });
        assert_eq!(r.then_task.as_deref(), Some("open Mail"));
        let r = request_from_args(&serde_json::json!({"until": "reaches", "number": 100})).unwrap();
        assert_eq!((r.target.app.as_str(), r.condition), ("", WatchCondition::Reaches { value: 100.0 }));
        let r = request_from_args(&serde_json::json!({"until": "reaches", "number": "1,204"})).unwrap();
        assert_eq!(r.condition, WatchCondition::Reaches { value: 1204.0 });
        let r = request_from_args(&serde_json::json!({"until": "settles", "quiet_seconds": 30})).unwrap();
        assert_eq!(r.condition, WatchCondition::Settles { quiet_secs: 30 });
        assert!(request_from_args(&serde_json::json!({"until": "contains"})).is_err());
        assert!(request_from_args(&serde_json::json!({"until": "reaches"})).is_err());
        assert!(request_from_args(&serde_json::json!({"until": "sometime"})).is_err());
        assert!(request_from_args(&serde_json::json!({})).is_err());
    }

    fn app(name: &str, bundle: &str, pid: i32) -> RunningApp {
        RunningApp { name: name.into(), bundle_id: Some(bundle.into()), pid }
    }

    #[test]
    fn app_matching() {
        let apps = [app("Safari", "com.apple.Safari", 1), app("Google Chrome", "com.google.Chrome", 2), app("Xcode", "com.apple.dt.Xcode", 3)];
        assert_eq!(pick_app(&apps, "safari").unwrap().pid, 1);
        assert_eq!(pick_app(&apps, "com.google.chrome").unwrap().pid, 2);
        assert_eq!(pick_app(&apps, "Chrome").unwrap().pid, 2);
        assert_eq!(pick_app(&apps, "goog").unwrap().pid, 2);
        assert!(pick_app(&apps, "").is_none());
        assert!(pick_app(&apps, "Photoshop").is_none());
        assert!(pick_app(&apps, "x").is_none());
    }

    // ---- the polling tasks (a scripted reader, tiny intervals)

    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct Script {
        frames: Mutex<VecDeque<ReadOutcome>>,
        last: Mutex<ReadOutcome>,
        reads: Mutex<usize>,
        apps: Vec<RunningApp>,
        locked: bool,
    }

    impl Script {
        fn new(frames: Vec<ReadOutcome>) -> Arc<Script> {
            Arc::new(Script {
                frames: Mutex::new(frames.into()),
                last: Mutex::new(ReadOutcome::Hidden("empty".into())),
                reads: Mutex::new(0),
                apps: vec![app("Safari", "com.apple.Safari", 11), app("Terminal", "com.apple.Terminal", 12)],
                locked: false,
            })
        }
        fn text(s: &str) -> ReadOutcome {
            ReadOutcome::Text(s.into())
        }
    }

    impl WatchReader for Script {
        fn apps(&self) -> Vec<RunningApp> {
            self.apps.clone()
        }
        fn front_app(&self) -> Option<String> {
            Some("Safari".into())
        }
        fn read(&self, _pid: i32, _w: Option<&str>) -> ReadOutcome {
            *self.reads.lock().unwrap() += 1;
            let next = self.frames.lock().unwrap().pop_front();
            let mut last = self.last.lock().unwrap();
            if let Some(n) = next {
                *last = n;
            }
            last.clone()
        }
        fn locked(&self) -> bool {
            self.locked
        }
    }

    fn fast() -> WatchTiming {
        WatchTiming { fast: Duration::from_millis(5), slow: Duration::from_millis(5), slow_after: Duration::from_secs(3600), max: Duration::from_secs(3600) }
    }

    fn rt_with(script: Arc<Script>, timing: WatchTiming) -> Arc<Runtime> {
        let rt = Runtime::open_in_memory().unwrap();
        rt.set_watch_reader_for_test(script, timing);
        rt
    }

    fn contains(app: &str, text: &str, then: Option<&str>) -> WatchRequest {
        WatchRequest { target: WatchTarget { app: app.into(), window_title: None }, condition: WatchCondition::Contains { text: text.into() }, then_task: then.map(String::from) }
    }

    async fn next(rx: &mut tokio::sync::broadcast::Receiver<Event>, pick: impl Fn(&Event) -> bool) -> Event {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let e = rx.recv().await.unwrap();
                if pick(&e) {
                    return e;
                }
            }
        })
        .await
        .expect("event did not arrive")
    }

    #[tokio::test]
    async fn a_watch_fires_once_announces_and_never_touches_a_model() {
        let script = Script::new(vec![Script::text("Downloading 40%"), Script::text("Downloading 90%"), Script::text("Download Done")]);
        let rt = rt_with(script, fast());
        let mut rx = rt.subscribe();
        let info = rt.start_watch(contains("safari", "done", None), RunOrigin::Local).await.unwrap();
        assert_eq!((info.app.as_str(), info.rule.as_str()), ("Safari", "says \"done\""));
        assert!(matches!(next(&mut rx, |e| matches!(e, Event::WatchStarted { .. })).await, Event::WatchStarted { app, .. } if app == "Safari"));
        let fired = next(&mut rx, |e| matches!(e, Event::WatchFired { .. })).await;
        assert!(matches!(&fired, Event::WatchFired { app, line, .. } if app == "Safari" && line == "Download Done"), "{fired:?}");
        assert!(matches!(next(&mut rx, |e| matches!(e, Event::WatchStopped { .. })).await, Event::WatchStopped { reason, .. } if reason == "fired"));
        assert!(rt.watch_list().is_empty());
        // No run was started and no model request was ever logged: a watch has no brain.
        assert!(rt.store.list_runs(10).unwrap().is_empty());
        assert!(rt.store.list_model_requests(10).unwrap().is_empty());
        // And nothing more arrives.
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(matches!(rx.try_recv(), Err(tokio::sync::broadcast::error::TryRecvError::Empty)));
    }

    #[tokio::test]
    async fn at_most_three_watches_and_no_duplicates() {
        let script = Script::new(vec![Script::text("working")]);
        let rt = rt_with(script, fast());
        let w = |app: &str, t: &str| contains(app, t, None);
        rt.start_watch(w("Safari", "a"), RunOrigin::Local).await.unwrap();
        rt.start_watch(w("Safari", "b"), RunOrigin::Local).await.unwrap();
        let dup = rt.start_watch(w("Safari", "b"), RunOrigin::Local).await.unwrap_err().to_string();
        assert!(dup.contains("Already watching"), "{dup}");
        rt.start_watch(w("Terminal", "a"), RunOrigin::Local).await.unwrap();
        let full = rt.start_watch(w("Terminal", "b"), RunOrigin::Local).await.unwrap_err().to_string();
        assert!(full.contains("3 watches"), "{full}");
        assert_eq!(rt.watch_list().len(), 3);
        assert_eq!(rt.watch_stop_all(), 3);
        assert!(rt.watch_list().is_empty());
        rt.start_watch(w("Terminal", "b"), RunOrigin::Local).await.unwrap();
    }

    #[tokio::test]
    async fn stopping_ends_it_without_firing() {
        let rt = rt_with(Script::new(vec![Script::text("working")]), fast());
        let mut rx = rt.subscribe();
        let id = rt.start_watch(contains("Safari", "done", None), RunOrigin::Local).await.unwrap().id;
        assert!(rt.watch_stop(id));
        assert!(!rt.watch_stop(id), "already gone");
        assert!(matches!(next(&mut rx, |e| matches!(e, Event::WatchStopped { .. })).await, Event::WatchStopped { reason, .. } if reason == "stopped"));
        tokio::time::sleep(Duration::from_millis(50)).await;
        while let Ok(e) = rx.try_recv() {
            assert!(!matches!(e, Event::WatchFired { .. } | Event::WatchStopped { .. }), "{e:?}");
        }
    }

    #[tokio::test]
    async fn a_hidden_window_keeps_the_watch_going() {
        let script = Script::new(vec![ReadOutcome::Hidden("minimised".into()), ReadOutcome::Hidden("minimised".into()), Script::text("all Done")]);
        let rt = rt_with(script, WatchTiming { fast: Duration::from_millis(40), ..fast() });
        let mut rx = rt.subscribe();
        rt.start_watch(contains("Safari", "done", None), RunOrigin::Local).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(rt.watch_list()[0].state, "hidden");
        next(&mut rx, |e| matches!(e, Event::WatchFired { .. })).await;
    }

    #[tokio::test]
    async fn a_locked_screen_reads_nothing() {
        let mut s = Script::new(vec![Script::text("Done")]);
        Arc::get_mut(&mut s).unwrap().locked = true;
        let rt = rt_with(s.clone(), fast());
        rt.start_watch(contains("Safari", "done", None), RunOrigin::Local).await.unwrap();
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(*s.reads.lock().unwrap(), 0);
        assert_eq!(rt.watch_list()[0].state, "hidden");
        rt.watch_stop_all();
    }

    #[tokio::test]
    async fn the_hard_stop_ends_a_watch() {
        let rt = rt_with(Script::new(vec![Script::text("working")]), WatchTiming { max: Duration::from_millis(30), ..fast() });
        let mut rx = rt.subscribe();
        rt.start_watch(contains("Safari", "done", None), RunOrigin::Local).await.unwrap();
        assert!(matches!(next(&mut rx, |e| matches!(e, Event::WatchStopped { .. })).await, Event::WatchStopped { reason, .. } if reason == "timeout"));
        assert!(rt.watch_list().is_empty());
    }

    #[tokio::test]
    async fn an_app_that_is_not_running_is_a_plain_message() {
        let rt = rt_with(Script::new(vec![]), fast());
        let e = rt.start_watch(contains("Photoshop", "x", None), RunOrigin::Local).await.unwrap_err().to_string();
        assert!(e.contains("can't see Photoshop running"), "{e}");
        // no app named: the front app is used
        let i = rt.start_watch(contains("", "x", None), RunOrigin::Local).await.unwrap();
        assert_eq!(i.app, "Safari");
        rt.watch_stop_all();
    }

    #[tokio::test]
    async fn an_app_set_to_never_is_not_watched() {
        let rt = rt_with(Script::new(vec![]), fast());
        rt.app_rules();
        rt.store.upsert_app_rule("com.apple.Safari", "app", "never", "Safari").unwrap();
        let e = rt.start_watch(contains("Safari", "x", None), RunOrigin::Local).await.unwrap_err().to_string();
        assert!(e.contains("never works in Safari"), "{e}");
        // "ask first" only gates actions; reading is fine
        rt.store.upsert_app_rule("com.apple.Safari", "app", "ask", "Safari").unwrap();
        rt.start_watch(contains("Safari", "x", None), RunOrigin::Local).await.unwrap();
        rt.watch_stop_all();
    }

    #[tokio::test]
    async fn remote_origins_cannot_attach_a_follow_up_unless_tasks_are_allowed() {
        let rt = rt_with(Script::new(vec![Script::text("working")]), fast());
        for origin in [RunOrigin::Phone, RunOrigin::Telegram] {
            let e = rt.start_watch(contains("Safari", "done", Some("open Mail")), origin).await.unwrap_err().to_string();
            assert!(e.contains("can't run a follow-up"), "{e}");
            // a plain watch (tell me only) is fine from the phone
            let i = rt.start_watch(contains("Safari", "done", None), origin).await.unwrap();
            rt.watch_stop(i.id);
        }
        // Asked for in the app itself: allowed as it is.
        let i = rt.start_watch(contains("Safari", "done", Some("open Mail")), RunOrigin::Webview).await.unwrap();
        rt.watch_stop(i.id);
        let mut s = rt.settings();
        s.remote_can_use_connectors = true;
        rt.save_settings(&s).unwrap();
        let i = rt.start_watch(contains("Safari", "done", Some("open Mail")), RunOrigin::Phone).await.unwrap();
        assert_eq!(i.then_task.as_deref(), Some("open Mail"));
        rt.watch_stop_all();
    }

    #[tokio::test]
    async fn the_follow_up_runs_through_the_normal_path() {
        let rt = rt_with(Script::new(vec![Script::text("working"), Script::text("Done")]), fast());
        let mut s = rt.settings();
        s.practice = true; // the pretend desktop: nothing real is touched
        rt.save_settings(&s).unwrap();
        let mut rx = rt.subscribe();
        rt.start_watch(contains("Safari", "done", Some("scroll down")), RunOrigin::Local).await.unwrap();
        next(&mut rx, |e| matches!(e, Event::WatchFired { .. })).await;
        let started = next(&mut rx, |e| matches!(e, Event::RunStarted { .. })).await;
        assert!(matches!(&started, Event::RunStarted { task, .. } if task == "scroll down"), "{started:?}");
        next(&mut rx, |e| matches!(e, Event::Finished { .. })).await;
        let runs = rt.store.list_runs(5).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(rt.store.run_origin(runs[0].id).unwrap(), "local");
    }

    #[tokio::test]
    async fn a_plain_phrase_starts_a_watch_with_no_model() {
        let rt = rt_with(Script::new(vec![Script::text("working")]), fast());
        let out = rt.run_task("tell me when Safari says Done", None, Arc::new(|_| {})).await.unwrap();
        assert_eq!(out.status, crate::events::RunStatus::Done);
        assert!(out.summary.starts_with("Watching Safari until it says \"Done\""), "{}", out.summary);
        assert_eq!(rt.watch_list().len(), 1);
        let runs = rt.store.list_runs(5).unwrap();
        assert_eq!((runs[0].provider.as_str(), runs[0].model.as_str()), ("instant", "instant"));
        assert!(rt.store.list_model_requests(10).unwrap().is_empty());
        // "stop watching" ends it, also with no model
        let out = rt.run_task("stop watching", None, Arc::new(|_| {})).await.unwrap();
        assert_eq!(out.summary, "Stopped 1 watch.");
        assert!(rt.watch_list().is_empty());
        let out = rt.run_task("stop watching", None, Arc::new(|_| {})).await.unwrap();
        assert_eq!(out.summary, "Nothing was being watched.");
    }

    #[tokio::test]
    async fn a_phrase_about_an_app_that_is_not_running_is_left_to_the_model() {
        let rt = rt_with(Script::new(vec![]), fast());
        assert!(rt.plan_watch("tell me when Photoshop says Done").await.is_none());
        assert!(rt.plan_watch("tell me when Safari says Done").await.is_some());
        assert!(rt.plan_watch("open Safari").await.is_none());
    }

    #[tokio::test]
    async fn a_phrase_from_the_phone_with_a_follow_up_is_refused_plainly() {
        let rt = rt_with(Script::new(vec![]), fast());
        let out = rt.run_task_from(RunOrigin::Phone, "tell me when Safari says Done then open Mail", None, Arc::new(|_| {}), None).await.unwrap();
        assert_eq!(out.status, crate::events::RunStatus::Failed);
        assert!(out.summary.contains("can't run a follow-up"), "{}", out.summary);
        assert!(rt.watch_list().is_empty());
    }

    #[tokio::test]
    async fn practice_mode_describes_and_starts_nothing() {
        let rt = rt_with(Script::new(vec![]), fast());
        let mut s = rt.settings();
        s.practice = true;
        rt.save_settings(&s).unwrap();
        let out = rt.run_task("tell me when Safari says Done", None, Arc::new(|_| {})).await.unwrap();
        assert!(out.summary.starts_with("Practice mode: would watch Safari"), "{}", out.summary);
        assert!(rt.watch_list().is_empty());
    }
}
