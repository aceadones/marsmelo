//! Requests about Marsmelo itself ("make the pill red", "talk slower", "dark mode for Marsmelo"),
//! handled on this Mac with no model. Marsmelo cannot see or click its own windows, so without
//! this the model could only say it is unable to.
//!
//! Only looks and voice change here. Nothing that loosens safety (asking before risky steps,
//! where requests go, keys, remote access) can be changed by a spoken or typed request.

use crate::events::{Event, RunStatus};
use crate::speech::SpeakReplies;
use crate::{Reservation, Runtime, Settings};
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
    let w = words(text);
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
    // Voice.
    let quiet = ["be quiet", "don't talk", "dont talk", "do not talk", "stop talking back", "turn off your voice", "mute your voice",
        "no talking", "don't speak", "dont speak", "stop speaking", "silent mode", "talk less", "stop yapping", "shut up"];
    if quiet.iter().any(|p| phrase(&w, p)) && !has(&w, &["call"]) {
        return Some(SelfChange::Speak(SpeakReplies::Off));
    }
    let talk = ["talk to me", "turn on your voice", "unmute your voice", "speak to me", "talk back", "speak your replies", "read replies"];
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
        }
    }
}

impl Runtime {
    pub(crate) async fn run_self_change(self: &Arc<Self>, reservation: Reservation, change: SelfChange, task: &str, chat_id: Option<i64>, emit: crate::agent::Emit) -> Result<crate::agent::Outcome> {
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        let mut s = self.settings();
        let summary = change.apply(&mut s);
        self.save_settings(&s)?;
        emit(Event::SettingsChanged);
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
        assert_eq!(parse("turn on dark mode"), None, "may mean the Mac's dark mode");
        assert_eq!(parse("be quiet"), Some(SelfChange::Speak(SpeakReplies::Off)));
        assert_eq!(parse("stop yapping bro"), Some(SelfChange::Speak(SpeakReplies::Off)));
        assert_eq!(parse("talk to me again"), Some(SelfChange::Speak(SpeakReplies::WhenAsked)));
        assert_eq!(parse("talk a bit faster"), Some(SelfChange::RateBy(0.2)));
        assert_eq!(parse("open spotify"), None);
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
