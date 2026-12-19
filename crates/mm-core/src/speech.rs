//! Talking back, on this computer only. On a Mac it uses macOS's own speech engine through the
//! `say` tool that ships with every Mac; on Windows it uses the built-in SAPI voices through a
//! small PowerShell call. Either way: on-device voices, no network, and stopping is just ending
//! the process.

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

/// What to say when a run ends. Finished actions say nothing (the person sees them happen);
/// only an answer to a question or a failure is worth hearing.
pub fn finish_line(status: crate::events::RunStatus, summary: &str) -> Option<String> {
    use crate::events::RunStatus::*;
    match status {
        Done | Stopped => None,
        Answered => Some(one_sentence(summary)).filter(|s| !s.is_empty()),
        Failed | GaveUp => {
            let s = one_sentence(summary);
            Some(if s.is_empty() { "I could not finish that.".into() } else { s })
        }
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

/// The most natural English voice installed: a downloaded "(Premium)" one, then "(Enhanced)".
/// None means the system default. (System Settings > Accessibility > Spoken Content > System
/// voice > Manage Voices downloads them for free.)
pub fn best_voice(voices: &[Voice]) -> Option<String> {
    let english = |v: &&Voice| v.locale.starts_with("en");
    ["(Premium)", "(Enhanced)"].iter().find_map(|tag| voices.iter().filter(english).find(|v| v.name.contains(tag)).map(|v| v.name.clone()))
}

/// [`best_voice`] of this Mac, looked up again every few minutes (a voice may have been downloaded).
#[cfg(not(windows))]
fn default_voice() -> Option<String> {
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((at, v)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(300)
    {
        return v.clone();
    }
    let v = best_voice(&voices());
    *c = Some((Instant::now(), v.clone()));
    v
}

/// `SpeechSynthesizer.Rate` runs from -10 to 10 with 0 normal; our rate is a multiplier.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn sapi_rate(rate: f32) -> i32 {
    let r = rate.clamp(0.5, 2.0);
    if r >= 1.0 { ((r - 1.0) * 10.0).round() as i32 } else { ((r - 1.0) * 20.0).round() as i32 }
}

/// Parse the PowerShell voice list: one "Name<TAB>en-US" per line, shown as "Name", "en_US".
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_sapi_voices(out: &str) -> Vec<Voice> {
    out.lines()
        .filter_map(|l| {
            let (name, culture) = l.trim().split_once('\t')?;
            let (name, culture) = (name.trim(), culture.trim());
            (!name.is_empty()).then(|| Voice { name: name.to_string(), locale: culture.replace('-', "_") })
        })
        .collect()
}

/// The PowerShell that speaks. The text, voice and rate arrive in environment variables, never
/// inside the script, so nothing the model wrote can be read as a command.
#[cfg_attr(not(windows), allow(dead_code))]
const SAPI_SPEAK: &str = "Add-Type -AssemblyName System.Speech; \
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
$s.Rate = [int]$env:MARSMELO_SAY_RATE; \
if ($env:MARSMELO_SAY_VOICE) { try { $s.SelectVoice($env:MARSMELO_SAY_VOICE) } catch {} }; \
$s.Speak($env:MARSMELO_SAY_TEXT)";

#[cfg_attr(not(windows), allow(dead_code))]
const SAPI_VOICES: &str = "Add-Type -AssemblyName System.Speech; \
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
$s.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name + \"`t\" + $_.VoiceInfo.Culture.Name }";

#[cfg(windows)]
fn powershell(script: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

#[cfg(windows)]
pub fn voices() -> Vec<Voice> {
    powershell(SAPI_VOICES).output().map(|o| parse_sapi_voices(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

#[cfg(not(windows))]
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
        #[cfg(windows)]
        let mut cmd = {
            let mut c = powershell(SAPI_SPEAK);
            let v = voice.trim();
            let v = if v.chars().all(|c| c.is_alphanumeric() || " ()-_.'".contains(c)) { v } else { "" };
            c.env("MARSMELO_SAY_TEXT", text).env("MARSMELO_SAY_VOICE", v).env("MARSMELO_SAY_RATE", sapi_rate(rate).to_string());
            c
        };
        #[cfg(not(windows))]
        let mut cmd = Command::new("say");
        #[cfg(not(windows))]
        cmd.arg("-r").arg(words_per_minute(rate).to_string());
        #[cfg(not(windows))]
        {
            // No voice chosen: the most natural one installed rather than the robotic default.
            let picked = if voice.trim().is_empty() { default_voice().unwrap_or_default() } else { voice.trim().to_string() };
            let v = picked.as_str();
            if !v.is_empty() && v.chars().all(|c| c.is_alphanumeric() || " ()-_.'".contains(c)) {
                cmd.arg("-v").arg(v);
            }
            // "--" so text starting with a dash is never read as an option.
            cmd.arg("--").arg(text);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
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
    #[test]
    fn finished_actions_stay_quiet() {
        use crate::events::RunStatus::*;
        assert_eq!(finish_line(Done, "Opened Spotify."), None);
        assert_eq!(finish_line(Stopped, "Stopped."), None);
        assert_eq!(finish_line(Answered, "It is 24 degrees and sunny. More detail."), Some("It is 24 degrees and sunny.".into()));
        assert_eq!(finish_line(Failed, ""), Some("I could not finish that.".into()));
    }

    #[test]
    fn picks_the_most_natural_english_voice() {
        let v = |n: &str, l: &str| Voice { name: n.into(), locale: l.into() };
        let list = vec![v("Samantha", "en_US"), v("Zoe (Enhanced)", "en_US"), v("Amélie (Premium)", "fr_CA"), v("Ava (Premium)", "en_US")];
        assert_eq!(best_voice(&list).as_deref(), Some("Ava (Premium)"));
        assert_eq!(best_voice(&list[..3]).as_deref(), Some("Zoe (Enhanced)"));
        assert_eq!(best_voice(&list[..1]), None);
    }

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
    fn sapi_rate_and_voices() {
        assert_eq!(sapi_rate(1.0), 0);
        assert_eq!(sapi_rate(2.0), 10);
        assert_eq!(sapi_rate(0.5), -10);
        assert_eq!(sapi_rate(9.0), 10);
        let v = parse_sapi_voices("Microsoft David Desktop\ten-US\nMicrosoft Zira Desktop\ten-US\nnoise\n");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], Voice { name: "Microsoft David Desktop".into(), locale: "en_US".into() });
        // The text never appears in the script itself.
        assert!(!SAPI_SPEAK.contains("hello") && SAPI_SPEAK.contains("MARSMELO_SAY_TEXT"));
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
