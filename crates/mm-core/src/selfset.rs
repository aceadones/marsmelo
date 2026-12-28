//! Requests about Marsmelo itself ("make the pill red", "talk slower", "dark mode for Marsmelo"),
//! handled on this Mac with no model. Marsmelo cannot see or click its own windows, so without
//! this the model could only say it is unable to.
//!
//! Only looks, voice and ways of working change here. Nothing that loosens safety (asking before risky
//! steps, where requests go, keys, remote access) can be changed by a spoken or typed request: for those
//! Marsmelo opens the page with the switch.

use crate::events::{Event, RunStatus};
use crate::speech::SpeakReplies;

use crate::{Mode, Reservation, RunOrigin, Runtime, Settings, wake};
use anyhow::Result;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum SelfChange {
    /// "#rrggbb", or empty for the default look; plus the colour's name for the reply.
    PillColor { hex: String, name: String },
    Theme(String),
    Speak(SpeakReplies),
    /// Change the speaking speed by this much (1.0 = normal).
    RateBy(f32),
    /// The wake phrase: on or off, and the phrase when one was named.
    Wake(bool, Option<String>),
    /// Work in the background, or with the visible cursor.
    Mode(Mode),
    /// Show one of Marsmelo's own pages.
    Open(&'static str),
}

/// What people call Marsmelo's own pages, and the name the window knows them by.
const PAGES: &[(&[&str], &str)] = &[
    (&["settings", "preferences", "options"], "settings"),
    (&["memory", "memories"], "memory"),
    (&["plugins", "plugin", "connectors", "connections"], "connectors"),
    (&["bots", "bot"], "bots"),
    (&["usage", "spending", "costs"], "usage"),
    (&["routines", "routine", "schedule", "schedules"], "routines"),
    (&["timeline", "history"], "timeline"),
    (&["chats", "chat", "home"], "home"),
];

/// "Open your settings", "show me marsmelo's memory page".
fn page(w: &[String]) -> Option<&'static str> {
    const OTHER: &[&str] = &["open", "show", "go", "to", "take", "me", "the", "page", "please", "can", "you", "your", "marsmelo", "marsmelo's", "marshmallow", "my", "in", "up", "bring", "window", "tab"];
    let own = has(w, &["your", "marsmelo", "marsmelo's", "marshmallow"]);
    if !own || !has(w, &["open", "show", "go", "take", "bring"]) {
        return None;
    }
    let (named, rest): (Vec<_>, Vec<_>) = w.iter().map(String::as_str).partition(|x| PAGES.iter().any(|(n, _)| n.contains(x)));
    if named.len() != 1 || !rest.iter().all(|x| OTHER.contains(x)) {
        return None;
    }
    PAGES.iter().find(|(n, _)| n.contains(&named[0])).map(|(_, p)| *p)
}

const COLORS: &[(&str, &str)] = &[
    ("red", "#e5484d"), ("orange", "#f76b15"), ("yellow", "#ffc53d"), ("gold", "#e2a336"), ("green", "#30a46c"),
    ("mint", "#3dd68c"), ("teal", "#12a594"), ("cyan", "#00a2c7"), ("blue", "#1f63e0"), ("navy", "#1b2a5e"),
    ("purple", "#8e4ec6"), ("violet", "#6e56cf"), ("lavender", "#b4a7e8"), ("pink", "#e93d82"), ("rose", "#f0577b"),
    ("brown", "#a0714f"), ("black", "#111111"), ("white", "#f5f5f5"), ("grey", "#8b8d98"), ("gray", "#8b8d98"),
    ("silver", "#c2c5cc"),
];

const ME: &[&str] = &["pill", "island", "bar", "capsule", "bubble", "marsmelo", "marshmallow", "your", "yourself", "app's"];

