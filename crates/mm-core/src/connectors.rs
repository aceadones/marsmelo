//! Connectors: user-added MCP servers whose tools the agent can call.

use anyhow::{Result, anyhow};
use mm_mcp::{McpClient, ToolInfo};
use mm_models::ToolSpec;
use mm_store::Connector;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use tokio::sync::RwLock;

#[derive(Clone, Debug, Serialize)]
pub struct ConnectorStatus {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub running: bool,
    pub tools: Vec<String>,
    pub error: Option<String>,
}

struct Live {
    client: McpClient,
    tools: Vec<ToolInfo>,
}

#[derive(Default)]
pub struct Connectors {
    live: RwLock<HashMap<String, Live>>,
    errors: RwLock<HashMap<String, String>>,
}

/// Tool names must be [a-zA-Z0-9_-]{1,64} for most model APIs.
pub fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    s.trim_matches('_').chars().take(20).collect()
}

fn tool_name(server: &str, tool: &str) -> String {
    let mut n = format!("mcp_{}__{}", slug(server), tool.replace(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-', "_"));
    n.truncate(64);
    n
}

impl Connectors {
    /// Start every enabled connector that is not running; stop removed ones.
    pub async fn sync(&self, wanted: &[Connector]) {
        let names: Vec<String> = wanted.iter().filter(|c| c.enabled && c.kind == "mcp-stdio").map(|c| c.name.clone()).collect();
        let stale: Vec<String> = self.live.read().await.keys().filter(|k| !names.contains(k)).cloned().collect();
        for name in stale {
            if let Some(l) = self.live.write().await.remove(&name) {
                l.client.shutdown().await;
            }
        }
        for c in wanted.iter().filter(|c| c.enabled && c.kind == "mcp-stdio") {
            if self.live.read().await.contains_key(&c.name) {
                continue;
            }
            match start(c).await {
                Ok(l) => {
                    self.errors.write().await.remove(&c.name);
                    self.live.write().await.insert(c.name.clone(), l);
                }
                Err(e) => {
                    self.errors.write().await.insert(c.name.clone(), format!("{e:#}"));
                }
            }
        }
    }

    pub async fn restart(&self, c: &Connector) -> Result<()> {
        if let Some(l) = self.live.write().await.remove(&c.name) {
            l.client.shutdown().await;
        }
        let l = start(c).await?;
        self.live.write().await.insert(c.name.clone(), l);
        self.errors.write().await.remove(&c.name);
        Ok(())
    }

    pub async fn status(&self, all: &[Connector]) -> Vec<ConnectorStatus> {
        let live = self.live.read().await;
        let errors = self.errors.read().await;
        all.iter()
            .map(|c| ConnectorStatus {
                id: c.id,
                name: c.name.clone(),
                enabled: c.enabled,
                running: live.contains_key(&c.name),
                tools: live.get(&c.name).map(|l| l.tools.iter().map(|t| t.name.clone()).collect()).unwrap_or_default(),
                error: errors.get(&c.name).cloned(),
            })
            .collect()
    }

    pub async fn tool_specs(&self) -> Vec<ToolSpec> {
        let live = self.live.read().await;
        let mut out = Vec::new();
        for (server, l) in live.iter() {
            for t in &l.tools {
                let mut params = t.input_schema.clone();
                if !params.is_object() {
                    params = serde_json::json!({"type": "object", "properties": {}});
                }
                out.push(ToolSpec {
                    name: tool_name(server, &t.name),
                    description: format!("[{server}] {}", t.description.chars().take(400).collect::<String>()),
                    parameters: params,
                });
            }
        }
        out
    }

    pub async fn names(&self) -> Vec<String> {
        self.live.read().await.keys().cloned().collect()
    }

    pub async fn call(&self, full_name: &str, args: Value) -> Result<(bool, String)> {
        let live = self.live.read().await;
        for (server, l) in live.iter() {
            for t in &l.tools {
                if tool_name(server, &t.name) == full_name {
                    let r = l.client.call_tool(&t.name, args).await?;
                    return Ok((!r.is_error, r.text));
                }
            }
        }
        Err(anyhow!("no connector tool named {full_name}"))
    }
}

async fn start(c: &Connector) -> Result<Live> {
    let client = McpClient::spawn(&c.name, &c.command, &c.args, &c.env).await?;
    let tools = client.list_tools().await?;
    Ok(Live { client, tools })
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::tool_name("My Files", "read_file"), "mcp_my_files__read_file");
        assert!(super::tool_name("x", &"a".repeat(100)).len() <= 64);
    }
}
