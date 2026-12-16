//! Talking back, on this Mac only. Uses macOS's own speech engine through the
//! `say` tool that ships with every Mac: on-device voices, no network, and
//! stopping is just ending the process.

use serde::{Deserialize, Serialize};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeakReplies {
    Off,
    /// Only when the request came by voice.
    #[default]
    WhenAsked,
    Always,
}

/// Whether to speak, given the setting and how the request arrived.
pub fn should_speak(mode: SpeakReplies, by_voice: bool) -> bool {
    match mode {
        SpeakReplies::Off => false,
        SpeakReplies::WhenAsked => by_voice,
        SpeakReplies::Always => true,
    }
}

/// The first sentence of a summary, short enough to listen to.
pub fn one_sentence(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = t.len();
    let b: Vec<(usize, char)> = t.char_indices().collect();
    for (k, &(i, c)) in b.iter().enumerate() {
        if matches!(c, '.' | '!' | '?') {
            let next = b.get(k + 1).map(|&(_, n)| n);
            // A sentence ends at punctuation followed by a space or the end ("3.5" and "e.g." continue).
            let abbr = t[..i].ends_with("e.g") || t[..i].ends_with("i.e") || t[..i].ends_with("Mr") || t[..i].ends_with("Dr");
            if next.is_none_or(|n| n == ' ') && !abbr {
                end = i + c.len_utf8();
                break;
            }
        }
    }
    let s = t[..end].trim();
    if s.chars().count() > 220 {
        let cut: String = s.chars().take(219).collect();
        format!("{}…", cut.trim_end())
    } else {
        s.to_string()
    }
}

/// What to say when the countdown starts: "Sending in 3 seconds."
pub fn confirm_phrase(action: &str, seconds: u32, needs_click: bool) -> String {
    if needs_click {
        format!("{action}. Waiting for your OK.")
    } else {
        format!("{action} in {seconds} second{}.", if seconds == 1 { "" } else { "s" })
    }
}

/// `say` speaks about 175 words a minute at its default; settings store a multiplier.
pub fn words_per_minute(rate: f32) -> u32 {
    (175.0 * rate.clamp(0.5, 2.0)).round() as u32
}

/// One installed voice.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Voice {
    pub name: String,
    pub locale: String,
}

/// Parse `say -v '?'` output: "Samantha            en_US    # Hello, my name is Samantha."
pub fn parse_voices(out: &str) -> Vec<Voice> {
    out.lines()
        .filter_map(|l| {
            let head = l.split('#').next()?.trim_end();
            let mut it = head.rsplitn(2, char::is_whitespace);
            let loc = it.next()?.trim();
            let name = it.next()?.trim();
            (!name.is_empty() && loc.contains('_')).then(|| Voice { name: name.to_string(), locale: loc.to_string() })
        })
        .collect()
}

pub fn voices() -> Vec<Voice> {
    Command::new("say")
        .args(["-v", "?"])
        .output()
        .map(|o| parse_voices(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

/// Speaks one thing at a time; a new line replaces the old one.
#[derive(Default)]
pub struct Speaker {
    cur: Mutex<Option<Child>>,
}

impl Speaker {
    pub fn speak(&self, text: &str, voice: &str, rate: f32) {
        let text = text.trim();
        self.stop();
        if text.is_empty() {
            return;
        }
        let mut cmd = Command::new("say");
        cmd.arg("-r").arg(words_per_minute(rate).to_string());
        let v = voice.trim();
        if !v.is_empty() && v.chars().all(|c| c.is_alphanumeric() || " ()-_.'".contains(c)) {
            cmd.arg("-v").arg(v);
        }
        // "--" so text starting with a dash is never read as an option.
        cmd.arg("--").arg(text).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Ok(child) = cmd.spawn()
            && let Ok(mut g) = self.cur.lock()
        {
            *g = Some(child);
        }
    }

    /// Silence at once.
    pub fn stop(&self) {
        if let Ok(mut g) = self.cur.lock()
            && let Some(mut c) = g.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn is_speaking(&self) -> bool {
        self.cur.lock().ok().and_then(|mut g| g.as_mut().map(|c| matches!(c.try_wait(), Ok(None)))).unwrap_or(false)
    }

    /// Block until the current line ends (for the command-line tool).
    pub fn wait(&self) {
        let child = self.cur.lock().ok().and_then(|mut g| g.take());
        if let Some(mut c) = child {
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speak_policy() {
        assert!(!should_speak(SpeakReplies::Off, true));
        assert!(!should_speak(SpeakReplies::Off, false));
        assert!(should_speak(SpeakReplies::WhenAsked, true));
        assert!(!should_speak(SpeakReplies::WhenAsked, false));
        assert!(should_speak(SpeakReplies::Always, false));
        assert_eq!(SpeakReplies::default(), SpeakReplies::WhenAsked);
    }

    #[test]
    fn setting_round_trips_as_snake_case() {
        assert_eq!(serde_json::to_string(&SpeakReplies::WhenAsked).unwrap(), "\"when_asked\"");
        assert_eq!(serde_json::from_str::<SpeakReplies>("\"always\"").unwrap(), SpeakReplies::Always);
    }

    #[test]
    fn first_sentence_only() {
        assert_eq!(one_sentence("Done. Safari is open on apple.com and more."), "Done.");
        assert_eq!(one_sentence("I sent the email to Sam. Then I closed Mail."), "I sent the email to Sam.");
        assert_eq!(one_sentence("Version 3.5 is open now. Enjoy"), "Version 3.5 is open now.");
        assert_eq!(one_sentence("No punctuation here"), "No punctuation here");
        assert!(one_sentence(&"word ".repeat(100)).chars().count() <= 220);
        assert_eq!(one_sentence("Use e.g. Safari. Then stop."), "Use e.g. Safari.");
        assert_eq!(one_sentence("   "), "");
    }

    #[test]
    fn confirm_phrases() {
        assert_eq!(confirm_phrase("Sending", 3, false), "Sending in 3 seconds.");
        assert_eq!(confirm_phrase("Deleting", 1, false), "Deleting in 1 second.");
        assert_eq!(confirm_phrase("Sending", 3, true), "Sending. Waiting for your OK.");
    }

    #[test]
    fn rate_maps_to_words_per_minute() {
        assert_eq!(words_per_minute(1.0), 175);
        assert_eq!(words_per_minute(0.1), 88);
        assert_eq!(words_per_minute(9.0), 350);
    }

    #[test]
    fn parses_voice_list() {
        let out = "Alex                en_US    # Most people recognize me by my voice.\nSamantha (Enhanced) en_US    # Hello\nAnna                de_DE    # Hallo\nbroken line\n";
        let v = parse_voices(out);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], Voice { name: "Samantha (Enhanced)".into(), locale: "en_US".into() });
        assert_eq!(v[2].locale, "de_DE");
    }
}