/// Every other word such a request may hold. One word outside these lists and it is a task that only
/// happens to share words with one ("make a red logo for marsmelo", "tell Sam to talk to me tomorrow").
const FILLER: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "into", "my", "me", "you", "it", "its", "is", "be", "i", "i'd", "want", "like", "please", "pls", "can",
    "could", "would", "will", "hey", "ok", "okay", "now", "again", "back", "just", "bit", "little", "more", "much", "too", "so", "bro", "man", "dude",
    "for", "from", "this", "that", "and", "color", "colour", "make", "turn", "paint", "set", "change", "tint", "switch", "put", "use", "go", "give",
    "default", "normal", "original", "reset", "light", "sky", "dark", "mode", "theme", "look", "appearance", "system", "auto", "automatic",
    "app", "window", "background", "off", "don't", "dont", "do", "not", "no", "stop", "quiet", "mute", "unmute", "silent", "shut", "up", "less", "yapping",
    "talk", "talking", "speak", "speaking", "voice", "read", "replies", "reply", "faster", "quicker", "slower", "slowly", "when", "with",
    "from", "anymore", "any", "ever", "never", "text", "only", "aloud", "loud", "out", "answer", "answers", "answering", "replying", "instead", "should",
    "visual", "work", "working", "run", "stay", "keep", "loudly", "silently", "silence", "sound", "sounds", "speech", "words", "by", "using",
];

fn only_about_me(w: &[String]) -> bool {
    w.iter().all(|x| {
        let x = x.as_str();
        x.starts_with('#') || ME.contains(&x) || FILLER.contains(&x) || COLORS.iter().any(|(n, _)| *n == x)
    })
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '#' || c == '\''))
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn has(w: &[String], any: &[&str]) -> bool {
    w.iter().any(|x| any.contains(&x.as_str()))
}

fn phrase(w: &[String], p: &str) -> bool {
    let p: Vec<&str> = p.split(' ').collect();
    w.windows(p.len()).any(|win| win.iter().zip(&p).all(|(a, b)| a == b))
}

/// Is this a request to change Marsmelo's own look or voice? `None` means it is not about Marsmelo.
pub fn parse(text: &str) -> Option<SelfChange> {
    if let Some((on, phrase)) = wake::parse(text) {
        return Some(SelfChange::Wake(on, phrase));
    }
    let w = words(&text.replace('’', "'"));
    if let Some(p) = page(&w) {
        return Some(SelfChange::Open(p));
    }
    if w.is_empty() || w.len() > 14 || !only_about_me(&w) {
        return None;
    }
    let about_me = has(&w, ME);
    // Colour of the pill / island / bar.
    if about_me && (has(&w, &["color", "colour", "make", "turn", "paint", "set", "change", "tint"])) {
        if has(&w, &["default", "normal", "original", "reset"]) && has(&w, &["color", "colour"]) {
            return Some(SelfChange::PillColor { hex: String::new(), name: "the default".into() });
        }
        let light = phrase(&w, "light blue") || phrase(&w, "sky blue") || w.iter().any(|x| x == "sky");
        if light {
            return Some(SelfChange::PillColor { hex: "#7cc4fa".into(), name: "sky blue".into() });
        }
        if let Some(hex) = w.iter().find(|x| x.len() == 7 && x.starts_with('#') && x[1..].chars().all(|c| c.is_ascii_hexdigit())) {
            return Some(SelfChange::PillColor { hex: hex.clone(), name: hex.clone() });
        }
        if let Some((name, hex)) = COLORS.iter().find(|(n, _)| w.iter().any(|x| x == n)) {
            return Some(SelfChange::PillColor { hex: (*hex).into(), name: (*name).into() });
        }
    }
    // Theme, only when it is clearly Marsmelo's ("dark mode" alone may mean the Mac's).
    if about_me || has(&w, &["app"]) {
        let theme_word = has(&w, &["mode", "theme", "look", "appearance"]);
        if theme_word && w.iter().any(|x| x == "dark") {
            return Some(SelfChange::Theme("dark".into()));
        }
        if theme_word && w.iter().any(|x| x == "light") && !phrase(&w, "light blue") {
            return Some(SelfChange::Theme("light".into()));
        }
        if theme_word && has(&w, &["system", "auto", "automatic"]) {
            return Some(SelfChange::Theme("system".into()));
        }
    }
    // Way of working.
    if has(&w, &["mode"]) && !has(&w, &["dark", "light"]) {
        if has(&w, &["background"]) {
            return Some(SelfChange::Mode(Mode::Background));
        }
        if has(&w, &["visual"]) {
            return Some(SelfChange::Mode(Mode::Visual));
        }
    }
    // Voice.
    let quiet = ["never speak", "never talk", "no voice", "without voice", "don't reply by voice", "don't reply with voice", "don't reply in voice", "dont reply in voice",
        "do not reply in voice", "do not speak", "stop replying in voice", "stop replying with voice", "stop answering in voice", "reply in text", "reply with text",
        "answer in text", "answer with text", "text only", "turn off voice", "turn off speech", "turn off the voice", "don't answer in voice", "don't read out", "keep quiet", "stay quiet", "stay silent","be quiet", "don't talk", "dont talk", "do not talk", "stop talking back", "turn off your voice", "mute your voice",
        "no talking", "don't speak", "dont speak", "stop speaking", "silent mode", "talk less", "stop yapping", "shut up"];
    if quiet.iter().any(|p| phrase(&w, p)) && !has(&w, &["call"]) {
        return Some(SelfChange::Speak(SpeakReplies::Off));
    }
    let talk = ["reply in voice", "reply with voice", "answer in voice", "answer with voice", "reply out loud", "answer out loud", "answer aloud", "turn on voice", "speak again", "talk again", "turn on the voice", "talk to me", "turn on your voice", "unmute your voice", "speak to me", "talk back", "speak your replies", "read replies"];
    if talk.iter().any(|p| phrase(&w, p)) && !w.iter().any(|x| x == "stop") {
        return Some(SelfChange::Speak(SpeakReplies::WhenAsked));
    }
    let speech = has(&w, &["talk", "speak", "speaking", "talking", "voice"]);
    if speech && has(&w, &["faster", "quicker"]) {
        return Some(SelfChange::RateBy(0.2));
    }
    if speech && has(&w, &["slower", "slowly"]) {
        return Some(SelfChange::RateBy(-0.2));
    }
    None
}

