//! The `repeat` tool: loops with a hard cap and an end check after each pass.
//!
//! The model does the body of the loop itself (a pass is a few tool calls).
//! `repeat{times|until, body_note}` starts a loop; `repeat{next:true}` closes
//! a pass (the end check runs here); `repeat{stop:true}` ends it early.
//! Hard limits: 200 passes and 15 minutes in total.

use serde_json::Value;
use std::time::{Duration, Instant};

pub const MAX_ITERATIONS: u32 = 200;
pub const MAX_DURATION: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug)]
pub struct LoopState {
    pub times: Option<u32>,
    pub until: Option<String>,
    pub note: String,
    /// The pass in progress, counting from 1.
    pub iteration: u32,
    pub started: Instant,
}

impl LoopState {
    /// "Step n of m" for the Island and pill; only when the pass count is known.
    pub fn progress(&self) -> Option<(u32, u32)> {
        self.times.map(|m| (self.iteration.min(m), m))
    }
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= MAX_DURATION
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    pub ok: bool,
    pub text: String,
    /// The hard cap was hit: end the run.
    pub limit_reached: bool,
}

fn reply(ok: bool, text: impl Into<String>) -> Reply {
    Reply { ok, text: text.into(), limit_reached: false }
}

fn step_text(l: &LoopState) -> String {
    let head = match l.times {
        Some(m) => format!("Step {} of {}", l.iteration, m),
        None => format!("Pass {}", l.iteration),
    };
    let until = l.until.as_deref().map(|u| format!(" End check: stop when \"{u}\" is true.")).unwrap_or_default();
    format!("{head}: {}.{until} When this pass is finished call repeat with next:true. To end early call repeat with stop:true.", l.note)
}

/// Short human label for the step list.
pub fn describe(args: &Value) -> String {
    if args["stop"].as_bool() == Some(true) {
        return "Stop repeating".into();
    }
    if args["next"].as_bool() == Some(true) {
        return "Next pass".into();
    }
    let note = args["body_note"].as_str().unwrap_or("").trim();
    match (args["times"].as_u64(), args["until"].as_str()) {
        (Some(n), _) => format!("Repeat {n} times: {}", crate::tools::short(note, 40)),
        (None, Some(u)) => format!("Repeat until {}", crate::tools::short(u, 40)),
        _ => "Repeat".into(),
    }
}

