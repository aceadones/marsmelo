//! Control and trust: the commands behind Settings → Apps, Privacy and the budget.

use mm_core::budget;
use mm_core::rules;
use serde_json::{Value, json};
#[cfg(not(windows))]
use std::path::Path;
use tauri::State;

use crate::AppState;

type R<T> = Result<T, String>;

fn aerr(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn rules_list(st: State<'_, AppState>) -> R<Value> {
    let _ = st.rt.app_rules(); // seeds the defaults the first time
    Ok(json!(st.rt.store.list_app_rules().map_err(aerr)?))
}

#[tauri::command(async)] // asks in a system alert: never on the main thread, which draws the window
pub fn rules_set(st: State<'_, AppState>, key: String, kind: String, level: String, label: Option<String>) -> R<()> {
    let key = if kind == "site" { rules::host_of(&key).unwrap_or_else(|| key.trim().to_lowercase()) } else { key.trim().to_string() };
    if !mm_sys::native_confirm("Change safety rule?", &format!("Set {key} to {level}?")) { return Err("Rule change cancelled".into()); }
    let _ = st.rt.app_rules();
    st.rt.store.upsert_app_rule(&key, &kind, &level, label.as_deref().unwrap_or("")).map_err(aerr)
}

#[tauri::command(async)] // asks in a system alert: never on the main thread, which draws the window
pub fn rules_delete(st: State<'_, AppState>, key: String) -> R<()> {
    if !mm_sys::native_confirm("Remove safety rule?", &format!("Remove the rule for {key}?")) { return Err("Rule removal cancelled".into()); }
    st.rt.store.delete_app_rule(&key).map_err(aerr)
}

#[tauri::command(async)] // asks in a system alert: never on the main thread, which draws the window
pub fn rules_reset(st: State<'_, AppState>) -> R<()> {
    if !mm_sys::native_confirm("Reset safety rules?", "Restore the default safety rules and remove custom rules?") { return Err("Rule reset cancelled".into()); }
    rules::reset(&st.rt.store).map_err(aerr)
}

/// Apps for the rules picker on Windows: the ones running now, by program file name (the same
/// key the rules check). Windows keeps no tidy list with program names, so this is not every app.
#[cfg(windows)]
#[tauri::command]
pub async fn installed_apps() -> R<Value> {
    tokio::task::spawn_blocking(|| {
        let mut found: Vec<(String, String)> = mm_input::system::running_apps().into_iter().map(|a| (a.name, a.bundle_id.unwrap_or_default())).filter(|(_, b)| !b.is_empty()).collect();
        found.sort_by_key(|(n, _)| n.to_lowercase());
        found.dedup_by(|a, b| a.1 == b.1);
        json!(found.into_iter().map(|(name, bundle)| json!({"name": name, "bundle": bundle})).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())
}

/// Apps installed on this Mac: (name, bundle id), read from each bundle's Info.plist.
#[cfg(not(windows))]
#[tauri::command]
pub async fn installed_apps() -> R<Value> {
    tokio::task::spawn_blocking(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut found: Vec<(String, String)> = vec![];
        for dir in ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities", &format!("{home}/Applications")] {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "app")
                    && let Some(x) = app_info(&p)
                {
                    found.push(x);
                }
            }
        }
        found.sort_by_key(|(n, _)| n.to_lowercase());
        found.dedup_by(|a, b| a.1 == b.1);
        json!(found.into_iter().map(|(name, bundle)| json!({"name": name, "bundle": bundle})).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn app_info(app: &Path) -> Option<(String, String)> {
    let v = plist::Value::from_file(app.join("Contents/Info.plist")).ok()?;
    let d = v.as_dictionary()?;
    let bundle = d.get("CFBundleIdentifier")?.as_string()?.to_string();
    let name = d
        .get("CFBundleDisplayName")
        .or_else(|| d.get("CFBundleName"))
        .and_then(|n| n.as_string())
        .map(String::from)
        .or_else(|| app.file_stem().map(|s| s.to_string_lossy().into_owned()))?;
    Some((name, bundle))
}

#[tauri::command]
pub fn privacy_report(st: State<'_, AppState>) -> R<Value> {
    Ok(st.rt.privacy_report(40))
}

#[tauri::command]
pub fn privacy_clear(st: State<'_, AppState>) -> R<()> {
    st.rt.store.clear_model_requests().map_err(aerr)
}

/// Wipe memories and learned routines (the UI asks first).
#[tauri::command(async)] // asks in a system alert: never on the main thread, which draws the window
pub fn reset_memory(st: State<'_, AppState>) -> R<usize> {
    if !mm_sys::native_confirm("Delete memories?", "Permanently remove memories and learned routines?") { return Err("Memory reset cancelled".into()); }
    st.rt.store.wipe_memory().map_err(aerr)
}

#[tauri::command]
pub fn budget_status(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.budget_status(0.0)))
}

/// "Continue anyway" from Settings → Usage when no run is waiting.
#[tauri::command]
pub fn budget_continue(st: State<'_, AppState>) -> R<Value> {
    st.rt.budget_continue();
    Ok(json!(st.rt.budget_status(0.0)))
}

#[allow(dead_code)]
const _: u32 = budget::CONTINUE_ID;