impl SelfChange {
    /// Change the settings; returns what to tell the person.
    pub fn apply(&self, s: &mut Settings) -> String {
        match self {
            SelfChange::PillColor { hex, name } => {
                s.pill_color = hex.clone();
                if hex.is_empty() { "Pill colour back to the default.".into() } else { format!("Pill colour: {name}.") }
            }
            SelfChange::Theme(t) => {
                s.theme = t.clone();
                format!("Theme: {t}.")
            }
            SelfChange::Speak(m) => {
                s.speak_replies = *m;
                if *m == SpeakReplies::Off {
                    s.call_speak_replies = false;
                    "Quiet: I won't talk back.".into()
                } else {
                    s.call_speak_replies = true;
                    "I'll talk back when you speak to me.".into()
                }
            }
            SelfChange::RateBy(d) => {
                s.speech_rate = ((s.speech_rate + d) * 10.0).round().clamp(5.0, 20.0) / 10.0;
                format!("Speaking speed: {:.1}×.", s.speech_rate)
            }
            SelfChange::Wake(false, _) => {
                s.wake = false;
                "The wake phrase is off.".into()
            }
            SelfChange::Wake(true, phrase) => {
                if let Some(p) = phrase {
                    match wake::tidy(p) {
                        Ok(p) => s.wake_phrase = p,
                        Err(why) => return why.into(),
                    }
                }
                s.wake = true;
                format!("Say “{}” and I'll listen.", s.wake_phrase)
            }
            SelfChange::Mode(m) => {
                s.mode = *m;
                match m {
                    Mode::Background => "Background mode: I work inside the app and leave your mouse alone.".into(),
                    Mode::Visual => "Visual mode: you'll see the cursor do the work.".into(),
                }
            }
            SelfChange::Open(_) => String::new(),
        }
    }
}

