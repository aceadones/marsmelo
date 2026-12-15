//! Toy MCP server (echo/add) used by tests and as a reference.
use mm_mcp::{ToolHandler, ToolInfo, ToolResult, serve_stdio};
use serde_json::{Value, json};
use std::{future::Future, pin::Pin, sync::Arc};

struct Toy;

impl ToolHandler for Toy {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![
            ToolInfo {
                name: "echo".into(),
                description: "Echo text".into(),
                input_schema: json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}),
            },
            ToolInfo {
                name: "add".into(),
                description: "Add two numbers".into(),
                input_schema: json!({"type":"object","properties":{"a":{"type":"number"},"b":{"type":"number"}},"required":["a","b"]}),
            },
        ]
    }
    fn call(&self, name: String, args: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
        Box::pin(async move {
            match name.as_str() {
                "echo" => ToolResult::ok(args["text"].as_str().unwrap_or("")),
                "add" => match (args["a"].as_f64(), args["b"].as_f64()) {
                    (Some(a), Some(b)) => ToolResult::ok((a + b).to_string()),
                    _ => ToolResult::err("a and b must be numbers"),
                },
                _ => ToolResult::err(format!("unknown tool {name}")),
            }
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    serve_stdio("echo-server", "0.1.0", Arc::new(Toy)).await
}
