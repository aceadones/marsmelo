//! Updates in the app: a background check, the commands the update sheet calls, and the tray item.

use mm_core::Runtime;
use mm_update::release::Arch;
use mm_update::{ApplyOptions, Progress, Status, Updater, install};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Manager, State, Wry};

use crate::AppState;

/// The tray's "Check for updates…" item, kept so its label can change.
#[derive(Default)]
pub struct TrayItem(pub Mutex<Option<MenuItem<Wry>>>);

fn updater(rt: &Runtime) -> Result<Updater, String> {
    Ok(Updater::new(&rt.data_dir, env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?.with_channel(rt.settings().update_channel))
}

/// The bundle we are running from, if any. A `cargo run` build is not one, and is never replaced.
fn running_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if cfg!(windows) {
        // An installed copy sits in a folder with the uninstaller; a `cargo run` build does not.
        let dir = exe.parent()?;
        return dir.join("uninstall.exe").is_file().then(|| dir.to_path_buf());
    }
    install::bundle_of(&exe)
}

fn set_tray_label(app: &AppHandle, st: &Status) {
    let label = match (&st.latest, st.should_notify()) {
        (Some(r), true) if r.prerelease => format!("Beta available · v{}", r.version),
        (Some(r), true) => format!("Update available · v{}", r.version),
        _ => "Check for updates…".to_string(),
    };
    if let Some(item) = app.state::<TrayItem>().0.lock().unwrap().as_ref() {
        let _ = item.set_text(label);
    }
}

fn publish(app: &AppHandle, st: &Status) {
    set_tray_label(app, st);
    let _ = app.emit("update-status", st);
}

/// Background checks: shortly after launch, then every 30 minutes the loop wakes and the
/// updater itself decides (6 hours since the last good check). Off when the setting is off.
pub fn start(app: &AppHandle, rt: Arc<Runtime>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            if rt.settings().auto_check_updates
                && let Ok(up) = updater(&rt)
            {
                let st = up.check(false).await;
                publish(&app, &st);
            }
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

/// Tray click: bring the window up and open the update sheet.
pub fn on_tray(app: &AppHandle) {
    crate::show_main(app.clone());
    let _ = app.emit("update-open", ());
}

/// What the UI knows right now. `check` asks GitHub (the "Check now" button); otherwise cached.
#[tauri::command]
pub async fn update_status(st: State<'_, AppState>, app: AppHandle, check: bool) -> Result<Status, String> {
    let up = updater(&st.rt)?;
    let s = if check { up.check(true).await } else { up.cached_status() };
    set_tray_label(&app, &s);
    Ok(s)
}

#[tauri::command]
pub fn update_skip(st: State<'_, AppState>, app: AppHandle, version: String) -> Result<(), String> {
    let up = updater(&st.rt)?;
    up.skip(&version);
    let s = up.cached_status();
    publish(&app, &s);
    Ok(())
}

/// Called once when the window has loaded. Frees the old copy and returns the one-time
/// "What's new" card if this is the first launch after an update.
#[tauri::command]
pub fn update_launched(st: State<'_, AppState>) -> Result<Value, String> {
    let up = updater(&st.rt)?;
    if let Some(b) = running_bundle() {
        up.cleanup_stale(&b);
    }
    Ok(json!(up.confirm_launch()))
}

/// Download, verify, install, relaunch. Progress goes out as `update-progress` events.
#[tauri::command]
pub async fn update_apply(st: State<'_, AppState>, app: AppHandle) -> Result<(), String> {
    let Some(bundle) = running_bundle() else {
        return Err("This copy of Marsmelo was not installed from a release, so it cannot update itself.".into());
    };
    let rt = st.rt.clone();
    let up = updater(&rt)?;
    let status = up.check(true).await;
    let Some(rel) = status.latest.clone().filter(|_| status.update_available) else {
        return Err("You already have the latest version.".into());
    };
    let message = format!("Install Marsmelo {} in {} and restart the app?", rel.version, bundle.display());
    if !tokio::task::spawn_blocking(move || mm_sys::native_confirm("Install Marsmelo update?", &message)).await.unwrap_or(false) {
        return Err("Update cancelled".into());
    }
    if running_bundle().as_ref() != Some(&bundle) { return Err("The app location changed during confirmation".into()); }
    let a2 = app.clone();
    let progress = move |p: Progress| {
        let _ = a2.emit("update-progress", &p);
    };
    let rt2 = rt.clone();
    let opts = ApplyOptions { arch: Arch::current(), app_path: bundle.clone(), cli_path: None, force: false };
    let done = up.apply(&rel, &opts, &move || rt2.is_running(), &progress).await.map_err(|e| e.to_string())?;
    progress(Progress::Relaunching);
    // On Windows the installer reopens Marsmelo itself once it has replaced the files.
    if !cfg!(windows) {
        install::relaunch(&done.app_path).map_err(|e| format!("Installed, but could not reopen Marsmelo: {e}"))?;
    }
    // Give the sheet a moment to show "Relaunching", then get out of the way.
    tokio::time::sleep(Duration::from_millis(700)).await;
    app.exit(0);
    Ok(())
}
