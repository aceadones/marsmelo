//! Telling "type hello there" (type these very words) apart from "type a paragraph about Harry Potter"
//! (write it, then type that). The first is instant; the second needs the model, and the words of the
//! request must never end up on the page.

/// Kinds of text a person asks for by name.
const PIECE: &[&str] = &[
    "paragraph", "paragraphs", "para", "essay", "essays", "poem", "poems", "haiku", "story", "stories", "letter", "caption", "captions", "message", "messages",
    "reply", "replies", "response", "responses", "email", "emails", "mail", "note", "notes", "summary", "summaries", "list", "answer", "answers",
    "comment", "comments", "prompt", "prompts", "line", "lines", "sentence", "sentences", "words", "article", "blog", "post", "posts", "tweet", "thread",
    "script", "code", "function", "program", "joke", "jokes", "description", "bio", "intro", "introduction", "conclusion", "review", "report",
    "speech", "lyrics", "song", "rap", "recipe", "plan", "agenda", "outline", "title", "titles", "headline", "heading", "quote", "text", "content", "draft",
    "proposal", "template", "greeting", "wish", "wishes", "apology", "invitation", "question", "questions", "thing", "things", "stuff", "idea", "ideas",
    "example", "examples", "formula", "query", "command", "hashtags", "bullet", "bullets", "points", "page", "pages", "dialogue", "translation", "explanation",
];

/// Words that open a description of the text ("a …", "two …", "random …", "like one …").
const OPENS: &[&str] = &[
    "a", "an", "the", "one", "two", "three", "four", "five", "six", "ten", "some", "any", "another", "few", "couple", "several", "more", "my", "our",
    "short", "long", "whole", "full", "entire", "small", "big", "quick", "brief", "simple", "nice", "good", "great", "funny", "formal", "polite", "professional",
    "detailed", "creative", "proper", "best", "like", "just", "me", "him", "her", "them", "us", "out", "up", "down", "maybe", "sample", "dummy", "test",
    "single", "half", "rough", "complete", "basic", "beautiful", "cool", "sweet", "single-line",
];

/// Openers that never start text meant to be typed as it is.
const VAGUE: &[&str] = &["something", "anything", "whatever", "random", "randomly", "gibberish"];

/// What follows the name of the piece: "essay on …", "prompt telling about …".
const TOPIC: &[&str] = &["about", "on", "regarding", "for", "telling", "saying", "explaining", "describing", "that", "which", "of", "asking", "thanking", "inviting"];

/// Do these words (lowercase, after the verb "type") describe a text instead of being it?
pub fn describes(l: &[&str]) -> bool {
    let Some(&first) = l.first() else { return false };
    if VAGUE.contains(&first) {
        return l.len() > 1;
    }
    let piece = |w: &&str| PIECE.contains(w);
    let opens = OPENS.contains(&first) || first.chars().all(|c| c.is_ascii_digit());
    if opens {
        // "a paragraph", "one whole paragraph level of game prompt", "like two lines"
        if l.iter().skip(1).take(7).any(|w| piece(w)) {
            return true;
        }
        // "just something about games"
        if l.iter().skip(1).take(4).any(|w| VAGUE.contains(w)) {
            return true;
        }
    }
    // "paragraph about Harry Potter", "essay on climate change": the piece leads and a topic follows.
    let to = matches!(first, "email" | "mail" | "message" | "letter" | "reply" | "invitation");
    piece(&first) && l.len() > 2 && l[1..].iter().take(3).any(|w| TOPIC.contains(w) || (to && *w == "to"))
}

/// Verbs that ask for text.
const VERBS: &[&str] = &["type", "write", "draft", "compose", "enter", "put", "add", "insert", "generate", "create", "make", "reply", "respond", "say", "fill"];

fn low_words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace(['’', '‘'], "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// The part of a request that describes text to be written ("one paragraph about a game"), if any.
pub fn brief_in(task: &str) -> Option<Vec<String>> {
    let w = low_words(task);
    for (i, v) in w.iter().enumerate() {
        if !VERBS.contains(&v.as_str()) {
            continue;
        }
        let rest: Vec<&str> = w[i + 1..].iter().map(String::as_str).collect();
        if describes(&rest) {
            return Some(w[i + 1..].to_vec());
        }
    }
    None
}

/// Is `typed` the request itself instead of the text that was asked for? True when the person asked for
/// something to be written and most of what is about to be typed is that very wording.
pub fn is_the_request(task: &str, typed: &str) -> bool {
    let Some(brief) = brief_in(task) else { return false };
    let t = low_words(typed);
    // A real text is longer than its description, and a title may well repeat the topic.
    if t.len() < 4 || t.len() > brief.len() + 6 {
        return false;
    }
    let run = longest_shared_run(&brief, &t);
    run >= 4 && run * 10 >= t.len() * 7
}

fn longest_shared_run(a: &[String], b: &[String]) -> usize {
    let mut best = 0;
    let mut prev = vec![0usize; b.len() + 1];
    for x in a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            if x == y {
                cur[j + 1] = prev[j] + 1;
                best = best.max(cur[j + 1]);
            }
        }
        prev = cur;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> bool {
        let w = low_words(s);
        describes(&w.iter().map(String::as_str).collect::<Vec<_>>())
    }

    #[test]
    fn descriptions_of_text_are_not_text() {
        // The first two are what MarsMelo really typed into Claude, word for word, on 28 December.
        for s in [
            "one paragraph level of game prompt",
            "randomly like one paragraph bro like just type a whole paragraph of a random prompt telling about a game or something",
            "a paragraph about Harry Potter",
            "paragraph about Harry Potter",
            "an essay on climate change",
            "two lines about my dog",
            "200 words on black holes",
            "something about games",
            "some random text",
            "like a short poem",
            "the summary of this page",
            "a polite reply",
            "me a nice caption",
            "email to Sam about the meeting",
        ] {
            assert!(d(s), "{s}");
        }
    }

    #[test]
    fn real_text_is_typed_as_it_is() {
        for s in [
            "hello there",
            "hey sam i'm running ten minutes late please start without me",
            "how about tomorrow at five",
            "message received",
            "note to self",
            "the quick brown fox",
            "random",
            "hello world and goodbye",
            "i will send the email tonight",
            "thank you for the lovely message",
            "marsmelo",
        ] {
            assert!(!d(s), "{s}");
        }
    }

    #[test]
    fn the_request_itself_is_caught_before_it_is_typed() {
        let task = "open Notes and type one paragraph about a survival game on an island";
        assert!(is_the_request(task, "one paragraph about a survival game on an island"));
        assert!(is_the_request(task, "One paragraph about a survival game."));
        assert!(!is_the_request(task, "The storm took the boat first. By morning Mara had a knife, a wet map and an island that did not want her there."));
        assert!(!is_the_request(task, "Survival game"), "a title may repeat the topic");
        assert!(!is_the_request("type hello there my old friend", "hello there my old friend"), "asked for word for word");
        assert!(!is_the_request("reply saying i will be there at five", "I will be there at five"));
    }
}
