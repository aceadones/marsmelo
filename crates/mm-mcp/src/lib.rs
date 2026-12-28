//! Minimal hand-written Model Context Protocol (JSON-RPC 2.0).
//! Client: run a user-configured MCP server as a child process (stdio), or talk to one somewhere
//! else over HTTP, signing in when it asks. Server: expose Marsmelo's tools.

mod catalogue;
mod client;
mod http;
mod oauth;
mod presets;
mod server;
mod spawn_check;

pub use catalogue::{AuthSpec, Catalogue, Entry, catalogue};
pub use client::McpClient;
pub use http::{HttpClient, HttpConfig, KeyPlace, TokenSink, check_url};
pub use oauth::{NeedsSignIn, Opener, Tokens, cancel_sign_in, sign_in};
pub use presets::{Preset, presets};
pub use spawn_check::validate_spawn;
pub use server::{ToolHandler, serve, serve_stdio};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// A connected server, whichever way we talk to it.
pub enum Client {
    Stdio(Box<McpClient>),
    Http(Box<HttpClient>),
}

impl Client {
    pub fn alive(&self) -> bool {
        match self {
            Client::Stdio(c) => c.alive(),
            Client::Http(c) => c.alive(),
        }
    }

    pub async fn list_tools(&self) -> anyhow::Result<Vec<ToolInfo>> {
        match self {
            Client::Stdio(c) => c.list_tools().await,
            Client::Http(c) => c.list_tools().await,
        }
    }

    pub async fn call_tool(&self, tool: &str, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        match self {
            Client::Stdio(c) => c.call_tool(tool, args).await,
            Client::Http(c) => c.call_tool(tool, args).await,
        }
    }

    pub async fn shutdown(self) {
        match self {
            Client::Stdio(c) => (*c).shutdown().await,
            Client::Http(c) => (*c).shutdown().await,
        }
    }
}

/// Text from a server, made safe to keep: one line, no control or hidden direction characters,
/// no longer than `max`.
pub fn clean(s: &str, max: usize) -> String {
    let one: String = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Like [`clean`] for a tool's result: line breaks and tabs stay.
pub fn lines_only(s: &str) -> String {
    s.chars().filter(|c| matches!(c, '\n' | '\t') || !hidden(*c)).collect()
}

/// Control characters and the invisible ones that reorder or hide text.
fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// Unguessable text for PKCE and `state`.
pub(crate) fn random_b64(bytes: usize) -> anyhow::Result<String> {
    use base64::Engine;
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).map_err(|_| anyhow::anyhow!("no random numbers from the system"))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

/// A picture returned next to a tool's text (base64 data and its MIME type).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolImage {
    pub mime: String,
    pub data_b64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
    #[serde(default)]
    pub images: Vec<ToolImage>,
}

impl ToolResult {
    pub fn ok(t: impl Into<String>) -> Self {
        Self { text: t.into(), is_error: false, images: vec![] }
    }
    pub fn err(t: impl Into<String>) -> Self {
        Self { text: t.into(), is_error: true, images: vec![] }
    }
    pub fn with_image(mut self, mime: impl Into<String>, data_b64: impl Into<String>) -> Self {
        self.images.push(ToolImage { mime: mime.into(), data_b64: data_b64.into() });
        self
    }
}
