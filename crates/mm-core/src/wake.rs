//! The wake phrase: "Hey Mellow, open Spotify" while Marsmelo is open but not listening to you.
//!
//! The words come from the Mac's own on-device speech recognition; nothing is kept or sent anywhere
//! until the phrase was heard. Off unless the person turns it on, by a switch or by saying so.

/// The phrase until the person picks their own.
pub const DEFAULT: &str = "Hey Mellow";

const GREET: &[&str] = &["hey", "hay", "hi", "hello", "ok", "okay", "yo", "he", "eh"];
/// How Marsmelo's own name comes back from speech recognition (squashed, see [`squash`]).
const NAMES: &[&str] = &["marsmelo", "marshmalo", "marsmalo", "marshmelo"];

/// A word the way it sounds, roughly: "Mellow!" and "melo" are the same.
fn squash(w: &str) -> String {
    let mut out = String::new();
    for c in w.to_lowercase().chars().filter(|c| c.is_alphanumeric()) {
        let c = if c == 'z' { 's' } else { c };
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    if out.len() > 3 && out.ends_with('w') {
        out.pop();
    }
    out
}

/// At most one letter different.
fn near(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (s, l) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    if l.len() - s.len() > 1 {
        return false;
    }
    let i = s.iter().zip(l.iter()).take_while(|(x, y)| x == y).count();
    if s.len() == l.len() { s.iter().skip(i + 1).eq(l.iter().skip(i + 1)) } else { s.iter().skip(i).eq(l.iter().skip(i + 1)) }
}

/// Was the phrase said? Returns what came after it ("" when nothing did yet).
pub fn heard(text: &str, phrase: &str) -> Option<String> {
    let said: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = said.iter().map(|w| squash(w)).collect();
    let want: Vec<String> = phrase.split_whitespace().map(squash).filter(|w| !w.is_empty()).collect();
    if want.is_empty() {
        return None;
    }
    let greeted = want.len() > 1 && GREET.contains(&want[0].as_str());
    let name = want[usize::from(greeted)..].concat();
    let same = |x: &str, own: bool| x == name || (name.chars().count() >= 6 && near(x, &name)) || (own && NAMES.contains(&x));
    // The last time it was said counts: "hey mellow... hey mellow, open Spotify".
    (0..words.len()).rev().find_map(|i| {
        let hello = GREET.contains(&words[i].as_str());
        let from = i + usize::from(greeted || hello);
        if greeted && !hello {
            return None;
        }
        (1..=want.len() + 1).find_map(|n| {
            let end = from + n;
            let part = words.get(from..end)?.concat();
            same(&part, hello).then(|| said[end..].join(" "))
        })
    })
}

/// A phrase that will not go off by accident, tidied for showing ("hey mars" becomes "Hey Mars").
pub fn tidy(phrase: &str) -> Result<String, &'static str> {
    let words: Vec<String> = phrase
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        })
        .collect();
    let letters: usize = words.iter().map(|w| w.chars().count()).sum();
    if words.len() > 5 || letters > 40 {
        return Err("That is too long for a wake phrase. Try two or three words, like Hey Mellow.");
    }
    if letters < 5 || (words.len() == 1 && letters < 7) {
        return Err("That is so short it would go off by accident. Try two words, like Hey Mars.");
    }
    Ok(words.join(" "))
}

/// Words that may stand before "wake up when I say ...".
const LEAD: &[&str] = &["you", "should", "can", "could", "please", "i", "want", "to", "marsmelo", "marshmallow", "mellow", "hey", "ok", "okay", "from", "now", "on", "just", "bro", "and", "also", "so", "the", "your", "a", "make", "set", "change", "turn", "enable", "use", "only"];

