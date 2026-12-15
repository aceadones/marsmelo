//! The tools the brain can call, and which ones need a pause first.

use mm_models::ToolSpec;
use serde_json::{Value, json};

fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec { name: name.into(), description: description.into(), parameters }
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

pub fn builtin_tools(can_delegate: bool) -> Vec<ToolSpec> {
    let mut t = vec![
        spec("press", "Press a button, link, menu item, checkbox, tab or row by its [id] from the screen list.",
             obj(json!({"id": {"type": "integer"}}), &["id"])),
        spec("set_text", "Replace the text in a text field or text area [id]. Prefer this over clicking and typing.",
             obj(json!({"id": {"type": "integer"}, "text": {"type": "string"}}), &["id", "text"])),
        spec("click", "Move the pointer to element [id] and click it with the real mouse. Use when press did not work.",
             obj(json!({"id": {"type": "integer"}, "double": {"type": "boolean"}, "right": {"type": "boolean"}}), &["id"])),
        spec("click_at", "Click at screen coordinates (points). Only after find_on_screen gave you coordinates.",
             obj(json!({"x": {"type": "number"}, "y": {"type": "number"}, "double": {"type": "boolean"}}), &["x", "y"])),
        spec("type_text", "Type text into whatever has keyboard focus. Use \\n for Return.",
             obj(json!({"text": {"type": "string"}}), &["text"])),
        spec("key", "Press a keyboard shortcut, e.g. \"cmd+n\", \"return\", \"cmd+shift+t\", \"esc\", \"tab\".",
             obj(json!({"combo": {"type": "string"}}), &["combo"])),
        spec("scroll", "Scroll the front window.",
             obj(json!({"direction": {"type": "string", "enum": ["up", "down", "left", "right"]}, "amount": {"type": "integer", "minimum": 1, "maximum": 10}}), &["direction"])),
        spec("open_app", "Open or switch to an app by name, e.g. \"Mail\", \"Safari\", \"Finder\", \"System Settings\".",
             obj(json!({"name": {"type": "string"}}), &["name"])),
        spec("open_url", "Open a web address in the default browser.",
             obj(json!({"url": {"type": "string"}}), &["url"])),
        spec("wait", "Wait for the app to catch up (max 5 seconds).",
             obj(json!({"seconds": {"type": "number"}}), &["seconds"])),
        spec("find_on_screen", "When the element you need is not in the list (canvas, game, web image), describe it and get its screen coordinates from a screenshot.",
             obj(json!({"description": {"type": "string"}}), &["description"])),
        spec("say", "Show a short message to the person on screen (a tip, an answer, progress).",
             obj(json!({"text": {"type": "string"}}), &["text"])),
        spec("remember", "Save a lasting fact: kind \"user\" for facts about the person (name, preferences, who people are), \"note\" for how an app or workflow works.",
             obj(json!({"kind": {"type": "string", "enum": ["user", "note"]}, "content": {"type": "string"}}), &["kind", "content"])),
        spec("ask_user", "Ask the person one short question when you truly cannot continue without them.",
             obj(json!({"question": {"type": "string"}}), &["question"])),
        spec("done", "Finish the task. Summary in one short sentence of what you did.",
             obj(json!({"summary": {"type": "string"}}), &["summary"])),
    ];
    if can_delegate {
        t.push(spec(
            "delegate",
            "Hand a long or coding task to a coding agent on this Mac (codex = ChatGPT plan, claude = Claude Code). Returns its final answer.",
            obj(json!({"agent": {"type": "string", "enum": ["codex", "claude"]}, "task": {"type": "string"}, "folder": {"type": "string"}}), &["agent", "task"]),
        ));
    }
    t
}

const RISKY_WORDS: &[&str] = &[
    "send", "delete", "remove", "erase", "trash", "buy", "purchase", "pay", "checkout", "check out", "order",
    "post", "publish", "tweet", "submit", "transfer", "confirm", "sign out", "log out", "unsubscribe",
    "empty", "format", "uninstall", "reply all", "forward", "share", "book", "subscribe", "accept",
];

