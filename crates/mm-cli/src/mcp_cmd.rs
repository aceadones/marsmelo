//! `marsmelo mcp`: serve Marsmelo to coding agents, and print the settings that connect them.

use serde_json::json;
use std::path::Path;

/// A TOML basic string (quotes and backslashes escaped).
fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub struct Snippet {
    pub client: &'static str,
    /// Where it goes.
    pub file: &'static str,
    pub body: String,
}

/// Ready-to-paste settings for each coding agent, with the absolute path to this binary.
pub fn snippets(exe: &Path) -> Vec<Snippet> {
    let exe = exe.display().to_string();
    let stdio = json!({"mcpServers": {"marsmelo": {"command": exe, "args": ["mcp"]}}});
    let pretty = |v: &serde_json::Value| serde_json::to_string_pretty(v).unwrap_or_default();
    vec![
        Snippet { client: "claude", file: ".mcp.json (project) or `claude mcp add` with the same command", body: pretty(&stdio) },
        Snippet { client: "cursor", file: ".cursor/mcp.json (project) or ~/.cursor/mcp.json", body: pretty(&stdio) },
        Snippet {
            client: "codex",
            file: "~/.codex/config.toml",
            body: format!("[mcp_servers.marsmelo]\ncommand = {}\nargs = [\"mcp\"]\n", toml_str(&exe)),
        },
        Snippet {
            client: "opencode",
            file: "opencode.json (project) or ~/.config/opencode/opencode.json",
            body: pretty(&json!({
                "$schema": "https://opencode.ai/config.json",
                "mcp": {"servers": {"marsmelo": {"type": "local", "command": [exe, "mcp"]}}}
            })),
        },
    ]
}

/// The command to print for `marsmelo mcp --print-config [--client X]`.
pub fn print_config(exe: &Path, client: Option<&str>) -> anyhow::Result<()> {
    let all = snippets(exe);
    if let Some(c) = client {
        let c = match c {
            "claude-code" | "claude_code" => "claude",
            other => other,
        };
        let Some(s) = all.iter().find(|s| s.client == c) else {
            anyhow::bail!("unknown client '{c}': use claude, cursor, codex or opencode");
        };
        println!("{}", s.body.trim_end());
        return Ok(());
    }
    for s in &all {
        println!("# {}: {}\n{}\n", s.client, s.file, s.body.trim_end());
    }
    println!("# Older OpenCode versions list the server directly under \"mcp\" (no \"servers\" level).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn every_client_gets_the_absolute_path_and_the_mcp_argument() {
        let exe = PathBuf::from("/Applications/Mars Melo/marsmelo");
        let all = snippets(&exe);
        assert_eq!(all.iter().map(|s| s.client).collect::<Vec<_>>(), ["claude", "cursor", "codex", "opencode"]);
        for s in &all {
            assert!(s.body.contains("/Applications/Mars Melo/marsmelo"), "{}", s.client);
        }
        let claude: serde_json::Value = serde_json::from_str(&all[0].body).unwrap();
        assert_eq!(claude["mcpServers"]["marsmelo"]["args"], json!(["mcp"]));
        let opencode: serde_json::Value = serde_json::from_str(&all[3].body).unwrap();
        assert_eq!(opencode["mcp"]["servers"]["marsmelo"]["command"], json!(["/Applications/Mars Melo/marsmelo", "mcp"]));
        assert!(all[2].body.starts_with("[mcp_servers.marsmelo]"));
    }

    #[test]
    fn toml_strings_escape_quotes_and_backslashes() {
        assert_eq!(toml_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn unknown_clients_are_refused() {
        assert!(print_config(Path::new("/x"), Some("emacs")).is_err());
    }
}