/// "Wake up when I say hey Mars", "change your wake word to hey Mars", "turn off the wake word".
/// The switch, and the phrase when one was named.
pub fn parse(text: &str) -> Option<(bool, Option<String>)> {
    let low = text.to_lowercase().replace('’', "'");
    let clean: String = low.chars().map(|c| if c.is_alphanumeric() || c == '\'' || c == ' ' { c } else { ' ' }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let about = clean.contains("wake word") || clean.contains("wake phrase") || clean.contains("wake up when") || clean.contains("wake when");
    let off = ["turn off", "disable", "no wake", "remove", "stop using", "don't wake up when", "do not wake up when", "dont wake up when"];
    if about && clean.split(' ').count() <= 12 && off.iter().any(|o| clean.starts_with(o) || clean.starts_with(&format!("please {o}"))) {
        return Some((false, None));
    }
    if clean.starts_with("stop listening for") {
        return Some((false, None));
    }
    const KEYS: &[&str] = &[
        "wake up when i say", "wake up when you hear", "wake up if i say", "wake when i say", "start listening when i say", "listen when i say",
        "wake word to", "wake phrase to", "wake word is", "wake phrase is", "wake word as", "wake phrase as",
    ];
    for k in KEYS {
        let Some(at) = clean.find(k) else { continue };
        if !clean[..at].split_whitespace().all(|w| LEAD.contains(&w)) {
            return None;
        }
        let mut rest = clean[at + k.len()..].trim();
        for tail in [" from now on", " from now", " please", " or something", " or something like that", " instead", " okay", " bro"] {
            rest = rest.strip_suffix(tail).unwrap_or(rest);
        }
        return (!rest.is_empty()).then(|| (true, Some(rest.to_string())));
    }
    let on = ["turn on the wake", "turn on your wake", "turn on wake", "enable the wake", "enable your wake", "enable wake", "use a wake", "use the wake"];
    (about && on.iter().any(|o| clean.starts_with(o)) && clean.split(' ').count() <= 7).then_some((true, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_hears_the_phrase_and_what_follows() {
        for (said, rest) in [
            ("Hey Mellow, open Spotify", "open Spotify"),
            ("hey melo open Spotify", "open Spotify"),
            ("Okay so anyway. Hey, Mello.", ""),
            ("Hey Marshmallow what time is it", "what time is it"),
            ("hey mars mellow, new tab", "new tab"),
            ("hey mellow hey mellow scroll down", "scroll down"),
        ] {
            assert_eq!(heard(said, DEFAULT).as_deref(), Some(rest), "{said}");
        }
        for said in ["a mellow evening", "hey yellow", "hey, open Spotify", "marshmallows are nice", "hey man", ""] {
            assert_eq!(heard(said, DEFAULT), None, "{said}");
        }
        assert_eq!(heard("hey marz close this", "Hey Mars").as_deref(), Some("close this"));
        assert_eq!(heard("wake up computer play music", "wake up computer").as_deref(), Some("play music"));
        assert_eq!(heard("hey jarvis hello", "Jarvis Now"), None);
    }

    #[test]
    fn it_is_set_by_saying_so() {
        let on = |p: &str| Some((true, Some(p.to_string())));
        assert_eq!(parse("you should wake up when I say hey Mars"), on("hey mars"));
        assert_eq!(parse("Change your wake word to “Hey Mars”, please."), on("hey mars"));
        assert_eq!(parse("wake up when i say hey mellow from now on"), on("hey mellow"));
        assert_eq!(parse("turn on the wake word"), Some((true, None)));
        assert_eq!(parse("turn off the wake phrase"), Some((false, None)));
        assert_eq!(parse("don't wake up when I say hey mars"), Some((false, None)));
        for t in ["remind Sam to wake up when I say so", "write a note about the wake word", "wake up", "search wake word engines"] {
            assert_eq!(parse(t), None, "{t}");
        }
    }

    #[test]
    fn short_phrases_are_refused() {
        assert_eq!(tidy("hey mars").as_deref(), Ok("Hey Mars"));
        assert_eq!(tidy(" \"hey mellow\" ").as_deref(), Ok("Hey Mellow"));
        assert!(tidy("mars").is_err());
        assert!(tidy("one two three four five six").is_err());
    }
}
