use crate::{PROTOCOL_VERSION, ToolInfo, ToolResult};
use anyhow::Result;
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub trait ToolHandler: Send + Sync + 'static {
    fn tools(&self) -> Vec<ToolInfo>;
    fn call(&self, name: String, args: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>>;
}

/// Serve MCP on this process's stdin/stdout until stdin closes.
pub async fn serve_stdio<H: ToolHandler>(server_name: &str, version: &str, handler: Arc<H>) -> Result<()> {
    serve(server_name, version, handler, tokio::io::stdin(), tokio::io::stdout()).await
}

pub async fn serve<H: ToolHandler, R: AsyncRead + Unpin + Send, W: AsyncWrite + Unpin + Send>(
    server_name: &str,
    version: &str,
    handler: Arc<H>,
    reader: R,
    mut writer: W,
) -> Result<()> {
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                let r = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("Parse error: {e}")}});
                send(&mut writer, &r).await?;
                continue;
            }
        };
        // A request must be a JSON object with jsonrpc "2.0".
        if !msg.is_object() || msg.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
            let id = msg.get("id").filter(|v| v.is_string() || v.is_number()).cloned().unwrap_or(Value::Null);
            send(&mut writer, &error(&id, -32600, "Invalid request: expected a JSON-RPC 2.0 object")).await?;
            continue;
        }
        let Some(method) = msg.get("method").and_then(|m| m.as_str()) else {
            if let Some(id) = msg.get("id").filter(|_| msg.get("result").is_none() && msg.get("error").is_none()) {
                send(&mut writer, &error(id, -32600, "Invalid request: missing method")).await?;
            }
            continue;
        };
        let Some(id) = msg.get("id").cloned() else { continue }; // notification
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let reply = match method {
            "initialize" => {
                const SUPPORTED: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
                let pv = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .filter(|v| SUPPORTED.contains(v))
                    .unwrap_or(PROTOCOL_VERSION);
                ok(&id, json!({
                    "protocolVersion": pv,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": server_name, "version": version}
                }))
            }
            "ping" => ok(&id, json!({})),
            "tools/list" => {
                let tools: Vec<Value> = handler
                    .tools()
                    .into_iter()
                    .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.input_schema}))
                    .collect();
                ok(&id, json!({"tools": tools}))
            }
            "tools/call" => match params.get("name").and_then(|n| n.as_str()) {
                None => error(&id, -32602, "Missing tool name"),
                Some(name) => {
                    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    let r = handler.call(name.to_string(), args).await;
                    ok(&id, json!({"content":[{"type":"text","text":r.text}],"isError":r.is_error}))
                }
            },
            other => error(&id, -32601, &format!("Method not found: {other}")),
        };
        send(&mut writer, &reply).await?;
    }
    Ok(())
}

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
async fn send<W: AsyncWrite + Unpin>(w: &mut W, v: &Value) -> Result<()> {
    let mut s = serde_json::to_string(v)?;
    s.push('\n');
    w.write_all(s.as_bytes()).await?;
    w.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoTools;
    impl ToolHandler for NoTools {
        fn tools(&self) -> Vec<ToolInfo> {
            vec![]
        }
        fn call(&self, _: String, _: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
            Box::pin(async { ToolResult::ok("x".to_string()) })
        }
    }

    async fn talk(input: &str) -> Vec<Value> {
        let mut out: Vec<u8> = vec![];
        serve("t", "0", Arc::new(NoTools), input.as_bytes(), &mut out).await.unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[tokio::test]
    async fn malformed_envelopes_get_invalid_request() {
        let r = talk("{\"jsonrpc\":\"1.0\",\"id\":4,\"method\":\"ping\"}\n42\n[1]\n\"x\"\n{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n").await;
        assert_eq!(r.len(), 5);
        assert_eq!(r[0]["error"]["code"], -32600);
        assert_eq!(r[0]["id"], 4);
        for v in &r[1..4] {
            assert_eq!(v["error"]["code"], -32600);
            assert!(v["id"].is_null());
        }
        assert_eq!(r[4]["id"], 5);
        assert!(r[4]["result"].is_object());
    }
}