/// Handle one `repeat` call against the loop state.
pub fn handle(state: &mut Option<LoopState>, args: &Value, now: Instant) -> Reply {
    let stop = args["stop"].as_bool() == Some(true);
    let next = args["next"].as_bool() == Some(true);
    let times = args["times"].as_u64();
    let until = args["until"].as_str().map(str::trim).filter(|s| !s.is_empty());

    if let Some(l) = state.as_ref() {
        if l.expired(now) {
            *state = None;
            return Reply { ok: false, text: "The loop ran for 15 minutes, the limit. Stopping.".into(), limit_reached: true };
        }
        if stop {
            let n = l.iteration;
            *state = None;
            return reply(true, format!("Loop ended after {n} pass(es). Carry on with the task or call done."));
        }
        if times.is_some() || until.is_some() {
            return reply(false, "A loop is already running. Finish it first (repeat with stop:true), then start another.");
        }
        // End of a pass (next:true, or any bare repeat call).
        let _ = next;
        let l = state.as_mut().unwrap();
        if let Some(m) = l.times
            && l.iteration >= m
        {
            *state = None;
            return reply(true, format!("Loop complete: {m} of {m} passes done. Carry on with the task or call done."));
        }
        let l = state.as_mut().unwrap();
        if l.iteration >= MAX_ITERATIONS {
            *state = None;
            return Reply { ok: false, text: format!("The loop reached the limit of {MAX_ITERATIONS} passes. Stopping."), limit_reached: true };
        }
        l.iteration += 1;
        return reply(true, step_text(l));
    }

    if stop || next {
        return reply(false, "There is no loop running. Start one with repeat{times or until, body_note}.");
    }
    if times.is_none() && until.is_none() {
        return reply(false, "repeat needs `times` (a number) or `until` (when to stop), plus body_note.");
    }
    let note = args["body_note"].as_str().unwrap_or("").trim();
    if note.is_empty() {
        return reply(false, "repeat needs a body_note: what to do on each pass.");
    }
    let (times, capped) = match times {
        Some(0) => return reply(false, "times must be at least 1."),
        Some(n) if n > MAX_ITERATIONS as u64 => (Some(MAX_ITERATIONS), true),
        Some(n) => (Some(n as u32), false),
        None => (None, false),
    };
    let l = LoopState { times, until: until.map(String::from), note: note.to_string(), iteration: 1, started: now };
    let cap = if capped { format!(" (capped at {MAX_ITERATIONS})") } else { String::new() };
    let text = format!("Loop started{cap}. {}", step_text(&l));
    *state = Some(l);
    reply(true, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn counted_loop_runs_exactly_n_passes() {
        let now = t0();
        let mut st = None;
        let r = handle(&mut st, &json!({"times": 3, "body_note": "archive one email"}), now);
        assert!(r.ok && r.text.contains("Step 1 of 3"), "{}", r.text);
        assert_eq!(st.as_ref().unwrap().progress(), Some((1, 3)));
        let r = handle(&mut st, &json!({"next": true}), now);
        assert!(r.text.contains("Step 2 of 3"));
        let r = handle(&mut st, &json!({"next": true}), now);
        assert!(r.text.contains("Step 3 of 3"));
        assert_eq!(st.as_ref().unwrap().progress(), Some((3, 3)));
        let r = handle(&mut st, &json!({"next": true}), now);
        assert!(r.ok && r.text.contains("Loop complete"), "{}", r.text);
        assert!(st.is_none());
    }

    #[test]
    fn single_pass_loop() {
        let mut st = None;
        handle(&mut st, &json!({"times": 1, "body_note": "x"}), t0());
        assert!(handle(&mut st, &json!({"next": true}), t0()).text.contains("complete"));
    }

    #[test]
    fn until_loop_carries_the_end_check_each_pass() {
        let mut st = None;
        let r = handle(&mut st, &json!({"until": "the inbox is empty", "body_note": "delete the top spam mail"}), t0());
        assert!(r.ok && r.text.contains("the inbox is empty") && r.text.contains("Pass 1"), "{}", r.text);
        assert_eq!(st.as_ref().unwrap().progress(), None);
        let r = handle(&mut st, &json!({"next": true}), t0());
        assert!(r.text.contains("Pass 2") && r.text.contains("the inbox is empty"));
        let r = handle(&mut st, &json!({"stop": true}), t0());
        assert!(r.ok && r.text.contains("Loop ended after 2"));
        assert!(st.is_none());
    }

    #[test]
    fn hard_cap_on_times_is_200() {
        let mut st = None;
        let r = handle(&mut st, &json!({"times": 5000, "body_note": "x"}), t0());
        assert!(r.ok && r.text.contains("capped at 200") && r.text.contains("Step 1 of 200"), "{}", r.text);
    }

    #[test]
    fn hard_cap_stops_an_until_loop_at_200_passes() {
        let now = t0();
        let mut st = None;
        handle(&mut st, &json!({"until": "never", "body_note": "x"}), now);
        let mut last = reply(true, "");
        for _ in 0..MAX_ITERATIONS + 5 {
            last = handle(&mut st, &json!({"next": true}), now);
            if last.limit_reached {
                break;
            }
        }
        assert!(last.limit_reached && !last.ok, "{}", last.text);
        assert!(last.text.contains("200"));
        assert!(st.is_none());
    }

    #[test]
    fn time_cap_is_15_minutes() {
        let now = t0();
        let mut st = None;
        handle(&mut st, &json!({"times": 10, "body_note": "x"}), now);
        assert!(!st.as_ref().unwrap().expired(now + Duration::from_secs(14 * 60)));
        assert!(st.as_ref().unwrap().expired(now + Duration::from_secs(15 * 60)));
        let r = handle(&mut st, &json!({"next": true}), now + Duration::from_secs(15 * 60));
        assert!(r.limit_reached && !r.ok && r.text.contains("15 minutes"));
        assert!(st.is_none());
    }

    #[test]
    fn rejects_bad_calls() {
        let mut st = None;
        assert!(!handle(&mut st, &json!({"body_note": "x"}), t0()).ok);
        assert!(!handle(&mut st, &json!({"times": 3}), t0()).ok, "needs a body_note");
        assert!(!handle(&mut st, &json!({"times": 0, "body_note": "x"}), t0()).ok);
        assert!(!handle(&mut st, &json!({"next": true}), t0()).ok, "no loop yet");
        assert!(!handle(&mut st, &json!({"stop": true}), t0()).ok);
        handle(&mut st, &json!({"times": 2, "body_note": "x"}), t0());
        assert!(!handle(&mut st, &json!({"times": 9, "body_note": "y"}), t0()).ok, "no nested loops");
        assert!(st.is_some());
    }

    #[test]
    fn describe_labels() {
        assert_eq!(describe(&json!({"next": true})), "Next pass");
        assert_eq!(describe(&json!({"stop": true})), "Stop repeating");
        assert!(describe(&json!({"times": 12, "body_note": "archive"})).starts_with("Repeat 12 times"));
        assert!(describe(&json!({"until": "done"})).starts_with("Repeat until"));
    }
}
