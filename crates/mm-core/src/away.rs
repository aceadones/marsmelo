//! Away mode: scheduled routines keep running while nobody is watching, but any step
//! that needs a person at the screen is skipped and queued as a question.
//!
//! The Mac must stay awake and unlocked (the agent drives the real desktop), so this
//! module also reads whether the screen is locked.

use crate::RunOrigin;
use serde_json::Value;

/// What to do with a step while Away mode is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Run it normally.
    Run,
    /// Skip it and queue a question for the person.
    Queue { question: String, reason: String },
    /// Skip it with nothing to ask (a drawing on screen nobody will see).
    Skip { reason: String },
}

/// Only routines on a schedule are filtered: a task the person starts, or one from their
/// phone, has someone at the other end.
///
/// A routine that reaches a step needing a person never goes ahead on a countdown: nobody is
/// there to cancel it. The step is skipped and saved as a question, Away mode or not. Away mode
/// also queues the routine's own questions and skips drawings.
pub fn decide(away: bool, origin: RunOrigin, tool: &str, risky: Option<&str>, args: &Value) -> Decision {
    if origin != RunOrigin::Scheduled {
        return Decision::Run;
    }
    if away {
        if crate::draw::is_draw_tool(tool) {
            return Decision::Skip { reason: "Drawing on screen needs someone watching".into() };
        }
        if tool == "ask_user" {
            let q = args["question"].as_str().unwrap_or("").trim();
            let q = if q.is_empty() { "The routine needs your input".to_string() } else { q.to_string() };
            return Decision::Queue { question: q, reason: "Needs your answer".into() };
        }
    }
    if let Some(r) = risky {
        return Decision::Queue { question: format!("May I go ahead? {r}"), reason: "Needs your OK".into() };
    }
    Decision::Run
}

/// Does `ioreg -n Root -d1` output say the login session is locked?
pub fn locked_from_ioreg(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.replace(' ', "");
        l.contains("\"CGSSessionScreenIsLocked\"=Yes") || l.contains("\"CGSSessionScreenIsLocked\"=1")
    })
}

/// Is the screen locked right now? `false` when it cannot be told.
pub fn screen_locked() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("ioreg")
            .args(["-n", "Root", "-d1"])
            .output()
            .map(|o| locked_from_ioreg(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SCHED: RunOrigin = RunOrigin::Scheduled;

    #[test]
    fn not_scheduled_runs_everything_and_a_routine_only_queues_what_needs_a_person() {
        assert_eq!(decide(false, SCHED, "ask_user", None, &json!({"question": "x"})), Decision::Run);
        // Away off: a routine still never auto-proceeds on a risky step.
        assert!(matches!(decide(false, SCHED, "press", Some("This will send: \"Send\""), &json!({})), Decision::Queue { .. }));
        assert_eq!(decide(true, RunOrigin::Local, "ask_user", None, &json!({"question": "x"})), Decision::Run);
        assert_eq!(decide(true, RunOrigin::Phone, "press", Some("Send"), &json!({})), Decision::Run);
    }

    #[test]
    fn away_queues_questions_and_risky_steps() {
        let d = decide(true, SCHED, "ask_user", None, &json!({"question": "Which folder?"}));
        assert_eq!(d, Decision::Queue { question: "Which folder?".into(), reason: "Needs your answer".into() });
        let d = decide(true, SCHED, "press", Some("Press Send"), &json!({}));
        assert!(matches!(d, Decision::Queue { ref question, .. } if question.contains("Press Send")));
        assert!(matches!(decide(true, SCHED, "ask_user", None, &json!({})), Decision::Queue { .. }));
    }

    #[test]
    fn away_skips_drawings_but_not_normal_work() {
        assert!(matches!(decide(true, SCHED, "draw_circle", None, &json!({})), Decision::Skip { .. }));
        assert!(matches!(decide(true, SCHED, "say_bubble", None, &json!({})), Decision::Skip { .. }));
        for t in ["press", "set_text", "bridge", "done", "say", "remember", "wait"] {
            assert_eq!(decide(true, SCHED, t, None, &json!({})), Decision::Run, "{t}");
        }
    }

    #[test]
    fn lock_flag_is_read_from_ioreg() {
        let locked = r#"    | |   "IOConsoleUsers" = ({"kCGSSessionOnConsoleKey"=Yes,"CGSSessionScreenIsLocked"=Yes,"kCGSSessionUserNameKey"="me"})"#;
        let open = r#"    | |   "IOConsoleUsers" = ({"kCGSSessionOnConsoleKey"=Yes,"kCGSSessionUserNameKey"="me"})"#;
        assert!(locked_from_ioreg(locked));
        assert!(!locked_from_ioreg(open));
        assert!(!locked_from_ioreg(""));
    }
}