/// The settings a model may change with `set_setting`, when a request does not match the phrases above.
/// It reads other people's text on the screen, so nothing here can loosen safety, spend more or start
/// listening. Returns what to tell the person.
pub fn set_by_name(s: &mut Settings, name: &str, value: &str) -> Result<String, String> {
    let v = value.trim().to_lowercase();
    let on = match v.as_str() {
        "on" | "true" | "yes" => Some(true),
        "off" | "false" | "no" => Some(false),
        _ => None,
    };
    let change = match name.trim() {
        "theme" if matches!(v.as_str(), "dark" | "light" | "system") => SelfChange::Theme(v),
        "pill_color" if matches!(v.as_str(), "" | "default" | "none") => SelfChange::PillColor { hex: String::new(), name: "the default".into() },
        "pill_color" => {
            let hex = COLORS.iter().find(|(n, _)| *n == v).map(|(_, h)| h.to_string()).or_else(|| {
                (v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit())).then(|| v.clone())
            });
            SelfChange::PillColor { hex: hex.ok_or("pill_color takes a colour name or #rrggbb")?, name: v }
        }
        "spoken_replies" => SelfChange::Speak(if on.ok_or("on or off")? { SpeakReplies::WhenAsked } else { SpeakReplies::Off }),
        "speaking_speed" => {
            let to: f32 = v.trim_end_matches(['x', '×']).parse().map_err(|_| "speaking_speed takes a number from 0.5 to 2")?;
            SelfChange::RateBy(to - s.speech_rate)
        }
        "mode" => SelfChange::Mode(Mode::parse(&v).ok_or("mode is background or visual")?),
        "wake_phrase" if on == Some(false) => SelfChange::Wake(false, None),
        "notifications" => {
            s.notify = on.ok_or("on or off")?;
            return Ok(format!("Notifications are {}.", if s.notify { "on" } else { "off" }));
        }
        "always_ask" if on == Some(true) => {
            s.always_ask = true;
            return Ok("I'll wait for your OK before every risky step.".into());
        }
        "local_only" if on == Some(true) => {
            s.local_only = true;
            return Ok("I'll only use models on this computer.".into());
        }
        other => return Err(format!("{other} = {value} cannot be changed from here. Use open_page with \"settings\" and tell the person which switch it is.")),
    };
    Ok(change.apply(s))
}

/// Page names `open_page` accepts.
pub fn known_page(name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase();
    PAGES.iter().find(|(names, p)| *p == n || names.contains(&n.as_str())).map(|(_, p)| *p)
}

