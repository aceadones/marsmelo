//! "Call mode": hands-free, continuous listening. This file is the pure logic, kept free of
//! windows and processes so it can be tested with fake event streams.
//!
//! * [`Endpointer`] turns a stream of partial transcripts and mic levels into finished
//!   utterances (about 0.9 s of silence ends one).
//! * [`classify`] decides what a finished utterance means: end the call, stop the run,
//!   answer a question, steer the run, queue it, send it, or ignore it as noise.
//! * [`CallQueue`] holds utterances spoken while Marsmelo is busy.
//! * [`CallUi`] is the small state machine behind the bar section, the main-window section and
//!   the floating minimised pill (active / minimised / muted).

use std::collections::VecDeque;

/// Silence that ends an utterance.
pub const SILENCE_MS: u64 = 900;
/// A mic level (0..1, as the sidecar reports it) above this counts as someone talking.
pub const VOICE_LEVEL: f64 = 0.35;
/// Even without a quiet moment, an utterance is closed after this long.
pub const MAX_UTTERANCE_MS: u64 = 45_000;
/// A held utterance ("let me finish ...") may stay open this long waiting for "go ahead".
pub const MAX_HOLD_MS: u64 = 120_000;
/// Something said this soon after a task started, while it still runs, joins that task.
pub const CONTINUE_MS: u64 = 8_000;

/// Phrases that open an utterance and ask Marsmelo to wait until the person says they are done.
/// They are deliberately not "wait" or "hold on" alone: those still mean "correct the run".
const HOLD_STARTS: &[&str] = &[
    "let me finish", "wait for me to finish", "wait until i finish", "wait until i'm done", "wait till i'm done",
    "hold on until i finish", "hold on let me finish", "hold on i'm not done", "hold that thought", "i'm not done",
    "wait for the whole thing", "wait for everything", "listen to everything", "hear me out",
];

/// Words that end a held utterance.
const RELEASE_ENDS: &[&str] = &[
    "go ahead", "i'm done", "i am done", "that's it", "that's all", "that is all", "that is it", "okay go", "ok go",
    "now go", "go go", "done",
];

/// Silence that ends an utterance whose last word leaves it hanging ("go to the").
pub const DANGLING_MS: u64 = 2_200;

/// Words a finished request never ends on.
const DANGLING_ENDS: &[&str] = &[
    "the", "a", "an", "to", "and", "or", "my", "your", "of", "on", "in", "into", "at", "for", "with", "from", "then",
    "also", "but", "so", "is", "are", "can", "could", "um", "uh", "some", "about", "by",
];

fn ends_mid_sentence(norm: &str) -> bool {
    norm.rsplit(' ').next().is_some_and(|w| DANGLING_ENDS.contains(&w))
}

/// Does this (normalised) text open with a hold phrase? Returns its length in words.
fn hold_prefix_words(norm: &str) -> Option<usize> {
    HOLD_STARTS.iter().find(|p| starts_with_phrase(norm, p)).map(|p| p.split(' ').count())
}

/// Does this (normalised) text end with a release phrase? Returns its length in words.
fn release_suffix_words(norm: &str) -> Option<usize> {
    RELEASE_ENDS
        .iter()
        .find(|p| norm == **p || norm.strip_suffix(**p).is_some_and(|rest| rest.ends_with(' ')))
        .map(|p| p.split(' ').count())
}

#[derive(Clone, Debug)]
pub struct Endpointer {
    pub silence_ms: u64,
    /// Finished recognition segments of the utterance in progress (the recogniser restarted mid-sentence).
    base: String,
    /// The live, still-changing part.
    cur: String,
    started: u64,
    last_change: u64,
    last_voice: u64,
}

impl Default for Endpointer {
    fn default() -> Self {
        Endpointer { silence_ms: SILENCE_MS, base: String::new(), cur: String::new(), started: 0, last_change: 0, last_voice: 0 }
    }
}

fn join(a: &str, b: &str) -> String {
    let (a, b) = (a.trim(), b.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a} {b}"),
    }
}

impl Endpointer {
    /// What has been heard so far in this utterance.
    pub fn text(&self) -> String {
        join(&self.base, &self.cur)
    }

    pub fn is_empty(&self) -> bool {
        self.text().is_empty()
    }

    fn touch(&mut self, now: u64, before_empty: bool) {
        if before_empty {
            self.started = now;
        }
        self.last_change = now;
        self.last_voice = now;
    }

