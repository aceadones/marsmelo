//! Splitting a (possibly still unfinished) request into its steps, for the early-start path.
//!
//! "open safari and go to youtube" is two steps. A step is *closed* when a boundary
//! ("and", "then", "also", a comma) follows it, so the person has clearly moved on.
//! The last step of a partial transcript is open: it may still grow.

use crate::text::{Tok, strip_fillers, tokenize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepText {
    /// The words as heard, ready for the parser.
    pub text: String,
    /// Lowercase words with no punctuation: the identity of the step (for dedupe).
    pub key: String,
    /// A boundary word or comma came after it.
    pub closed: bool,
}

fn make(toks: Vec<Tok>, closed: bool) -> Option<StepText> {
    let toks = strip_fillers(toks);
    if toks.is_empty() {
        return None;
    }
    let text = toks.iter().map(|t| t.orig.trim_end_matches([',', ';'])).collect::<Vec<_>>().join(" ");
    let key = toks.iter().map(|t| t.low.as_str()).collect::<Vec<_>>().join(" ");
    Some(StepText { text, key, closed })
}

/// Split a transcript into steps (in order). Filler-only pieces are dropped.
pub fn split_steps(text: &str) -> Vec<StepText> {
    let toks = tokenize(text);
    let mut out: Vec<StepText> = vec![];
    let mut cur: Vec<Tok> = vec![];
    for t in toks {
        let boundary = matches!(t.low.as_str(), "and" | "then" | "also");
        if boundary && !cur.is_empty() {
            if let Some(s) = make(std::mem::take(&mut cur), true) {
                out.push(s);
            }
            continue;
        }
        if boundary {
            // "and then", "and also": the second word adds nothing.
            continue;
        }
        let comma = t.comma;
        cur.push(t);
        if comma && let Some(s) = make(std::mem::take(&mut cur), true) {
            out.push(s);
        }
    }
    if let Some(s) = make(cur, false) {
        out.push(s);
    }
    out
}

/// The identity of a whole request: lowercase words, no punctuation, no polite filler.
pub fn normalize_key(text: &str) -> String {
    strip_fillers(tokenize(text)).iter().map(|t| t.low.as_str()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(t: &str) -> Vec<(String, bool)> {
        split_steps(t).into_iter().map(|s| (s.key, s.closed)).collect()
    }

    #[test]
    fn one_open_step() {
        assert_eq!(keys("open spotify"), [("open spotify".into(), false)]);
    }

    #[test]
    fn and_then_closes_the_step() {
        assert_eq!(keys("open safari and go to youtube.com"), [("open safari".into(), true), ("go to youtube.com".into(), false)]);
        assert_eq!(keys("open safari then"), [("open safari".into(), true)]);
        assert_eq!(keys("open safari and then scroll down"), [("open safari".into(), true), ("scroll down".into(), false)]);
    }

    #[test]
    fn commas_close_and_fillers_vanish() {
        assert_eq!(keys("Open Mail, scroll down"), [("open mail".into(), true), ("scroll down".into(), false)]);
        assert_eq!(keys("hey marsmelo open mail please"), [("open mail".into(), false)]);
        assert!(split_steps("um").len() <= 1);
    }

    #[test]
    fn leading_and_is_ignored() {
        assert_eq!(keys("and open mail"), [("open mail".into(), false)]);
    }

    #[test]
    fn normalised_keys() {
        assert_eq!(normalize_key("Hey Marsmelo, Open  Spotify!"), "open spotify");
    }
}