/// Why an action needs a pause before it runs (None = safe).
pub fn risk(tool: &str, args: &Value, label: Option<&str>) -> Option<String> {
    let label_l = label.unwrap_or("").to_lowercase();
    let word_hit = |s: &str| {
        let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let joined = format!(" {} ", words.join(" "));
        RISKY_WORDS.iter().find(|w| joined.contains(&format!(" {w} ")))
    };
    match tool {
        "press" | "click" | "click_at" => word_hit(&label_l).map(|w| format!("This will {w}: \"{}\"", label.unwrap_or(""))),
        "key" => {
            let c = normalize_combo(args["combo"].as_str().unwrap_or(""));
            match c.as_str() {
                "cmd+return" | "cmd+enter" | "cmd+shift+d" => Some("This shortcut usually sends a message".into()),
                "cmd+delete" | "cmd+backspace" | "cmd+shift+delete" => Some("This shortcut deletes".into()),
                "cmd+q" => Some("This quits the app".into()),
                _ => None,
            }
        }
        "delegate" if args["agent"].is_string() => Some("This hands the task to a coding agent on your Mac".into()),
        _ => None,
    }
}

/// "Command + Shift + D" -> "cmd+shift+d", "cmd+enter" -> "cmd+return".
pub fn normalize_combo(c: &str) -> String {
    c.to_lowercase()
        .split('+')
        .map(|p| match p.trim() {
            "command" | "⌘" | "meta" | "super" => "cmd",
            "option" | "⌥" | "opt" => "alt",
            "control" | "⌃" => "ctrl",
            "enter" => "return",
            "backspace" => "delete",
            other => other,
        }
        .to_string())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

/// Human label for a step, shown in the step list.
pub fn describe(tool: &str, args: &Value, label: Option<&str>) -> String {
    let l = label.map(|l| format!("\"{l}\"")).unwrap_or_else(|| format!("[{}]", args["id"]));
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    match tool {
        "press" => format!("Press {l}"),
        "click" => format!("Click {l}"),
        "click_at" => format!("Click at {:.0}, {:.0}", args["x"].as_f64().unwrap_or(0.0), args["y"].as_f64().unwrap_or(0.0)),
        "set_text" => format!("Fill {l} with \"{}\"", short(&s("text"), 40)),
        "type_text" => format!("Type \"{}\"", short(&s("text"), 40)),
        "key" => format!("Press {}", s("combo")),
        "scroll" => format!("Scroll {}", s("direction")),
        "open_app" => format!("Open {}", s("name")),
        "open_url" => format!("Go to {}", s("url")),
        "wait" => format!("Wait {}s", args["seconds"]),
        "find_on_screen" => format!("Look for {}", s("description")),
        "say" => short(&s("text"), 60),
        "remember" => format!("Remember: {}", short(&s("content"), 50)),
        "ask_user" => format!("Ask: {}", s("question")),
        "done" => "Done".into(),
        "delegate" => format!("Hand to {}: {}", s("agent"), short(&s("task"), 40)),
        other => format!("{other} {}", short(&args.to_string(), 50)),
    }
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn risky_labels() {
        assert!(risk("press", &json!({}), Some("Send")).is_some());
        assert!(risk("press", &json!({}), Some("Move to Trash")).is_some());
        assert!(risk("press", &json!({}), Some("New Message")).is_none());
        assert!(risk("press", &json!({}), Some("Sender details")).is_none());
        assert!(risk("key", &json!({"combo": "cmd+return"}), None).is_some());
        assert!(risk("key", &json!({"combo": "Command + Shift + D"}), None).is_some());
        assert!(risk("key", &json!({"combo": "cmd + enter"}), None).is_some());
        assert!(risk("click_at", &json!({"x": 1, "y": 2}), Some("Send")).is_some());
        assert!(risk("type_text", &json!({"text": "send it"}), None).is_none());
    }
}