    /// The recogniser's current guess for the segment in progress.
    pub fn partial(&mut self, now: u64, text: &str) {
        let text = text.trim();
        if text == self.cur {
            return;
        }
        let was_empty = self.is_empty();
        self.cur = text.to_string();
        if !self.is_empty() {
            self.touch(now, was_empty);
        }
    }

    /// The recogniser closed a segment (a restart, or an end of audio): keep it, start a new one.
    pub fn segment(&mut self, now: u64, text: &str) {
        let was_empty = self.is_empty();
        // A segment is the final version of what the partials were saying.
        let t = text.trim();
        let seg = if t.is_empty() { self.cur.clone() } else { t.to_string() };
        self.base = join(&self.base, &seg);
        self.cur.clear();
        if !self.is_empty() {
            self.touch(now, was_empty);
        }
    }

    /// Mic level 0..1. Loud input keeps an utterance open even if the text is slow to update.
    pub fn level(&mut self, now: u64, v: f64) {
        if v >= VOICE_LEVEL && !self.is_empty() {
            self.last_voice = now;
        }
    }

    /// The person asked Marsmelo to wait for the whole thing and has not said they are done.
    /// While true nothing may start early and a pause does not end the utterance.
    pub fn holding(&self) -> bool {
        let norm = normalize(&self.text());
        hold_prefix_words(&norm).is_some() && release_suffix_words(&norm).is_none()
    }

    /// Call often (about every 100 ms). Returns the finished utterance, if one just ended.
    pub fn tick(&mut self, now: u64) -> Option<String> {
        let text = self.text();
        if text.is_empty() {
            return None;
        }
        let norm = normalize(&text);
        if let Some(head) = hold_prefix_words(&norm) {
            // A held utterance ends on "go ahead" / "I'm done" (after a short beat), or after the long cap.
            let released = release_suffix_words(&norm);
            let waited = now.saturating_sub(self.started) >= MAX_HOLD_MS;
            let beat = now.saturating_sub(self.last_voice) >= 400;
            if (released.is_some() && beat) || waited {
                let words: Vec<&str> = norm.split(' ').collect();
                let tail = released.unwrap_or(0).min(words.len().saturating_sub(head));
                let body = words[head..words.len() - tail].join(" ");
                self.reset();
                return Some(body);
            }
            return None;
        }
        // "and go to the ...": the sentence is clearly not over, so a short pause does not end it.
        let silence = if ends_mid_sentence(&norm) { DANGLING_MS } else { self.silence_ms };
        let quiet = now.saturating_sub(self.last_voice) >= silence;
        let stale = now.saturating_sub(self.last_change) >= silence * 2;
        let long = now.saturating_sub(self.started) >= MAX_UTTERANCE_MS;
        if quiet || stale || long {
            self.reset();
            return Some(text);
        }
        None
    }

    pub fn reset(&mut self) {
        self.base.clear();
        self.cur.clear();
    }
}

/// Is this transcript just our own voice coming back through the microphone? Most of its words
/// are in the line Marsmelo is speaking. Anything else heard while it talks is the person
/// interrupting.
pub fn is_echo(heard: &str, spoken: &str) -> bool {
    let norm = |s: &str| normalize(s).split(' ').filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let (h, s) = (norm(heard), norm(spoken));
    if h.is_empty() {
        return true;
    }
    if s.is_empty() {
        return false;
    }
    let hits = h.iter().filter(|w| s.contains(w)).count();
    hits * 10 >= h.len() * 6
}

// ------------------------------------------------------------------ meaning

/// What a finished utterance asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Noise, filler, or too short to be a request.
    Ignore,
    /// "end call", "stop listening".
    EndCall,
    /// "stop", "cancel": stop the run (and silence the voice), like Esc Esc.
    Stop,
    /// Marsmelo asked a question; this is the answer.
    Answer(String),
    /// A correction while it works ("no, use Gmail", "wait"): steer the run now.
    Steer(String),
    /// More instructions while it works: run them when it is free.
    Queue(String),
    /// Start a task now.
    Send(String),
}

