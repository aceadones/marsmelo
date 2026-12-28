//! What MarsMelo knows about macOS, apps and sites: short notes a model reads in the middle of a task.
//!
//! The notes are the Markdown files in `data/`; `check.mjs` beside this crate keeps them in shape.

/// Every note as (slug, text), sorted by slug. The text starts with its `---` header.
pub const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/files.rs"));

#[cfg(test)]
mod tests {
    use super::FILES;

    #[test]
    fn every_note_is_built_in_with_its_header() {
        assert!(FILES.iter().any(|(slug, _)| *slug == "finder"));
        assert!(FILES.iter().all(|(slug, text)| *slug != "INDEX" && text.starts_with("---\nname: ")));
    }
}
