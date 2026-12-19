//! Quiet mode for a live call: the person wants Marsmelo to work, not to chat. Realtime voice
//! models talk before and after every action ("Okay, I'll open that", "Claude is open now, what
//! do you want to do there?") whatever their instructions say, so the session holds each reply
//! back until the model's turn ends and lets this decide whether it is worth hearing.
//!
//! The rule: say nothing after doing something unless a step failed; an answer to a question
//! (a turn where the model only looked) is spoken, except replies that are only a question back,
//! filler ("Got it", "Sorry about that") or "I didn't catch that" (usually noise, not a request).
//! One exception before acting: a tiny hum ("Mm-hm") right as the model starts on a request plays
//! at once, the way a person nods, so the person knows they were heard.

/// What happened in the model's turn so far.
#[derive(Default, Debug)]
pub struct Turn {
    /// The reply held back since the last tool call (16-bit PCM chunks).
    pub audio: Vec<Vec<u8>>,
    /// Its transcript, when the service sends one.
    pub text: String,
    /// A tool that changes something ran in this turn.
    pub acted: bool,
    /// A tool came back with an error.
    pub failed: bool,
    /// Batches of tool calls still running.
    pub in_flight: usize,
    /// A hum already played for this request (one is enough).
    pub hummed: bool,
}

impl Turn {
    /// The model is about to call tools: what it said first was a preamble, dropped, unless it is
    /// only a short hum ("Mm-hm") before acting: that is returned, to play right away.
    pub fn tools_called<'a>(&mut self, names: impl IntoIterator<Item = &'a str>, observe: &[String]) -> Vec<Vec<u8>> {
        let audio = std::mem::take(&mut self.audio);
        let text = std::mem::take(&mut self.text);
        let acting = names.into_iter().any(|n| !observe.iter().any(|o| o == n));
        if acting {
            self.acted = true;
        }
        self.in_flight += 1;
        let bytes: usize = audio.iter().map(Vec::len).sum();
        if acting && !self.hummed && bytes <= HUM_MAX_BYTES && is_hum(&text) {
            self.hummed = true;
            audio
        } else {
            vec![]
        }
    }

    pub fn results(&mut self, any_failed: bool) {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.failed |= any_failed;
    }

    /// The person talked over it (or pressed Hush): nothing held back is played.
    pub fn interrupted(&mut self) {
        self.audio.clear();
        self.text.clear();
    }

    /// The model's turn ended: returns the audio to play (possibly none). The turn's memory
    /// clears only when no tools are still running.
    pub fn finish(&mut self) -> Vec<Vec<u8>> {
        let audio = std::mem::take(&mut self.audio);
        let text = std::mem::take(&mut self.text);
        let speak = !audio.is_empty() && should_speak(&text, self.acted, self.failed);
        if self.in_flight == 0 {
            self.acted = false;
            self.failed = false;
            self.hummed = false;
        }
        if speak { audio } else { vec![] }
    }
}

const FILLER: &[&str] = &[
    "ok", "okay", "sure", "alright", "all right", "got it", "done", "on it", "no problem", "sorry", "sorry about that",
    "one moment", "one sec", "just a moment", "here you go", "there you go", "of course", "certainly", "absolutely",
];

/// Hums a person makes to say "heard you" without words.
const HUMS: &[&str] = &["mm", "mmm", "mm-hm", "mm-hmm", "mhm", "mmhm", "mmhmm", "mm hm", "mm hmm", "hm", "hmm", "uh-huh", "uh huh", "aha"];

/// The longest hum that is played: about 1.6 s of 24 kHz 16-bit mono.
const HUM_MAX_BYTES: usize = 76_800;