/// Lowercase, no punctuation (apostrophes stay), single spaces, without a leading
/// "hey/ok marsmelo" or trailing "please".
pub fn normalize(text: &str) -> String {
    let lower: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c == '’' { if c == '’' { '\'' } else { c } } else { ' ' })
        .collect();
    let mut words: Vec<&str> = lower.split_whitespace().collect();
    loop {
        let before = words.len();
        if let Some(i) = words.iter().position(|w| *w == "marsmelo")
            && i <= 2
            && words[..i].iter().all(|w| matches!(*w, "hey" | "ok" | "okay" | "hi"))
        {
            words.drain(..=i);
        }
        if words.last().is_some_and(|w| matches!(*w, "please" | "marsmelo" | "thanks" | "now")) {
            words.pop();
        }
        if words.len() == before {
            break;
        }
    }
    words.join(" ")
}

const END_CALL: &[&str] = &[
    "end call", "end the call", "end voice call", "stop listening", "stop the call", "hang up", "end conversation",
    "end the conversation", "leave the call", "stop call mode", "end call mode", "turn off call mode",
];

const STOP_WORDS: &[&str] = &[
    "stop", "cancel", "abort", "stop it", "stop that", "stop stop", "cancel that", "cancel it", "stop this",
    "stop the task", "cancel the task", "stop talking", "never mind", "nevermind", "forget it", "halt", "stop right now",
];

const FILLER: &[&str] = &[
    "um", "uh", "umm", "uhh", "hmm", "hm", "mm", "mmm", "mhm", "huh", "ah", "oh", "er", "erm", "okay", "ok", "yeah",
    "yep", "yes", "no", "nope", "right", "so", "and", "the", "a", "well", "like", "uh-huh", "alright", "sure", "cool",
    "thanks", "thank", "you", "i", "it", "is", "to", "of", "that", "this", "just", "now", "then", "but",
];

/// One-word requests that are real commands.
const SHORT_COMMANDS: &[&str] = &["screenshot", "continue", "resume", "retry", "undo", "again", "summarize", "summarise"];

const CORRECTION_STARTS: &[&str] = &[
    "no", "nope", "wait", "hold on", "hang on", "actually", "not that", "not this", "instead", "sorry", "i meant",
    "i mean", "don't", "do not", "wrong", "that's wrong", "that's not", "not like that", "one second", "one sec", "scratch that",
];

fn starts_with_phrase(norm: &str, phrase: &str) -> bool {
    norm == phrase || norm.strip_prefix(phrase).is_some_and(|rest| rest.starts_with(' '))
}

/// Decide what to do with a finished utterance.
/// `running`: a task is being worked on. `awaiting_answer`: Marsmelo asked the person a question.
pub fn classify(text: &str, running: bool, awaiting_answer: bool) -> Intent {
    let norm = normalize(text);
    if norm.is_empty() {
        return Intent::Ignore;
    }
    if END_CALL.contains(&norm.as_str()) {
        return Intent::EndCall;
    }
    let words = norm.split(' ').count();
    // "Stop the music" is about the task only while there is one; otherwise it is a request.
    let busy = running || awaiting_answer;
    if STOP_WORDS.contains(&norm.as_str()) || (busy && words <= 3 && matches!(norm.split(' ').next(), Some("stop" | "cancel" | "abort")) && !norm.contains("listening")) {
        return Intent::Stop;
    }
    let clean = text.trim().to_string();
    let all_filler = norm.split(' ').all(|w| FILLER.contains(&w));
    if awaiting_answer {
        // A short "yes" or "no" is exactly what a question wants; pure noise is not.
        return if all_filler && !norm.split(' ').any(|w| matches!(w, "yes" | "no" | "yep" | "nope" | "sure" | "okay" | "ok")) { Intent::Ignore } else { Intent::Answer(clean) };
    }
    if all_filler {
        return Intent::Ignore;
    }
    if running && CORRECTION_STARTS.iter().any(|p| starts_with_phrase(&norm, p)) {
        return Intent::Steer(clean);
    }
    if words < 2 && !SHORT_COMMANDS.contains(&norm.as_str()) {
        return Intent::Ignore;
    }
    if running { Intent::Queue(clean) } else { Intent::Send(clean) }
}

/// Like [`classify`], plus continuation: `joins` is true when a task started moments ago and is
/// still running. More instructions then go into that same task at once, instead of waiting in
/// the queue to start a new one ("open Spotify" ... "go to my liked playlist").
pub fn classify_follow(text: &str, running: bool, awaiting_answer: bool, joins: bool) -> Intent {
    match classify(text, running, awaiting_answer) {
        Intent::Queue(t) if joins => Intent::Steer(format!("Also, as part of the same request: {t}")),
        other => other,
    }
}

