//! Watch mode: the commands behind the Watch page. The polling itself lives in `mm_core::watch`;
//! everything here is on this Mac, with no model call.

use mm_core::RunOrigin;
use mm_core::watch::{WatchCondition, WatchRequest, WatchTarget};
use serde_json::{Value, json};
use tauri::State;

use crate::AppState;

type R<T> = Result<T, String>;

/// Start a watch from the Watch page. `condition` is `{kind: "contains", text}`, `{kind: "reaches", value}`,
/// `{kind: "settles", quiet_secs}` or `{kind: "changes"}`.
#[tauri::command]
pub async fn watch_start(st: State<'_, AppState>, app: String, condition: Value, then_task: Option<String>, window_title: Option<String>) -> R<Value> {
    let condition: WatchCondition = serde_json::from_value(condition).map_err(|e| format!("That rule is not valid: {e}"))?;
    let req = WatchRequest { target: WatchTarget { app, window_title }, condition, then_task };
    let info = st.rt.start_watch(req, RunOrigin::Webview).await.map_err(|e| format!("{e:#}"))?;
    Ok(json!(info))
}

#[tauri::command]
pub fn watch_stop(st: State<'_, AppState>, id: u32) -> bool {
    st.rt.watch_stop(id)
}

#[tauri::command]
pub fn watch_list(st: State<'_, AppState>) -> Value {
    json!(st.rt.watch_list())
}

/// Names of the running apps, for the picker.
#[tauri::command]
pub async fn watch_apps(st: State<'_, AppState>) -> R<Value> {
    let rt = st.rt.clone();
    let names = tokio::task::spawn_blocking(move || rt.watchable_apps()).await.map_err(|e| e.to_string())?;
    Ok(json!(names))
}
