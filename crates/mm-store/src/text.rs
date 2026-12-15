//! Small text helpers shared by memory and skill matching.

use std::collections::BTreeSet;

/// Lowercase, collapse whitespace, strip trailing punctuation.
pub(crate) fn normalize(s: &str) -> String {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    collapsed
        .trim_end_matches(|c: char| ".,!?;:…".contains(c) || c.is_whitespace())
        .to_string()
}

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "are", "but", "not", "you", "all", "any", "can", "had", "her", "was",
    "one", "our", "out", "has", "have", "with", "this", "that", "from", "they", "will", "would",
    "there", "their", "what", "when", "where", "which", "who", "whom", "how", "why", "your",
    "about", "into", "than", "then", "them", "these", "those", "been", "being", "were", "does",
    "did", "doing", "just", "also", "very", "some", "more", "most", "such", "only", "own",
    "same", "too", "its", "his", "him", "she", "let", "get", "got", "please", "should", "could",
    "might", "must", "shall", "may", "again", "here", "each", "other", "over", "under",
];

/// Distinct meaningful words (>= 3 chars, no stopwords), lightly stemmed.
pub(crate) fn words(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .map(|w| {
            if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
                w[..w.len() - 1].to_string()
            } else {
                w
            }
        })
        .collect()
}

/// Number of query words that appear in the target word set.
pub(crate) fn overlap(query: &BTreeSet<String>, target: &BTreeSet<String>) -> usize {
    query.iter().filter(|w| target.contains(*w)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_works() {
        assert_eq!(normalize("  Likes   DARK mode!! "), "likes dark mode");
        assert_eq!(normalize("a, b."), "a, b");
    }

    #[test]
    fn words_filters() {
        let w = words("The user likes Dark-mode in VS Code");
        assert!(w.contains("user") && w.contains("like") && w.contains("dark"));
        assert!(!w.contains("the") && !w.contains("in") && !w.contains("vs"));
    }
}
