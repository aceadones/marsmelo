//! Minimal hand-written Model Context Protocol (newline-delimited JSON-RPC 2.0 over stdio).
//! Client: run a user-configured MCP server as a child process. Server: expose Marsmelo's tools.

mod client;
mod presets;
mod server;

pub use client::McpClient;
pub use presets::{Preset, presets};
pub use server::{ToolHandler, serve, serve_stdio};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn ok(t: impl Into<String>) -> Self {
        Self { text: t.into(), is_error: false }
    }
    pub fn err(t: impl Into<String>) -> Self {
        Self { text: t.into(), is_error: true }
    }
}
