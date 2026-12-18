//! `marsmelo doctor`: what works on this Mac and what to fix, as data. The command-line tool
//! prints it as text, or as JSON (`--json`) for a coding agent to read.

use crate::Runtime;
use crate::applink::{AppLink, SocketLink};
use mm_mcp::ToolHandler;
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

/// One thing that was checked. `fix` is a single instruction or command, when there is one.
#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub version: &'static str,
    pub binary: String,
    pub data_dir: String,
    /// False when any check failed (warnings do not count).
    pub ok: bool,
    pub permissions: crate::desktop::Permissions,
    pub keys: serde_json::Value,
    pub models: serde_json::Value,
    pub agents: Vec<serde_json::Value>,
    pub connectors: Vec<serde_json::Value>,
    pub app: serde_json::Value,
    pub mcp: serde_json::Value,
    pub checks: Vec<Check>,
}

fn check(id: &'static str, status: Status, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check { id, status, detail: detail.into(), fix: fix.map(String::from) }
}

/// Environment variables that can carry a model key, as present / absent. Values are never read out.
fn env_keys() -> serde_json::Value {
    let mut m = serde_json::Map::new();
    for (var, _) in mm_models::connect::KEY_ENV_VARS {
        m.insert((*var).into(), serde_json::json!(std::env::var(var).is_ok_and(|v| !v.trim().is_empty())));
    }
    m.into()
}

pub async fn report(rt: &Arc<Runtime>, exe: &Path) -> Report {
    report_with_saved_key(rt, exe, false).await
}

pub async fn report_with_saved_key(rt: &Arc<Runtime>, exe: &Path, check_saved_key: bool) -> Report {
    let perms = crate::desktop::permissions();
    let s = rt.settings();
    let key_source = rt.diagnostic_key_source(check_saved_key);
    let local_model = s.provider == "openai-compatible" && crate::privacy::is_local_url(&s.base_url);
    let link = SocketLink::new(&rt.data_dir);
    let app_running = link.reachable().await;
    let agents = mm_agents::detect_installed();
    let connectors = rt.connector_status().await;
    let tool_names: Vec<String> = crate::mcp_server::MarsmeloTools::new(rt.clone()).tools().into_iter().map(|t| t.name).collect();
    let exe_s = exe.display().to_string();

    let mut checks = vec![
        if perms.accessibility {
            check("accessibility", Status::Ok, "allowed", None)
        } else {
            check(
                "accessibility",
                Status::Fail,
                "Accessibility is not allowed, so Marsmelo cannot read or press anything",
                Some("Open System Settings > Privacy & Security > Accessibility and switch on Marsmelo (or the terminal that runs it)"),
            )
        },
        if perms.screen_recording {
            check("screen_recording", Status::Ok, "allowed", None)
        } else {
            check(
                "screen_recording",
                Status::Warn,
                "Screen Recording is not allowed: marsmelo_observe returns the element list but no screenshot",
                Some("Open System Settings > Privacy & Security > Screen Recording and switch on Marsmelo"),
            )
        },
        match (key_source, local_model) {
            (Some(src), _) => check("model_key", Status::Ok, format!("a model key was found ({src})"), None),
            (None, true) => check("model_key", Status::Ok, "a local model needs no key", None),
            (None, false) if !check_saved_key => check("model_key", Status::Warn, "no environment key; saved credentials were not checked", Some("marsmelo doctor --check-key")),
            (None, false) => check(
                "model_key",
                Status::Warn,
                "no model key: marsmelo_run_task uses the offline demo brain. The other MCP tools do not need a key",
                Some("marsmelo connect --key <your key> --save"),
            ),
        },
        if app_running {
            check("app", Status::Ok, "the Marsmelo app is running, so risky steps can be confirmed", None)
        } else {
            check(
                "app",
                Status::Warn,
                "the Marsmelo app is not running: risky steps over MCP (send, delete, pay, post) are refused, and highlights cannot be drawn",
                Some("open -a Marsmelo"),
            )
        },
    ];
    for c in &connectors {
        if c.enabled && !c.running {
            checks.push(check("connector", Status::Warn, format!("{}: {}", c.name, c.error.clone().unwrap_or_else(|| "configured; execution not probed".into())), None));
        }
    }
    let ok = !checks.iter().any(|c| c.status == Status::Fail);

    Report {
        version: env!("CARGO_PKG_VERSION"),
        binary: exe_s.clone(),
        data_dir: rt.data_dir.display().to_string(),
        ok,
        permissions: perms,
        keys: serde_json::json!({
            "model_key": {"present": key_source.is_some(), "source": key_source, "saved_key_checked": check_saved_key && key_source != Some("env")},
            "env": env_keys(),
        }),
        models: serde_json::json!({
            "provider": s.provider,
            "provider_name": s.provider_name,
            "base_url": s.base_url,
            "brain_model": s.brain_model,
            "mode": s.mode.as_str(),
            "practice": s.practice,
            "local_only": s.local_only,
        }),
        agents: agents
            .iter()
            .map(|a| serde_json::json!({"name": a.kind.label(), "path": a.path, "version": a.version, "signed_in": a.signed_in}))
            .collect(),
        connectors: connectors
            .iter()
            .map(|c| serde_json::json!({"name": c.name, "enabled": c.enabled, "running": c.running, "tools": c.tools.len(), "error": c.error}))
            .collect(),
        app: serde_json::json!({"running": app_running, "socket": crate::applink::socket_path(&rt.data_dir).display().to_string()}),
        mcp: serde_json::json!({"command": exe_s, "args": ["mcp"], "tools": tool_names}),
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn the_report_is_data_an_agent_can_read() {
        let dir = std::env::temp_dir().join(format!("mm-doctor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::open_for_diagnostics(&dir).unwrap();
        let r = report(&rt, Path::new("/abs/marsmelo")).await;
        assert_eq!(r.keys["model_key"]["saved_key_checked"], false);
        let v = serde_json::to_value(&r).unwrap();
        for k in ["version", "binary", "ok", "permissions", "keys", "models", "agents", "connectors", "app", "mcp", "checks"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v["mcp"]["command"], "/abs/marsmelo");
        assert!(v["mcp"]["tools"].as_array().unwrap().iter().any(|t| t == "marsmelo_stop"));
        // The app is not running in a test, and the report says so with a fix.
        let app = r.checks.iter().find(|c| c.id == "app").unwrap();
        assert_eq!(app.status, Status::Warn);
        assert!(app.fix.is_some());
        // Keys are reported as present or absent, never as values.
        assert!(v["keys"]["env"]["OPENROUTER_API_KEY"].is_boolean());
        assert!(!v.to_string().contains("sk-"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