// ------------------------------------------------------------------ queue

/// Utterances heard while Marsmelo was busy, oldest first.
#[derive(Clone, Debug, Default)]
pub struct CallQueue {
    items: VecDeque<String>,
}

pub const QUEUE_MAX: usize = 5;

impl CallQueue {
    /// Add one; returns false if the queue was full and the oldest was dropped.
    pub fn push(&mut self, text: String) -> bool {
        let fits = self.items.len() < QUEUE_MAX;
        if !fits {
            self.items.pop_front();
        }
        self.items.push_back(text);
        fits
    }
    /// Put one at the front (a correction that must go first).
    pub fn push_front(&mut self, text: String) {
        self.items.push_front(text);
    }
    pub fn pop(&mut self) -> Option<String> {
        self.items.pop_front()
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ------------------------------------------------------------------ call UI state

/// What the person (or the app) did to the call UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    Start,
    End,
    /// Bar lost focus, or the Minimise button.
    Minimize,
    /// Click on the pill body.
    Expand,
    ToggleMute,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallUi {
    pub active: bool,
    pub minimized: bool,
    pub muted: bool,
}

impl CallUi {
    pub fn apply(&mut self, a: UiAction) {
        match a {
            UiAction::Start => *self = CallUi { active: true, minimized: false, muted: false },
            UiAction::End => *self = CallUi::default(),
            UiAction::Minimize => self.minimized = self.active,
            UiAction::Expand => self.minimized = false,
            UiAction::ToggleMute => {
                if self.active {
                    self.muted = !self.muted;
                }
            }
        }
    }
    /// The floating pill shows only while a call runs and the big view is put away.
    pub fn pill_visible(&self) -> bool {
        self.active && self.minimized
    }
}

/// The status word for the call UI.
pub fn status_label(muted: bool, speaking: bool, running: bool, heard: bool) -> &'static str {
    if muted {
        "Muted"
    } else if speaking {
        "Speaking"
    } else if running {
        "Working"
    } else if heard {
        "Hearing you"
    } else {
        "Listening"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed (time, kind) events and collect finished utterances, ticking every 100 ms.
    enum Ev<'a> {
        P(&'a str),
        Seg(&'a str),
        L(f64),
    }
    fn run(events: &[(u64, Ev)], until: u64) -> Vec<(u64, String)> {
        let mut e = Endpointer::default();
        let mut out = vec![];
        let mut i = 0;
        let mut t = 0;
        while t <= until {
            while i < events.len() && events[i].0 <= t {
                match &events[i].1 {
                    Ev::P(s) => e.partial(events[i].0, s),
                    Ev::Seg(s) => e.segment(events[i].0, s),
                    Ev::L(v) => e.level(events[i].0, *v),
                }
                i += 1;
            }
            if let Some(u) = e.tick(t) {
                out.push((t, u));
            }
            t += 100;
        }
        out
    }

    #[test]
    fn finishes_after_silence() {
        let r = run(&[(100, Ev::P("open")), (400, Ev::P("open spotify")), (800, Ev::P("open spotify and play"))], 5000);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].1, "open spotify and play");
        // 0.9 s after the last word changed (800 ms), on the next 100 ms tick.
        assert_eq!(r[0].0, 1700);
    }

    #[test]
    fn pause_inside_a_sentence_is_not_an_end() {
        let r = run(&[(100, Ev::P("open")), (700, Ev::P("open spotify"))], 1400);
        assert!(r.is_empty());
    }

    #[test]
    fn two_utterances() {
        let r = run(&[(100, Ev::P("hello there")), (3000, Ev::P("now open mail"))], 6000);
        assert_eq!(r.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["hello there", "now open mail"]);
    }

    #[test]
    fn loud_input_keeps_it_open_then_stale_text_closes_it() {
        let mut ev = vec![(100, Ev::P("write an email"))];
        for t in (200..3000).step_by(100) {
            ev.push((t, Ev::L(0.8)));
        }
        let r = run(&ev, 6000);
        assert_eq!(r.len(), 1);
        // Loud until 2900; the "text has not changed for 1.8 s" rule closes it at the latest then.
        assert!(r[0].0 <= 3800);
    }

    #[test]
    fn restart_mid_sentence_keeps_every_word() {
        let r = run(&[(100, Ev::P("send a message to")), (500, Ev::Seg("send a message to")), (700, Ev::P("anna saying hi"))], 4000);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].1, "send a message to anna saying hi");
    }

    #[test]
    fn silence_and_noise_produce_nothing() {
        let mut ev = vec![];
        for t in (0..3000).step_by(100) {
            ev.push((t, Ev::L(0.6)));
        }
        assert!(run(&ev, 5000).is_empty());
    }

    #[test]
    fn very_long_speech_is_cut() {
        let mut ev = vec![];
        for k in 0..60u64 {
            ev.push((k * 1000 + 100, Ev::P(Box::leak(format!("word {k}").into_boxed_str()))));
        }
        let r = run(&ev, 50_000);
        assert!(!r.is_empty() && r[0].0 <= MAX_UTTERANCE_MS + 1200);
    }

    fn feed(ep: &mut Endpointer, t0: u64, text: &str) {
        ep.partial(t0, text);
    }

    #[test]
    fn hold_phrase_keeps_the_utterance_open_through_pauses() {
        let mut ep = Endpointer::default();
        feed(&mut ep, 0, "let me finish open spotify");
        assert!(ep.holding());
        // Far past the usual 0.9 s silence: still open.
        assert_eq!(ep.tick(5_000), None);
        feed(&mut ep, 6_000, "let me finish open spotify and play my liked songs");
        assert_eq!(ep.tick(12_000), None);
        feed(&mut ep, 13_000, "let me finish open spotify and play my liked songs go ahead");
        assert!(!ep.holding());
        assert_eq!(ep.tick(13_100), None, "waits a short beat first");
        assert_eq!(ep.tick(13_500), Some("open spotify and play my liked songs".into()));
        assert!(ep.is_empty());
    }

    #[test]
    fn hold_ends_after_the_long_cap() {
        let mut ep = Endpointer::default();
        feed(&mut ep, 0, "i'm not done open mail");
        assert_eq!(ep.tick(MAX_HOLD_MS - 1), None);
        assert_eq!(ep.tick(MAX_HOLD_MS), Some("open mail".into()));
    }

    #[test]
    fn plain_wait_or_hold_on_is_not_a_hold() {
        let mut ep = Endpointer::default();
        feed(&mut ep, 0, "wait use gmail instead");
        assert!(!ep.holding());
        assert_eq!(ep.tick(1_000), Some("wait use gmail instead".into()));
    }

    #[test]
    fn own_voice_versus_the_person_talking_over_it() {
        let said = "Your screen shows Spotify with the Liked Songs playlist open.";
        assert!(is_echo("your screen shows spotify with the", said));
        assert!(is_echo("liked songs playlist", said));
        assert!(!is_echo("no stop open youtube instead", said));
        assert!(!is_echo("wait what about the other window", said));
        assert!(!is_echo("open youtube", ""));
    }

    #[test]
    fn a_dangling_word_waits_longer() {
        let mut ep = Endpointer::default();
        feed(&mut ep, 0, "open spotify and go to the");
        assert_eq!(ep.tick(1_500), None, "0.9 s is not enough after 'the'");
        feed(&mut ep, 1_600, "open spotify and go to the liked playlist");
        assert_eq!(ep.tick(2_400), None);
        assert_eq!(ep.tick(2_600), Some("open spotify and go to the liked playlist".into()));
        let mut ep = Endpointer::default();
        feed(&mut ep, 0, "and go to the");
        assert_eq!(ep.tick(DANGLING_MS), Some("and go to the".into()), "still ends eventually");
    }

    #[test]
    fn follow_up_joins_a_task_that_just_started() {
        let more = "go to my liked playlist";
        assert_eq!(classify_follow(more, true, false, true), Intent::Steer(format!("Also, as part of the same request: {more}")));
        assert_eq!(classify_follow(more, true, false, false), Intent::Queue(more.into()));
        assert_eq!(classify_follow(more, false, false, true), Intent::Send(more.into()));
        // A correction is still a correction, and stop still stops.
        assert_eq!(classify_follow("no use gmail", true, false, true), Intent::Steer("no use gmail".into()));
        assert_eq!(classify_follow("stop", true, false, true), Intent::Stop);
    }

    #[test]
    fn stop_and_cancel_are_requests_when_nothing_runs() {
        for t in ["stop the music", "cancel my alarm", "cancel tomorrow's meeting"] {
            assert_eq!(classify(t, false, false), Intent::Send(t.into()), "{t}");
            assert_eq!(classify(t, true, false), Intent::Stop, "{t}: while it works, stopping is the safe reading");
        }
        assert_eq!(classify("stop it", false, false), Intent::Stop);
    }

    #[test]
    fn classify_basics() {
        use Intent::*;
        assert_eq!(classify("", false, false), Ignore);
        assert_eq!(classify("Um...", false, false), Ignore);
        assert_eq!(classify("uh, okay", false, false), Ignore);
        assert_eq!(classify("yeah", false, false), Ignore);
        assert_eq!(classify("Spotify", false, false), Ignore);
        assert_eq!(classify("screenshot", false, false), Send("screenshot".into()));
        assert_eq!(classify("Open Spotify.", false, false), Send("Open Spotify.".into()));
        assert_eq!(classify("Stop!", true, false), Stop);
        assert_eq!(classify("Hey Marsmelo, cancel that please", true, false), Stop);
        assert_eq!(classify("stop right now", true, false), Stop);
        assert_eq!(classify("End call.", false, false), EndCall);
        assert_eq!(classify("OK Marsmelo, stop listening", true, false), EndCall);
        assert_eq!(classify("hang up", false, false), EndCall);
    }

    #[test]
    fn classify_while_working() {
        use Intent::*;
        assert_eq!(classify("also add milk to the list", true, false), Queue("also add milk to the list".into()));
        assert_eq!(classify("No, use Gmail instead", true, false), Steer("No, use Gmail instead".into()));
        assert_eq!(classify("wait", true, false), Steer("wait".into()));
        assert_eq!(classify("Actually make it blue", true, false), Steer("Actually make it blue".into()));
        // "no" at the start of a word is not a correction.
        assert_eq!(classify("notes app please open it", true, false), Queue("notes app please open it".into()));
        // Corrections only steer a run that exists.
        assert_eq!(classify("no, open mail", false, false), Send("no, open mail".into()));
        assert_eq!(classify("um", true, false), Ignore);
    }

    #[test]
    fn classify_answers() {
        use Intent::*;
        assert_eq!(classify("yes", true, true), Answer("yes".into()));
        assert_eq!(classify("the blue one", true, true), Answer("the blue one".into()));
        assert_eq!(classify("um", true, true), Ignore);
        assert_eq!(classify("stop", true, true), Stop);
    }

    #[test]
    fn queue_order_and_limit() {
        let mut q = CallQueue::default();
        assert!(q.push("a".into()));
        assert!(q.push("b".into()));
        q.push_front("fix".into());
        assert_eq!(q.len(), 3);
        assert_eq!(q.pop().as_deref(), Some("fix"));
        assert_eq!(q.pop().as_deref(), Some("a"));
        for i in 0..QUEUE_MAX {
            q.push(format!("x{i}"));
        }
        assert_eq!(q.len(), QUEUE_MAX);
        assert!(!q.push("overflow".into()));
        assert_eq!(q.len(), QUEUE_MAX);
        q.clear();
        assert!(q.is_empty());
    }

    #[test]
    fn ui_state_machine() {
        let mut u = CallUi::default();
        u.apply(UiAction::Minimize);
        assert!(!u.minimized && !u.pill_visible(), "nothing to minimise without a call");
        u.apply(UiAction::ToggleMute);
        assert!(!u.muted);
        u.apply(UiAction::Start);
        assert!(u.active && !u.pill_visible());
        u.apply(UiAction::Minimize);
        assert!(u.pill_visible());
        u.apply(UiAction::ToggleMute);
        assert!(u.muted && u.pill_visible(), "muting keeps the call and the pill");
        u.apply(UiAction::ToggleMute);
        assert!(!u.muted);
        u.apply(UiAction::Expand);
        assert!(u.active && !u.pill_visible());
        u.apply(UiAction::Minimize);
        u.apply(UiAction::ToggleMute);
        u.apply(UiAction::End);
        assert_eq!(u, CallUi::default());
        assert!(!u.pill_visible());
        u.apply(UiAction::Start);
        assert!(!u.muted && !u.minimized, "a new call starts unmuted and expanded");
    }

    #[test]
    fn status_words() {
        assert_eq!(status_label(true, true, true, true), "Muted");
        assert_eq!(status_label(false, true, true, false), "Speaking");
        assert_eq!(status_label(false, false, true, false), "Working");
        assert_eq!(status_label(false, false, false, true), "Hearing you");
        assert_eq!(status_label(false, false, false, false), "Listening");
    }
}
