//! The plugins MarsMelo offers on its Plugins page: well-known public MCP servers.
//!
//! The list is data (`catalogue.json`), with the date each address was last checked against the
//! vendor's own pages and public metadata. Nothing is fetched at run time: a server that moves is
//! fixed by editing the file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalogue {
    /// The day the addresses were last checked (YYYY-MM-DD).
    pub checked: String,
    pub servers: Vec<Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    /// "remote" (has `url`) or "local" (has `command`).
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env_keys: Vec<String>,
    pub auth: AuthSpec,
    pub homepage: String,
    /// Something the person should know before connecting.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AuthSpec {
    /// "none", "oauth" or "key".
    #[serde(rename = "type")]
    pub kind: String,
    /// A remote server's key goes in this header (after `prefix`) ...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub header: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// ... or in this part of the address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub query: String,
    /// What the vendor calls the key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Where the person gets the key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
}

pub fn catalogue() -> Catalogue {
    serde_json::from_str(include_str!("catalogue.json")).expect("catalogue.json is checked by a test")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn every_entry_is_complete_and_safe_to_start() {
        let c = catalogue();
        assert!((25..=40).contains(&c.servers.len()), "{}", c.servers.len());
        assert_eq!(c.checked.len(), 10);
        let categories = ["Work", "Code", "Search and web", "Design", "Files", "Data", "Money", "Home and media"];
        let mut ids = std::collections::HashSet::new();
        for e in &c.servers {
            assert!(ids.insert(&e.id), "{} twice", e.id);
            assert!(categories.contains(&e.category.as_str()), "{}: {}", e.id, e.category);
            assert!(!e.name.is_empty() && !e.description.is_empty() && e.homepage.starts_with("https://"), "{}", e.id);
            assert!(["none", "oauth", "key"].contains(&e.auth.kind.as_str()), "{}", e.id);
            if e.auth.kind == "key" {
                assert!(e.auth.page.starts_with("https://"), "{} has no page for its key", e.id);
            }
            match e.kind.as_str() {
                "remote" => {
                    crate::check_url(&e.url).unwrap_or_else(|m| panic!("{}: {m}", e.id));
                    assert!(e.command.is_empty() && e.env_keys.is_empty(), "{}", e.id);
                    assert!(e.auth.kind != "key" || !e.auth.header.is_empty() != !e.auth.query.is_empty(), "{}", e.id);
                }
                "local" => {
                    let args: Vec<String> = e.args.iter().map(|a| a.replace("{path}", "/Users/me/Documents")).collect();
                    let env: BTreeMap<String, String> = e.env_keys.iter().map(|k| (k.clone(), "tok".into())).collect();
                    crate::validate_spawn(&e.command, &args, &env).unwrap_or_else(|m| panic!("{}: {m}", e.id));
                    assert_eq!(e.auth.kind == "key", !e.env_keys.is_empty(), "{}", e.id);
                }
                other => panic!("{}: {other}", e.id),
            }
        }
    }

    #[test]
    fn the_names_people_look_for_are_there() {
        let c = catalogue();
        let ids: Vec<&str> = c.servers.iter().map(|e| e.id.as_str()).collect();
        for want in ["firecrawl", "github", "notion", "linear", "atlassian", "sentry", "figma", "canva", "stripe", "paypal", "supabase", "vercel", "cloudflare", "huggingface", "context7", "exa", "brave-search", "zapier", "playwright", "filesystem"] {
            assert!(ids.contains(&want), "{want}");
        }
        for p in crate::presets() {
            assert!(ids.contains(&p.id.as_str()), "the old preset {} is gone", p.id);
        }
    }
}
