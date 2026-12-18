//! Schedule a reset, stop background work, and restart before removing any data.

use crate::{AppState, R, aerr};
use mm_sys::{data_reset, secrets};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, State};

// Static so even Tauri state teardown cannot release the lock before the process exits.
static PENDING: OnceLock<std::fs::File> = OnceLock::new();

pub fn in_progress() -> bool {
    PENDING.get().is_some()
}

/// Once a reset has been accepted, no new IPC can start work during shutdown.
pub fn guard(
    handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        if in_progress() {
            invoke.resolver.reject("Marsmelo is restarting");
            true
        } else {
            handler(invoke)
        }
    }
}

pub fn before_store(data: &Path) -> anyhow::Result<()> {
    if !data_reset::has_pending(data)? {
        return Ok(());
    }
    let home = data_reset::home()?;
    data_reset::finish_pending(data, &home, secrets::wipe_all, || {
        data_reset::wipe_webview(&home)
    })?;
    Ok(())
}

pub fn report_startup_error(error: anyhow::Error) {
    let message = format!(
        "Marsmelo could not finish the reset. Open Marsmelo again to retry.\n{}",
        aerr(error)
    );
    eprintln!("{message}");
    #[cfg(windows)]
    data_reset::report_startup_error(&message);
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv\n display alert \"Reset incomplete\" message (item 1 of argv) as critical\nend run", &message])
        .status();
}

#[tauri::command]
pub async fn reset_everything(confirm: String, app: AppHandle, st: State<'_, AppState>) -> R<()> {
    let home = data_reset::home().map_err(aerr)?;
    let marker = data_reset::prepare(&confirm, &st.rt.data_dir, &home).map_err(aerr)?;
    // LaunchServices can discard environment overrides. Relaunch directly for a
    // custom data directory, retaining MARSMELO_DATA and the current directory.
    let custom = std::env::var_os("MARSMELO_DATA").is_some();
    if custom {
        let child = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
        });
        if let Err(e) = child {
            drop(marker);
            std::fs::remove_file(st.rt.data_dir.join("reset.pending")).map_err(crate::err)?;
            return Err(crate::err(e));
        }
    }
    // Keep the marker locked until process exit, not merely until this command returns.
    PENDING
        .set(marker)
        .map_err(|_| "A reset is already pending".to_string())?;

    st.rt.control(mm_core::events::Control::Stop);
    st.rt.watch_stop_all();
    let tasks = std::mem::take(&mut *st.background_tasks.lock().unwrap());
    for task in tasks {
        task.abort();
        let _ = task.await;
    }
    crate::voice_kill(&app);
    crate::call::end(&app, "reset");
    crate::live::end(&app);
    st.speaker.stop();
    if let Some(telegram) = st.telegram.get() {
        let _ = telegram.set_enabled(false);
    }
    if let Some(remote) = st.remote.get() {
        let mut settings = st.rt.settings();
        settings.remote_enabled = false;
        let _ = tokio::time::timeout(Duration::from_secs(2), remote.apply(&settings)).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), st.rt.connectors.sync(&[])).await;

    // Return to the UI so it can display the confirmation before the process exits.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(950)).await;
        if custom {
            app.exit(0);
        } else {
            app.request_restart();
        }
    });
    Ok(())
}