/// The reply is only a hum or two ("Mm-hm.", "Mhm, mm-hm").
pub fn is_hum(text: &str) -> bool {
    let parts: Vec<String> = text
        .to_lowercase()
        .replace(['‐', '‑', '–', '—'], "-")
        .split(['.', ',', '!', '?', '\n'])
        .map(|s| s.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    !parts.is_empty() && parts.len() <= 2 && parts.iter().all(|p| HUMS.contains(&p.as_str()))
}

const NOT_HEARD: &[&str] = &["didn't catch", "did not catch", "didnt catch", "say that again", "repeat that", "not sure what you", "couldn't hear", "could not hear"];

/// Should a reply be played? `text` may be empty when the service sends no transcript.
pub fn should_speak(text: &str, acted: bool, failed: bool) -> bool {
    if failed {
        return true;
    }
    if acted {
        return false;
    }
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    // A hum with nothing done: it was reacting to noise or small talk.
    if is_hum(t) {
        return false;
    }
    let lower = t.to_lowercase();
    if NOT_HEARD.iter().any(|p| lower.contains(p)) {
        return false;
    }
    // Filler: every sentence is a stock phrase.
    let sentences: Vec<String> = lower
        .split(['.', '!', '?', '\n'])
        .map(|s| s.trim().trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').replace('’', "'"))
        .filter(|s| !s.is_empty())
        .collect();
    if !sentences.is_empty() && sentences.iter().all(|s| FILLER.iter().any(|f| s == f || s.trim_end_matches(|c: char| !c.is_alphanumeric()) == *f)) {
        return false;
    }
    // Only a question back ("What would you like me to do?", "Which app do you mean?").
    if t.ends_with('?') && sentences.len() <= 2 {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_doing_something_it_stays_quiet_unless_a_step_failed() {
        assert!(!should_speak("Claude is open in your browser.", true, false));
        assert!(!should_speak("", true, false));
        assert!(should_speak("I couldn't open Claude: it is not installed.", true, true));
    }

    #[test]
    fn answers_are_spoken() {
        assert!(should_speak("You're in Spotify, on your Liked Songs. Nothing needs attention.", false, false));
        assert!(should_speak("Yes, I can hear you.", false, false));
        // No transcript: nothing to judge by, so it plays.
        assert!(should_speak("", false, false));
    }

    #[test]
    fn filler_questions_back_and_not_heard_are_dropped() {
        assert!(!should_speak("Got it.", false, false));
        assert!(!should_speak("Sorry about that.", false, false));
        assert!(!should_speak("Okay. Got it!", false, false));
        assert!(!should_speak("What would you like me to do?", false, false));
        assert!(!should_speak("Claude is open already. What do you want to do there?", false, false));
        assert!(!should_speak("Sorry, I didn't catch that.", false, false));
        // A real answer that happens to end with a question still plays when it says enough.
        assert!(should_speak("You're on the Claude page. The chat is empty. Your usage is in Settings. Want me to open it?", false, false));
    }

    #[test]
    fn a_turn_with_a_preamble_an_action_and_a_report_says_nothing() {
        let observe = vec!["look".to_string()];
        let mut t = Turn::default();
        t.audio.push(vec![1, 2]);
        t.text.push_str("Okay, I'll pull that up for you.");
        t.tools_called(["open_app"], &observe);
        assert!(t.audio.is_empty() && t.text.is_empty());
        t.results(false);
        t.audio.push(vec![3, 4]);
        t.text.push_str("Claude is open now.");
        assert!(t.finish().is_empty());
        // The next turn starts fresh: a plain answer plays.
        t.audio.push(vec![5]);
        t.text.push_str("It's 4 PM.");
        assert_eq!(t.finish(), vec![vec![5]]);
    }

    #[test]
    fn a_short_hum_before_acting_plays_at_once_but_only_once_and_never_alone() {
        let observe = vec!["look".to_string()];
        let mut t = Turn::default();
        t.audio.push(vec![1, 2]);
        t.text.push_str("Mm-hm.");
        assert_eq!(t.tools_called(["open_app"], &observe), vec![vec![1, 2]]);
        t.results(false);
        // A second hum in the same request stays quiet.
        t.audio.push(vec![3]);
        t.text.push_str("Mhm.");
        assert!(t.tools_called(["press"], &observe).is_empty());
        t.results(false);
        assert!(t.finish().is_empty());
        // Words are a preamble, not a hum; a hum before only looking is not played either.
        t.audio.push(vec![4]);
        t.text.push_str("Mm-hm, opening Claude now.");
        assert!(t.tools_called(["open_app"], &observe).is_empty());
        t.results(false);
        t.finish();
        t.audio.push(vec![5]);
        t.text.push_str("Hmm.");
        assert!(t.tools_called(["look"], &observe).is_empty());
        t.results(false);
        // A hum with nothing done (noise, small talk) is dropped, and so is a long one.
        t.audio.push(vec![6]);
        t.text.push_str("Mm-hm.");
        assert!(t.finish().is_empty());
        t.audio.push(vec![0; HUM_MAX_BYTES + 2]);
        t.text.push_str("Mmm.");
        assert!(t.tools_called(["press"], &observe).is_empty());
        assert!(is_hum("Mhm, mm-hm.") && is_hum("Uh-huh!") && !is_hum("Okay.") && !is_hum(""));
    }

    #[test]
    fn looking_then_answering_is_spoken_and_a_failure_is_too() {
        let observe = vec!["look".to_string()];
        let mut t = Turn::default();
        t.tools_called(["look"], &observe);
        t.results(false);
        t.audio.push(vec![9]);
        t.text.push_str("You're in Mail with three unread messages from Sam.");
        assert_eq!(t.finish(), vec![vec![9]]);

        t.tools_called(["press"], &observe);
        t.results(true);
        t.audio.push(vec![7]);
        t.text.push_str("That button is blocked by a rule.");
        assert_eq!(t.finish(), vec![vec![7]]);
    }

    #[test]
    fn a_turn_end_while_tools_still_run_keeps_the_turn_open() {
        let mut t = Turn::default();
        t.tools_called(["press"], &[]);
        // Some services end the turn before the results are back.
        assert!(t.finish().is_empty());
        t.results(false);
        t.audio.push(vec![1]);
        t.text.push_str("Pressed it.");
        assert!(t.finish().is_empty(), "still the same turn: it acted");
    }
}
