//! Minimal hand-written Model Context Protocol (newline-delimited JSON-RPC 2.0 over stdio).
//! Client: run a user-configured MCP server as a child process. Server: expose Marsmelo's tools.

mod client;
mod presets;
mod server;
mod spawn_check;

pub use client::McpClient;
pub use presets::{Preset, presets};
pub use spawn_check::validate_spawn;
pub use server::{ToolHandler, serve, serve_stdio};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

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
