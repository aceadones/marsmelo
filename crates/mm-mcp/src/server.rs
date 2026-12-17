use crate::{PROTOCOL_VERSION, ToolInfo, ToolResult};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

pub trait ToolHandler: Send + Sync + 'static {
    fn tools(&self) -> Vec<ToolInfo>;
    fn call(&self, name: String, args: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>>;
    /// MCP tool hints (`readOnlyHint`, `destructiveHint`, ...) for one tool, if any.
    fn annotations(&self, _name: &str) -> Option<Value> {
        None
    }
    /// A short guide shown to the agent in the `initialize` answer.
    fn instructions(&self) -> Option<String> {
        None
    }
    /// The client went away (its input closed). Stop whatever is still running.
    fn closed(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async {})
    }
}

/// How long calls already in flight may finish after the client closes its input.
const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// Serve MCP on this process's stdin/stdout until stdin closes.
pub async fn serve_stdio<H: ToolHandler>(server_name: &str, version: &str, handler: Arc<H>) -> Result<()> {
    serve(server_name, version, handler, tokio::io::stdin(), tokio::io::stdout()).await
}

/// Serve MCP over any pair of streams. Each `tools/call` runs on its own task, so a slow call
/// never holds up the next message: a `stop` sent while a task runs is read and answered at once.
pub async fn serve<H: ToolHandler, R: AsyncRead + Unpin + Send, W: AsyncWrite + Unpin + Send>(
    server_name: &str,
    version: &str,
    handler: Arc<H>,
    reader: R,
    mut writer: W,
) -> Result<()> {
    let mut lines = BufReader::new(reader).lines();
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let mut calls: JoinSet<()> = JoinSet::new();
    let mut running: HashMap<String, AbortHandle> = HashMap::new();
    loop {
        tokio::select! {
            biased;
            // Answers from finished calls go out first, so output never waits behind new input.
            Some(reply) = rx.recv() => send(&mut writer, &reply).await?,
            line = lines.next_line() => {
                let Some(line) = line? else { break };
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
                let Some(id) = msg.get("id").cloned() else {
                    // A notification: the only one that matters is a cancelled call.
                    if method == "notifications/cancelled"
                        && let Some(h) = msg.pointer("/params/requestId").and_then(request_key).and_then(|k| running.remove(&k))
                    {
                        h.abort();
                    }
                    continue;
                };
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                match method {
                    "initialize" => {
                        const SUPPORTED: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
                        let pv = params
                            .get("protocolVersion")
                            .and_then(|v| v.as_str())
                            .filter(|v| SUPPORTED.contains(v))
                            .unwrap_or(PROTOCOL_VERSION);
                        let mut result = json!({
                            "protocolVersion": pv,
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": server_name, "version": version}
                        });
                        if let Some(text) = handler.instructions() {
                            result["instructions"] = json!(text);
                        }
                        send(&mut writer, &ok(&id, result)).await?;
                    }
                    "ping" => send(&mut writer, &ok(&id, json!({}))).await?,
                    "tools/list" => {
                        let tools: Vec<Value> = handler
                            .tools()
                            .into_iter()
                            .map(|t| {
                                let mut v = json!({"name": t.name, "description": t.description, "inputSchema": t.input_schema});
                                if let Some(a) = handler.annotations(&t.name) {
                                    v["annotations"] = a;
                                }
                                v
                            })
                            .collect();
                        send(&mut writer, &ok(&id, json!({"tools": tools}))).await?;
                    }
                    "tools/call" => {
                        let Some(name) = params.get("name").and_then(|n| n.as_str()) else {
                            send(&mut writer, &error(&id, -32602, "Missing tool name")).await?;
                            continue;
                        };
                        if !handler.tools().iter().any(|t| t.name == name) {
                            send(&mut writer, &error(&id, -32602, &format!("Unknown tool: {name}"))).await?;
                            continue;
                        }
                        let args = match params.get("arguments") {
                            None | Some(Value::Null) => json!({}),
                            Some(a) if a.is_object() => a.clone(),
                            Some(_) => {
                                send(&mut writer, &error(&id, -32602, "arguments must be an object")).await?;
                                continue;
                            }
                        };
                        let (h, name, tx2) = (handler.clone(), name.to_string(), tx.clone());
                        let key = request_key(&id);
                        let abort = calls.spawn(async move {
                            let r = h.call(name, args).await;
                            let mut content = vec![json!({"type": "text", "text": r.text})];
                            for img in &r.images {
                                content.push(json!({"type": "image", "mimeType": img.mime, "data": img.data_b64}));
                            }
                            let _ = tx2.send(ok(&id, json!({"content": content, "isError": r.is_error})));
                        });
                        if let Some(k) = key {
                            running.insert(k, abort);
                        }
                    }
                    other => send(&mut writer, &error(&id, -32601, &format!("Method not found: {other}"))).await?,
                }
            }
        }
    }
    // The client closed its input. Calls in flight may still answer, for a little while.
    let deadline = tokio::time::sleep(CLOSE_GRACE);
    tokio::pin!(deadline);
    while !calls.is_empty() {
        tokio::select! {
            biased;
            Some(reply) = rx.recv() => send(&mut writer, &reply).await?,
            _ = calls.join_next() => {}
            _ = &mut deadline => {
                handler.closed().await;
                calls.abort_all();
                break;
            }
        }
    }
    while let Ok(reply) = rx.try_recv() {
        send(&mut writer, &reply).await?;
    }
    handler.closed().await;
    Ok(())
}

