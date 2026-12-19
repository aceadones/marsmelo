//! Text normalisation: tokens, filler words, synonyms, bounded edit distance.

/// One word of a request. `orig` keeps case and punctuation (for "type ..."),
/// `low` is the lowercase form with the edge punctuation removed.
#[derive(Clone, Debug)]
pub struct Tok {
    pub orig: String,
    pub low: String,
    /// The word ended with a comma ("open safari, then ...").
    pub comma: bool,
}

const EDGE: &[char] = &['"', '\'', '“', '”', '‘', '’', '.', ',', '!', '?', ';', ':', '(', ')', '[', ']', '{', '}', '…', '`', '*'];

pub fn tokenize(text: &str) -> Vec<Tok> {
    text.split_whitespace()
        .filter_map(|w| {
            let w = w.replace(['’', '‘'], "'");
            let low = w.to_lowercase();
            let low = low.trim_matches(EDGE).to_string();
            if low.is_empty() {
                return None;
            }
            let comma = w.ends_with(',') || w.ends_with(';');
            Some(Tok { orig: w, low, comma })
        })
        .collect()
}

const FRONT: &[&[&str]] = &[
    &["hey", "marsmelo"],
    &["hey", "mars", "melo"],
    &["hi", "marsmelo"],
    &["ok", "marsmelo"],
    &["okay", "marsmelo"],
    &["marsmelo"],
    &["marsmello"],
    &["marshmallow"],
    &["mars", "melo"],
    &["hey"],
    &["hi"],
    &["hello"],
    &["ok"],
    &["okay"],
    &["yo"],
    // Who the person is talking to: "yo bro can you open Spotify".
    &["bro"], &["bruh"], &["dude"], &["man"], &["buddy"], &["mate"], &["boss"], &["sir"], &["yaar"],
    &["sweetheart"], &["sweetie"], &["babe"], &["baby"], &["honey"], &["dear"], &["marsmelo"], &["hey", "there"],
    &["could", "you", "please"], &["can", "you", "please"], &["do", "me", "a", "favor", "and"], &["do", "me", "a", "favour", "and"],
    &["i", "want", "you", "to", "go", "ahead", "and"], &["try", "to"], &["help", "me"],
    &["so"],
    &["um"],
    &["uh"],
    &["well"],
    &["please"],
    &["pls"],
    &["kindly"],
    &["could", "you"],
    &["can", "you"],
    &["would", "you"],
    &["will", "you"],
    &["i", "want", "you", "to"],
    &["i", "want", "to"],
    &["i", "wanna"],
    &["i'd", "like", "to"],
    &["i", "would", "like", "to"],
    &["i", "would", "like", "you", "to"],
    &["i'd", "like", "you", "to"],
    &["i", "need", "to"],
    &["i", "need", "you", "to"],
    &["go", "ahead", "and"],
    &["lets"],
    &["let's"],
    &["let", "us"],
    &["just"],
    &["quickly"],
    &["quick"],
    &["now"],
    &["then"],
    &["and", "then"],
    &["and"],
    &["also"],
    &["actually"],
    &["after", "that"],
];

const BACK: &[&[&str]] = &[
    &["please"],
    &["pls"],
    &["thanks"],
    &["thank", "you"],
    &["thx"],
    &["for", "me"],
    &["now"],
    &["right", "now"],
    &["quickly"],
    &["real", "quick"],
    &["asap"],
    &["if", "you", "can"],
    &["ok"],
    &["okay"],
    &["thanks", "a", "lot"],
    &["marsmelo"],
    &["bro"], &["bruh"], &["dude"], &["buddy"], &["mate"], &["boss"], &["yaar"], &["sweetheart"], &["babe"],
    &["for", "me", "please"], &["will", "you"], &["can", "you"], &["ok", "thanks"],
];

fn starts(toks: &[Tok], pat: &[&str]) -> bool {
    toks.len() > pat.len() - 1 && pat.iter().zip(toks).all(|(p, t)| *p == t.low)
}

/// Drop polite filler words at both ends ("hey marsmelo, could you ... please").
pub fn strip_fillers(mut toks: Vec<Tok>) -> Vec<Tok> {
    loop {
        let before = toks.len();
        if let Some(p) = FRONT.iter().find(|p| starts(&toks, p) && toks.len() > p.len()) {
            toks.drain(..p.len());
        }
        if let Some(p) = BACK.iter().find(|p| {
            toks.len() > p.len() && p.iter().rev().zip(toks.iter().rev()).all(|(a, b)| *a == b.low)
        }) {
            let n = toks.len() - p.len();
            toks.truncate(n);
            if let Some(l) = toks.last_mut() {
                l.comma = false;
            }
        }
        if toks.len() == before {
            return toks;
        }
    }
}

