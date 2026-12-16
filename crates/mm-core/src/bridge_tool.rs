//! The `bridge{app, action, args}` tool: glue between the agent and `mm-bridge`.

use mm_bridge::{BridgeError, Opts, Runner};
use serde_json::Value;

pub struct BridgeReply {
    pub ok: bool,
    pub text: String,
    /// The screen probably changed: stop the current batch.
    pub stop_batch: bool,
    /// macOS Automation permission was refused for this app (`app` is its name).
    pub denied_app: Option<String>,
}

fn fail(e: &BridgeError) -> BridgeReply {
    let text = match e.code {
        "automation_denied" => format!("automation_denied: {} Use the click-based way instead.", e.message),
        "bad_args" | "unknown_app" | "unknown_action" => format!("{}: {}. Check the bridge catalogue in your instructions.", e.code, e.message),
        _ => format!("{}: {}", e.code, e.message),
    };
    BridgeReply { ok: false, text, stop_batch: false, denied_app: None }
}

/// Run (or, in practice mode, only describe) one bridge call.
pub fn run(args: &Value, practice: bool, activate: bool, runner: &dyn Runner, cancelled: &(dyn Fn() -> bool + Sync)) -> BridgeReply {
    let app = args["app"].as_str().unwrap_or("");
    let action = args["action"].as_str().unwrap_or("");
    let opts = Opts { activate };
    if practice {
        return match mm_bridge::plan(app, action, &args["args"], opts) {
            Ok(p) => BridgeReply { ok: true, text: format!("Practice mode: would {}. Nothing was run.", lowercase_first(&p.describe)), stop_batch: false, denied_app: None },
            Err(e) => fail(&e),
        };
    }
    match mm_bridge::execute(runner, app, action, &args["args"], opts, cancelled) {
        Ok((p, out)) => {
            let out = crate::tools::short(out.trim(), 4000);
            let text = if out.is_empty() { format!("Done: {}.", lowercase_first(&p.describe)) } else { out };
            BridgeReply { ok: true, text, stop_batch: p.changes_ui, denied_app: None }
        }
        Err(e) => {
            let mut r = fail(&e);
            if e.code == "automation_denied" {
                r.denied_app = Some(app.to_string());
            }
            r
        }
    }
}

fn lowercase_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mm_bridge::runner::MockRunner;
    use serde_json::json;

    #[test]
    fn runs_and_returns_output() {
        let r = MockRunner::replying(Ok("Song - Artist (playing)".into()));
        let out = run(&json!({"app": "music", "action": "now_playing"}), false, true, &r, &|| false);
        assert!(out.ok && out.text == "Song - Artist (playing)");
        assert_eq!(r.calls().len(), 1);
    }

    #[test]
    fn empty_output_gets_a_done_line_and_ui_flag() {
        let r = MockRunner::default();
        let out = run(&json!({"app": "mail", "action": "compose", "args": {"to": "a@b.c", "subject": "Hi"}}), false, true, &r, &|| false);
        assert!(out.ok && out.text.starts_with("Done: write an email"), "{}", out.text);
        assert!(out.stop_batch);
        assert!(r.calls()[0].source().contains("a@b.c"));
        assert!(!r.calls()[0].source().contains("send"));
    }

    #[test]
    fn practice_mode_is_a_dry_run() {
        let r = MockRunner::default();
        let out = run(&json!({"app": "finder", "action": "trash", "args": {"path": "/Users/me/Desktop/x.txt"}}), true, true, &r, &|| false);
        assert!(out.ok && out.text.starts_with("Practice mode: would move"), "{}", out.text);
        assert!(r.calls().is_empty(), "practice must not run anything");
    }

    #[test]
    fn practice_mode_still_reports_bad_calls() {
        let r = MockRunner::default();
        assert!(!run(&json!({"app": "mail", "action": "compose", "args": {}}), true, true, &r, &|| false).ok);
    }

    #[test]
    fn denied_maps_to_friendly_error_code() {
        let r = MockRunner::replying(Err(BridgeError::new("automation_denied", "x")));
        let out = run(&json!({"app": "mail", "action": "compose", "args": {"subject": "s"}}), false, true, &r, &|| false);
        assert!(!out.ok);
        assert!(out.text.starts_with("automation_denied:"), "{}", out.text);
        assert!(out.text.contains("click"));
        assert_eq!(out.denied_app.as_deref(), Some("mail"));
    }

    #[test]
    fn unknown_things_are_errors_not_panics() {
        let r = MockRunner::default();
        assert!(!run(&json!({}), false, true, &r, &|| false).ok);
        assert!(!run(&json!({"app": "x", "action": "y"}), false, true, &r, &|| false).ok);
        assert!(r.calls().is_empty());
    }
}
