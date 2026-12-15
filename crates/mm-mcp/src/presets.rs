use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub command: String,
    pub args: Vec<String>,
    pub env_keys: Vec<String>,
    pub category: String,
}

fn p(id: &str, name: &str, desc: &str, command: &str, args: &[&str], env: &[&str], cat: &str) -> Preset {
    Preset {
        id: id.into(),
        name: name.into(),
        description: desc.into(),
        command: command.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        env_keys: env.iter().map(|s| s.to_string()).collect(),
        category: cat.into(),
    }
}

/// Well-known MCP servers launched via npx / uvx. Placeholders like `{path}` are filled by the UI.
pub fn presets() -> Vec<Preset> {
    vec![
        p("filesystem", "Filesystem", "Read and write files in a folder you choose.", "npx",
          &["-y", "@modelcontextprotocol/server-filesystem", "{path}"], &[], "Files"),
        p("memory", "Memory", "Persistent knowledge-graph memory.", "npx",
          &["-y", "@modelcontextprotocol/server-memory"], &[], "Knowledge"),
        p("sequential-thinking", "Sequential Thinking", "Step-by-step reasoning scratchpad.", "npx",
          &["-y", "@modelcontextprotocol/server-sequential-thinking"], &[], "Reasoning"),
        p("github", "GitHub", "Repos, issues and pull requests via a personal access token.", "npx",
          &["-y", "@modelcontextprotocol/server-github"], &["GITHUB_PERSONAL_ACCESS_TOKEN"], "Developer"),
        p("brave-search", "Brave Search", "Web and local search through the Brave API.", "npx",
          &["-y", "@modelcontextprotocol/server-brave-search"], &["BRAVE_API_KEY"], "Search"),
        p("playwright", "Playwright", "Drive a real browser: navigate, click, read pages.", "npx",
          &["-y", "@playwright/mcp@latest"], &[], "Browser"),
        p("puppeteer", "Puppeteer", "Browser automation and screenshots with Puppeteer.", "npx",
          &["-y", "@modelcontextprotocol/server-puppeteer"], &[], "Browser"),
        p("fetch", "Fetch", "Fetch web pages and convert them to markdown.", "uvx",
          &["mcp-server-fetch"], &[], "Web"),
        p("git", "Git", "Inspect and operate on a local git repository.", "uvx",
          &["mcp-server-git", "--repository", "{path}"], &[], "Developer"),
        p("sqlite", "SQLite", "Query a local SQLite database file.", "uvx",
          &["mcp-server-sqlite", "--db-path", "{path}"], &[], "Data"),
        p("time", "Time", "Current time and timezone conversion.", "uvx",
          &["mcp-server-time"], &[], "Utilities"),
    ]
}