const ARTICLES: &[&str] = &["the", "a", "an", "this", "that", "these", "those", "my", "current", "it", "its", "me", "please", "of"];

fn canon_word(w: &str) -> &str {
    match w {
        "minimise" | "minimising" => "minimize",
        "maximise" => "maximize",
        "tabs" => "tab",
        "windows" => "window",
        "apps" => "app",
        "songs" => "song",
        "tracks" => "track",
        "pages" => "page",
        "screenshots" => "screenshot",
        "volume's" => "volume",
        "esc" => "escape",
        other => other,
    }
}

/// The canonical key for matching a phrase against the command table:
/// articles dropped, "a little" -> "little", "full screen" -> "fullscreen", ...
pub fn key_of(words: &[&str]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(words.len());
    for w in words {
        if w.contains('-') && !w.contains('.') && !w.starts_with('-') {
            parts.extend(w.split('-').filter(|p| !p.is_empty()).map(String::from));
        } else {
            parts.push(w.to_string());
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut i = 0;
    while i < parts.len() {
        let p = parts[i].as_str();
        let next = parts.get(i + 1).map(String::as_str);
        let next2 = parts.get(i + 2).map(String::as_str);
        match (p, next, next2) {
            ("a", Some("little"), Some("bit")) => {
                out.push("little".into());
                i += 3;
                continue;
            }
            ("a", Some("little" | "bit"), _) => {
                out.push("little".into());
                i += 2;
                continue;
            }
            ("little", Some("bit"), _) => {
                out.push("little".into());
                i += 2;
                continue;
            }
            ("a", Some("lot"), _) => {
                out.push("lot".into());
                i += 2;
                continue;
            }
            ("full", Some("screen"), _) => {
                out.push("fullscreen".into());
                i += 2;
                continue;
            }
            ("screen", Some("shot"), _) => {
                out.push("screenshot".into());
                i += 2;
                continue;
            }
            ("mission", Some("control"), _) => {
                out.push("missioncontrol".into());
                i += 2;
                continue;
            }
            _ => {}
        }
        if !ARTICLES.contains(&p) {
            out.push(canon_word(p).to_string());
        }
        i += 1;
    }
    out.join(" ")
}

pub fn key_of_toks(toks: &[Tok]) -> String {
    let words: Vec<&str> = toks.iter().map(|t| t.low.as_str()).collect();
    key_of(&words)
}

/// Edit distance (insert, delete, replace, swap of neighbours), giving up
/// (None) once it must exceed `max`.
pub fn lev(a: &str, b: &str, max: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let mut prev2: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        let mut row_min = cur[0];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                cur[j] = cur[j].min(prev2[j - 2] + 1);
            }
            row_min = row_min.min(cur[j]);
        }
        if row_min > max {
            return None;
        }
        prev2 = prev;
        prev = cur;
    }
    (prev[b.len()] <= max).then_some(prev[b.len()])
}

/// Spoken or written number: "3", "three", "third".
pub fn number(w: &str) -> Option<u32> {
    if let Ok(n) = w.parse::<u32>() {
        return Some(n);
    }
    Some(match w {
        "one" | "first" | "1st" => 1,
        "two" | "second" | "2nd" => 2,
        "three" | "third" | "3rd" => 3,
        "four" | "fourth" | "4th" => 4,
        "five" | "fifth" | "5th" => 5,
        "six" | "sixth" | "6th" => 6,
        "seven" | "seventh" | "7th" => 7,
        "eight" | "eighth" | "8th" => 8,
        "nine" | "ninth" | "9th" => 9,
        "ten" | "tenth" | "10th" => 10,
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        "hundred" => 100,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fillers_go() {
        let t = strip_fillers(tokenize("Hey Marsmelo, could you please open Spotify for me, thanks!"));
        let s: Vec<_> = t.iter().map(|t| t.low.as_str()).collect();
        assert_eq!(s, ["open", "spotify"]);
    }

    #[test]
    fn keys() {
        assert_eq!(key_of(&["scroll", "down", "a", "little", "bit"]), "scroll down little");
        assert_eq!(key_of(&["go", "full", "screen"]), "go fullscreen");
        assert_eq!(key_of(&["close", "the", "tabs"]), "close tab");
    }

    #[test]
    fn edit_distance() {
        assert_eq!(lev("minimize", "minimise", 2), Some(1));
        assert_eq!(lev("abc", "xyz", 1), None);
    }
}