impl Runtime {
    pub(crate) async fn run_self_change(self: &Arc<Self>, origin: RunOrigin, reservation: Reservation, change: SelfChange, task: &str, chat_id: Option<i64>, emit: crate::agent::Emit) -> Result<crate::agent::Outcome> {
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        let mut s = self.settings();
        let here = matches!(origin, RunOrigin::Local | RunOrigin::Webview);
        let summary = match &change {
            // A message from a phone or a chat app must not switch on a microphone in someone's room.
            SelfChange::Wake(true, _) if !here => "The wake phrase can only be turned on at the computer itself.".into(),
            SelfChange::Open(page) if here => {
                emit(Event::OpenPage { page: (*page).into() });
                "Here it is.".to_string()
            }
            SelfChange::Open(_) => "That page opens on the computer itself.".into(),
            _ => {
                let said = change.apply(&mut s);
                self.save_settings(&s)?;
                emit(Event::SettingsChanged);
                said
            }
        };
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": "done", "steps": 0, "cost_usd": 0.0, "ms": 0, "instant": "settings"});
            let _ = self.store.add_message(c, "assistant", &summary, Some(&meta));
        }
        let _ = self.store.finish_run(run_id, "done", &summary, 0, 0.0, 0, 0);
        emit(Event::Finished { run_id, status: RunStatus::Done, summary: summary.clone(), steps: 0, cost_usd: 0.0, ms: 0 });
        Ok(crate::agent::Outcome { status: RunStatus::Done, summary, steps: 0, usage: Default::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(t: &str) -> Option<String> {
        match parse(t) {
            Some(SelfChange::PillColor { hex, .. }) => Some(hex),
            _ => None,
        }
    }

    #[test]
    fn pill_colour_requests() {
        assert_eq!(color("change the pill color to red").as_deref(), Some("#e5484d"));
        assert_eq!(color("make the pill purple").as_deref(), Some("#8e4ec6"));
        assert_eq!(color("can you change your colour to light blue").as_deref(), Some("#7cc4fa"));
        assert_eq!(color("set the island color to #12ab34").as_deref(), Some("#12ab34"));
        assert_eq!(color("reset the pill color to default").as_deref(), Some(""));
        assert_eq!(color("change the background color of this slide to red"), None, "not about Marsmelo");
        assert_eq!(color("make the text red"), None);
    }

    #[test]
    fn a_task_that_shares_words_is_still_a_task() {
        for t in [
            "make a red logo for marsmelo",
            "set the bar chart color to blue",
            "change your email signature color to green",
            "tell Sam to talk to me tomorrow",
            "message Priya don't talk to him",
            "text Ravi shut up haha",
            "write a note about how to speak faster",
        ] {
            assert_eq!(parse(t), None, "{t}");
        }
        assert_eq!(parse("could you please speak a little slower"), Some(SelfChange::RateBy(-0.2)));
        assert_eq!(parse("make the marsmelo app window dark mode"), Some(SelfChange::Theme("dark".into())));
    }

    #[test]
    fn theme_and_voice() {
        assert_eq!(parse("switch marsmelo to dark mode"), Some(SelfChange::Theme("dark".into())));
        assert_eq!(parse("turn on dark mode"), None, "that is the whole Mac (an instant command)");
        for t in ["don't speak from now on", "don’t speak from now", "stop replying in voice", "reply in text only please", "never speak again", "no voice please"] {
            assert_eq!(parse(t), Some(SelfChange::Speak(SpeakReplies::Off)), "{t}");
        }
        assert_eq!(parse("reply in voice"), Some(SelfChange::Speak(SpeakReplies::WhenAsked)));
        assert_eq!(parse("work in background mode"), Some(SelfChange::Mode(Mode::Background)));
        assert_eq!(parse("switch to visual mode"), Some(SelfChange::Mode(Mode::Visual)));
        assert_eq!(parse("wake up when I say hey mars"), Some(SelfChange::Wake(true, Some("hey mars".into()))));
        assert_eq!(parse("open your settings"), Some(SelfChange::Open("settings")));
        assert_eq!(parse("show me marsmelo's memory page"), Some(SelfChange::Open("memory")));
        for t in ["open settings", "open the chat with Sam", "open your email", "reply to Sam in text only", "work on the visual design"] {
            assert_eq!(parse(t), None, "{t}");
        }
        assert_eq!(parse("be quiet"), Some(SelfChange::Speak(SpeakReplies::Off)));
        assert_eq!(parse("stop yapping bro"), Some(SelfChange::Speak(SpeakReplies::Off)));
        assert_eq!(parse("talk to me again"), Some(SelfChange::Speak(SpeakReplies::WhenAsked)));
        assert_eq!(parse("talk a bit faster"), Some(SelfChange::RateBy(0.2)));
        assert_eq!(parse("open spotify"), None);
    }

    #[test]
    fn a_model_cannot_loosen_anything() {
        let mut s = Settings::default();
        assert!(set_by_name(&mut s, "theme", "dark").is_ok() && s.theme == "dark");
        assert!(set_by_name(&mut s, "speaking_speed", "1.4").is_ok() && s.speech_rate == 1.4);
        assert!(set_by_name(&mut s, "always_ask", "on").is_ok() && s.always_ask);
        let before = serde_json::to_string(&s).unwrap();
        for (n, v) in [("always_ask", "off"), ("local_only", "off"), ("wake_phrase", "on"), ("wake_phrase", "hey you there"), ("confirm_seconds", "0"), ("remote_enabled", "on"), ("base_url", "http://x"), ("takeover", "off")] {
            assert!(set_by_name(&mut s, n, v).is_err(), "{n}={v}");
        }
        assert_eq!(serde_json::to_string(&s).unwrap(), before);
    }

    #[test]
    fn applying_changes_the_settings() {
        let mut s = Settings::default();
        SelfChange::PillColor { hex: "#e5484d".into(), name: "red".into() }.apply(&mut s);
        assert_eq!(s.pill_color, "#e5484d");
        SelfChange::Speak(SpeakReplies::Off).apply(&mut s);
        assert_eq!(s.speak_replies, SpeakReplies::Off);
        assert!(!s.call_speak_replies);
        s.speech_rate = 1.9;
        SelfChange::RateBy(0.2).apply(&mut s);
        assert_eq!(s.speech_rate, 2.0);
    }
}
