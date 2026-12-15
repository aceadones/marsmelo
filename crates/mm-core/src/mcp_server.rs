//! Marsmelo as an MCP server: lets Claude Code, Codex and other agents use
//! Marsmelo's eyes and hands on this Mac ("marsmelo mcp").

use crate::Runtime;
use crate::events::Event;
use mm_mcp::{ToolHandler, ToolInfo, ToolResult};
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub struct MarsmeloTools {
    pub rt: Arc<Runtime>,
}

fn info(name: &str, description: &str, schema: Value) -> ToolInfo {
    ToolInfo { name: name.into(), description: description.into(), input_schema: schema }
}

impl ToolHandler for MarsmeloTools {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![
            info("read_screen", "List the front window's buttons, fields and text as numbered elements.",
                 json!({"type": "object", "properties": {}})),
            info("press", "Press element [id] from the last read_screen.",
                 json!({"type": "object", "properties": {"id": {"type": "integer"}}, "required": ["id"]})),
            info("set_text", "Replace the text of field [id] from the last read_screen.",
                 json!({"type": "object", "properties": {"id": {"type": "integer"}, "text": {"type": "string"}}, "required": ["id", "text"]})),
            info("type_text", "Type text into the focused element.",
                 json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]})),
            info("key", "Press a shortcut like cmd+n or return.",
                 json!({"type": "object", "properties": {"combo": {"type": "string"}}, "required": ["combo"]})),
            info("open_app", "Open or switch to an app.",
                 json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]})),
            info("run_task", "Let Marsmelo do a whole task in the Mac's apps and return a summary.",
                 json!({"type": "object", "properties": {"task": {"type": "string"}}, "required": ["task"]})),
        ]
    }

    fn call(&self, name: String, args: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
        Box::pin(async move {
            let s = self.rt.settings();
            let d = self.rt.desktop(&s);
            // Checked conversion: an id above u32::MAX must not wrap onto a real element.
            let id = args["id"].as_u64().and_then(|v| u32::try_from(v).ok());
            if matches!(name.as_str(), "press" | "set_text") && id.is_none() {
                return ToolResult::err("id must be an element number from read_screen".to_string());
            }
            let id = id.unwrap_or(0);
            let text = args["text"].as_str().unwrap_or("").to_string();
            let r: anyhow::Result<String> = match name.as_str() {
                "read_screen" => tokio::task::spawn_blocking(move || d.snapshot().map(|v| v.text)).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
                "press" => tokio::task::spawn_blocking(move || d.press(id).map(|ok| if ok { "pressed".into() } else { "no press action; try another element".into() })).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
                "set_text" => tokio::task::spawn_blocking(move || d.set_text(id, &text).map(|ok| if ok { "set".into() } else { "field is not editable directly".into() })).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
                "type_text" => tokio::task::spawn_blocking(move || d.type_text(&text).map(|_| "typed".into())).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
                "key" => {
                    let c = args["combo"].as_str().unwrap_or("").to_string();
                    tokio::task::spawn_blocking(move || d.key(&c).map(|_| "pressed".into())).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")))
                }
                "open_app" => {
                    let n = args["name"].as_str().unwrap_or("").to_string();
                    tokio::task::spawn_blocking(move || d.open_app(&n).map(|_| "opened".into())).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")))
                }
                "run_task" => {
                    let task = args["task"].as_str().unwrap_or("").to_string();
                    // Over MCP nobody watches the countdown: refuse risky actions.
                    let rt = self.rt.clone();
                    let emit: crate::agent::Emit = Arc::new(move |e: Event| {
                        if let Event::Confirm { id, .. } = e {
                            rt.control(crate::events::Control::Cancel { id });
                        }
                    });
                    self.rt.run_task(&task, None, emit).await.map(|o| format!("{}: {}", o.status.as_str(), o.summary))
                }
                other => Err(anyhow::anyhow!("unknown tool {other}")),
            };
            match r {
                Ok(t) => ToolResult::ok(t),
                Err(e) => ToolResult::err(format!("{e:#}")),
            }
        })
    }
}
