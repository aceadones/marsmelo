use mm_mcp::{McpClient, ToolHandler, ToolInfo, ToolResult, presets, serve};
use serde_json::{Value, json};
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Toy;
impl ToolHandler for Toy {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![ToolInfo { name: "add".into(), description: "add".into(), input_schema: json!({"type":"object"}) }]
    }
    fn call(&self, name: String, args: Value) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
        Box::pin(async move {
            if name == "add" {
                ToolResult::ok((args["a"].as_i64().unwrap_or(0) + args["b"].as_i64().unwrap_or(0)).to_string())
            } else {
                ToolResult::err("nope")
            }
        })
    }
}

#[tokio::test]
async fn serve_over_duplex() {
    let (client_side, server_side) = tokio::io::duplex(8192);
    let (sr, sw) = tokio::io::split(server_side);
    let task = tokio::spawn(serve("toy", "1.0", Arc::new(Toy), sr, sw));
    let (cr, mut cw) = tokio::io::split(client_side);
    let mut lines = BufReader::new(cr).lines();

    async fn rpc(cw: &mut (impl AsyncWriteExt + Unpin), v: Value) {
        cw.write_all(format!("{v}\n").as_bytes()).await.unwrap();
    }

    rpc(&mut cw, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).await;
    let r: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(r["result"]["serverInfo"]["name"], "toy");
    assert!(r["result"]["capabilities"]["tools"].is_object());

    rpc(&mut cw, json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await;
    rpc(&mut cw, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await;
    let r: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(r["id"], 2);
    assert_eq!(r["result"]["tools"][0]["name"], "add");

    rpc(&mut cw, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add","arguments":{"a":2,"b":3}}})).await;
    let r: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(r["result"]["content"][0]["text"], "5");
    assert_eq!(r["result"]["isError"], false);

    rpc(&mut cw, json!({"jsonrpc":"2.0","id":4,"method":"ping"})).await;
    let r: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(r["result"], json!({}));

    rpc(&mut cw, json!({"jsonrpc":"2.0","id":5,"method":"bogus"})).await;
    let r: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(r["error"]["code"], -32601);

    drop(cw);
    drop(lines);
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn client_against_example_binary() {
    let out = std::process::Command::new(env!("CARGO"))
        .args(["build", "-q", "-p", "mm-mcp", "--example", "echo_server", "--message-format=json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let bin = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact" && v["target"]["name"] == "echo_server")
        .filter_map(|v| v["executable"].as_str().map(str::to_string))
        .next_back()
        .expect("echo_server executable path");

    let c = McpClient::spawn("echo", &bin, &[], &BTreeMap::new()).await.unwrap();
    assert_eq!(c.server_name().as_deref(), Some("echo-server"));
    let tools = c.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    let r = c.call_tool("echo", json!({"text":"hi"})).await.unwrap();
    assert_eq!(r.text, "hi");
    assert!(!r.is_error);
    let r = c.call_tool("add", json!({"a":1.5,"b":2})).await.unwrap();
    assert_eq!(r.text, "3.5");
    let r = c.call_tool("add", json!({"a":"x"})).await.unwrap();
    assert!(r.is_error);
    c.shutdown().await;
}

#[tokio::test]
async fn spawn_failure_is_error() {
    assert!(McpClient::spawn("x", "/nonexistent/binary", &[], &BTreeMap::new()).await.is_err());
}

#[test]
fn presets_sane() {
    let p = presets();
    assert!(p.len() >= 10);
    assert!(p.iter().all(|x| x.command == "npx" || x.command == "uvx"));
}