/// A JSON-RPC id as a map key (numbers and strings never collide).
fn request_key(id: &Value) -> Option<String> {
    match id {
        Value::Number(n) => Some(format!("n{n}")),
        Value::String(s) => Some(format!("s{s}")),
        _ => None,
    }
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

    async fn talk_with<H: ToolHandler>(h: Arc<H>, input: &str) -> Vec<Value> {
        let mut out: Vec<u8> = vec![];
        serve("t", "0", h, input.as_bytes(), &mut out).await.unwrap();
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    async fn talk(input: &str) -> Vec<Value> {
        talk_with(Arc::new(NoTools), input).await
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

    #[tokio::test]
    async fn unknown_tool_and_bad_arguments_are_protocol_errors() {
        let r = talk(concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{}}\n",
        ))
        .await;
        assert_eq!(r[0]["error"]["code"], -32602);
        assert_eq!(r[1]["error"]["code"], -32602);
    }

    struct Slow;
    impl ToolHandler for Slow {
        fn tools(&self) -> Vec<ToolInfo> {
            vec![
                ToolInfo { name: "slow".into(), description: "".into(), input_schema: json!({"type": "object"}) },
                ToolInfo { name: "quick".into(), description: "".into(), input_schema: json!({"type": "object"}) },
            ]
        }
        fn call(&self, name: String, _: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
            Box::pin(async move {
                if name == "slow" {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
                ToolResult::ok(name)
            })
        }
    }

    #[tokio::test]
    async fn a_quick_call_is_answered_while_a_slow_one_runs() {
        let (client, server) = tokio::io::duplex(8192);
        let (sr, sw) = tokio::io::split(server);
        let task = tokio::spawn(serve("s", "0", Arc::new(Slow), sr, sw));
        let (cr, mut cw) = tokio::io::split(client);
        let mut lines = BufReader::new(cr).lines();
        let call = |id: u32, name: &str| format!("{}\n", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":{}}}));
        cw.write_all(call(1, "slow").as_bytes()).await.unwrap();
        cw.write_all(call(2, "quick").as_bytes()).await.unwrap();
        let first: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        let second: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(first["id"], 2, "the quick call must not wait for the slow one");
        assert_eq!(second["id"], 1);
        drop(cw);
        drop(lines);
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn closing_input_lets_a_running_call_answer_first() {
        let r = talk_with(Arc::new(Slow), "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"slow\"}}\n").await;
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["result"]["content"][0]["text"], "slow");
    }

    #[tokio::test]
    async fn images_travel_next_to_the_text() {
        struct Pic;
        impl ToolHandler for Pic {
            fn tools(&self) -> Vec<ToolInfo> {
                vec![ToolInfo { name: "pic".into(), description: "".into(), input_schema: json!({"type": "object"}) }]
            }
            fn call(&self, _: String, _: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
                Box::pin(async { ToolResult::ok("see").with_image("image/jpeg", "QUJD") })
            }
        }
        let r = talk_with(Arc::new(Pic), "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"pic\"}}\n").await;
        let c = &r[0]["result"]["content"];
        assert_eq!(c[0]["type"], "text");
        assert_eq!(c[1]["type"], "image");
        assert_eq!(c[1]["mimeType"], "image/jpeg");
        assert_eq!(c[1]["data"], "QUJD");
    }
}
