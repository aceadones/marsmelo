//! The real `marsmelo` binary, talked to the way a coding agent does.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn data_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("mm-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn marsmelo(dir: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_marsmelo"));
    c.env("MARSMELO_DATA", dir).env_remove("OPENROUTER_API_KEY");
    c
}

#[test]
fn mcp_over_stdio_in_practice_mode_including_stop() {
    let dir = data_dir("mcp");
    let mut child = marsmelo(&dir).args(["mcp", "--practice"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut next = 0;
    let mut rpc = |method: &str, params: Value| -> (Value, Duration) {
        next += 1;
        let t = Instant::now();
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": next, "method": method, "params": params})).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], next);
        (v, t.elapsed())
    };
    let (init, _) = rpc("initialize", json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(init["result"]["serverInfo"]["name"], "marsmelo");
    let (list, _) = rpc("tools/list", json!({}));
    assert!(list["result"]["tools"].as_array().unwrap().len() >= 15);
    let (obs, _) = rpc("tools/call", json!({"name": "marsmelo_observe", "arguments": {"image": false}}));
    let text = obs["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"New Message\"") && text.contains("\"fence\""), "{text}");
    // The app is not running here: a risky key is refused, not performed.
    let (r, _) = rpc("tools/call", json!({"name": "marsmelo_key", "arguments": {"combo": "cmd+return"}}));
    assert_eq!(r["result"]["isError"], true);
    assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("needs_confirmation"));
    // Stop, timed from the first byte written to the answer read.
    let (stop, took) = rpc("tools/call", json!({"name": "marsmelo_stop", "arguments": {}}));
    assert!(stop["result"]["content"][0]["text"].as_str().unwrap().contains("stopped"));
    println!("real process: stop acknowledged in {:.2} ms", took.as_secs_f64() * 1000.0);
    assert!(took < Duration::from_millis(500), "{took:?}");
    let (r, _) = rpc("tools/call", json!({"name": "marsmelo_press", "arguments": {"id": 1}}));
    assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("\"stopped\""));
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

#[test]
fn print_config_gives_the_absolute_path_for_every_client() {
    let dir = data_dir("cfg");
    let out = marsmelo(&dir).args(["mcp", "--print-config"]).output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_marsmelo")).canonicalize().unwrap();
    let exe = exe.display().to_string();
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(&exe);
    assert!(text.contains(&serde_json::to_string(exe).unwrap()), "{text}");
    assert!(!text.contains("?"), "a path other programs can start: {text}");
    for want in ["mcpServers", "[mcp_servers.marsmelo]", "\"type\": \"local\""] {
        assert!(text.contains(want), "{want}");
    }
    let one = marsmelo(&dir).args(["mcp", "--print-config", "--client", "claude"]).output().unwrap();
    let v: Value = serde_json::from_slice(&one.stdout).unwrap();
    assert_eq!(v["mcpServers"]["marsmelo"]["args"], json!(["mcp"]));
}

#[test]
fn doctor_json_is_machine_readable() {
    let dir = data_dir("doctor");
    // The diagnostic only needs to see a key source. Never query the real Keychain here.
    let out = marsmelo(&dir).env("OPENROUTER_API_KEY", "fake-test-key").args(["doctor", "--json"]).output().unwrap();
    // Exit 1 only when a check failed (for example Accessibility not allowed to this terminal).
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.success(), v["ok"] == true);
    for k in ["permissions", "keys", "models", "agents", "connectors", "checks", "mcp", "signing"] {
        assert!(v.get(k).is_some(), "{k}");
    }
    assert!(v["checks"].as_array().unwrap().iter().any(|c| c["id"] == "accessibility"));
    for k in ["hardened_runtime", "microphone_entitlement", "warning"] {
        assert!(v["signing"].get(k).is_some(), "signing.{k}");
    }
}
