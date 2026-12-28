//! Half a request. Speech is cut off now and then ("Turn off", "go to", "I'm feeling very"), and a model
//! handed half a sentence does something anyway: "Turn off" once ended a screen share and muted a meeting.
//! These are caught here, before anything runs, and answered with the one question that is missing.

/// Requests that name no thing to act on, and what to ask back.
const NEEDS_A_THING: &[(&str, &str)] = &[
    ("turn off", "Turn off what?"), ("turn on", "Turn on what?"), ("switch off", "Switch off what?"), ("switch on", "Switch on what?"),
    ("switch to", "Switch to what?"), ("go to", "Go to what?"), ("go into", "Go into what?"), ("take me to", "Take you where?"),
    ("open", "Open what?"), ("open up", "Open what?"), ("launch", "Open what?"), ("start", "Start what?"), ("close the", "Close what?"), ("quit the", "Quit what?"),
    ("search for", "Search for what?"), ("look for", "Look for what?"), ("search", "Search for what?"), ("find", "Find what?"), ("play the", "Play what?"),
    ("type", "Type what?"), ("write", "Write what?"), ("send", "Send what?"), ("send a", "Send what?"), ("delete", "Delete what?"), ("remove", "Remove what?"),
    ("create", "Create what?"), ("create a", "Create what?"), ("make", "Make what?"), ("make a", "Make what?"), ("add", "Add what?"), ("add a", "Add what?"),
    ("click", "Click what?"), ("click on", "Click what?"), ("press", "Press what?"), ("press on", "Press what?"), ("tap", "Press what?"), ("tap on", "Press what?"),
    ("change", "Change what?"), ("change the", "Change what?"), ("set", "Set what?"), ("set the", "Set what?"), ("move", "Move what?"), ("move the", "Move what?"),
    ("download", "Download what?"), ("install", "Install what?"), ("message", "Message who?"), ("text", "Text who?"), ("call", "Call who?"), ("reply to", "Reply to who?"),
    ("show me", "Show you what?"), ("tell me", "Tell you what?"), ("ask", "Ask what?"), ("turn", "Turn what?"), ("switch", "Switch what?"), ("schedule", "Schedule what?"),
    ("remind me", "Remind you of what?"), ("remind me to", "Remind you to do what?"), ("share", "Share what?"), ("book", "Book what?"), ("buy", "Buy what?"), ("order", "Order what?"),
];

const FRONT: &[&str] = &["hey", "hi", "ok", "okay", "so", "and", "then", "now", "um", "uh", "bro", "please", "just", "can", "could", "you", "will", "would", "also", "marsmelo", "marshmallow", "mellow"];
const BACK: &[&str] = &["please", "bro", "um", "uh", "for", "me", "now"];

/// The question to ask back when a request is only its beginning. None: it is a request.
pub fn question(task: &str) -> Option<String> {
    let lower = task.to_lowercase().replace(['’', '‘'], "'");
    let mut w: Vec<&str> = lower.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|x| !x.is_empty()).collect();
    while w.len() > 1 && FRONT.contains(&w[0]) {
        w.remove(0);
    }
    // "show me" and "for me" both end in "me": only take an ending off when a whole request is left.
    let said = w.join(" ");
    if let Some((_, q)) = NEEDS_A_THING.iter().find(|(p, _)| *p == said) {
        return Some((*q).into());
    }
    while w.len() > 1 && BACK.contains(w.last().unwrap()) {
        w.pop();
    }
    let said = w.join(" ");
    if let Some((_, q)) = NEEDS_A_THING.iter().find(|(p, _)| *p == said) {
        return Some((*q).into());
    }
    // "I'm feeling very", "I want to go to the": a sentence that stops before its point.
    const HANGS: &[&str] = &["very", "really", "the", "a", "an", "to", "my", "your", "into", "from", "with", "of", "because", "than", "called", "named", "and", "or", "is", "are"];
    let hanging = w.last().is_some_and(|l| HANGS.contains(l));
    if hanging && w.len() <= 7 && !matches!(w[..], ["and"] | ["or"]) {
        return Some(format!("I only caught \"{}\". What comes next?", task.trim().trim_end_matches(['.', '…'])));
    }
    None
}

/// The rest of an earlier half: "Turn off" and then "the wifi" is one request. Anything that already
/// reads as its own request replaces the half instead.
pub fn joined(half: &str, next: &str) -> String {
    const STARTS: &[&str] = &["open", "go", "close", "play", "type", "write", "search", "stop", "cancel", "never", "no", "turn", "switch", "make", "create", "show", "what", "where", "who", "how", "quit", "send", "delete", "i", "can", "could", "please", "find", "click", "press", "nothing", "forget"];
    let first = next.trim().to_lowercase();
    let first = first.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_string();
    if STARTS.contains(&first.as_str()) {
        return next.trim().to_string();
    }
    format!("{} {}", half.trim().trim_end_matches(['.', '…', ',']), next.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_request_is_asked_about_instead_of_guessed() {
        assert_eq!(question("Turn off").as_deref(), Some("Turn off what?"));
        assert_eq!(question("Go to").as_deref(), Some("Go to what?"));
        assert_eq!(question("hey can you open").as_deref(), Some("Open what?"));
        assert_eq!(question("Create a").as_deref(), Some("Create what?"));
        assert_eq!(question("show me").as_deref(), Some("Show you what?"));
        assert_eq!(question("I'm feeling very").as_deref(), Some("I only caught \"I'm feeling very\". What comes next?"));
        assert!(question("I want to go to the").is_some());
    }

    #[test]
    fn whole_requests_run() {
        for t in [
            "turn off the wifi", "open Claude", "Pause", "close", "Light mode", "go back", "stop", "play", "undo", "Apple Music", "search for cats",
            "what is this", "scroll down", "new tab", "turn it off", "type hello", "zoom in", "log in", "make it bigger", "create a new session",
            "send it", "who is this for", "find my phone",
        ] {
            assert_eq!(question(t), None, "{t}");
        }
    }

    #[test]
    fn the_second_half_completes_the_first() {
        assert_eq!(joined("Turn off", "the wifi"), "Turn off the wifi");
        assert_eq!(joined("Go to.", "youtube.com"), "Go to youtube.com");
        assert_eq!(joined("Turn off", "open Safari"), "open Safari");
        assert_eq!(joined("Turn off", "never mind"), "never mind");
    }
}
