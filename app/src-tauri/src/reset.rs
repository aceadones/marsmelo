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
    use std::io::Read;
    let mut nonce = String::new();
    if std::env::args_os().any(|arg| arg == "--reset-successor") {
        std::io::stdin().take(65).read_to_string(&mut nonce)?;
    } else {
        return data_reset::discard_pending(data, &home, |path| mm_sys::native_confirm("Discard interrupted reset?", &format!("A reset marker was found in {} without a live reset authorization. Discard the marker and open Marsmelo?", path.display())));
    }
    data_reset::finish_pending(data, &home, &nonce, |path| mm_sys::native_confirm("Delete all Marsmelo data?", &format!("Permanently delete saved keys, tokens, webview storage and data in {}?", path.display())), secrets::wipe_all, || {
        data_reset::wipe_webview(&home)
    })?;
    Ok(())
}

pub fn report_startup_error(error: anyhow::Error) {
    let message = format!(
        "Marsmelo could not finish the reset. Reopen Marsmelo to discard an interrupted reset safely.\n{}",
        aerr(error)
    );
    startup_alert("Reset incomplete", &message);
}

/// The data folder could not be opened: say why, instead of an app that never appears.
pub fn report_open_error(data: &std::path::Path, error: &anyhow::Error) {
    startup_alert("Marsmelo could not start", &open_error_text(data, error));
}

fn open_error_text(data: &std::path::Path, error: &anyhow::Error) -> String {
    let why = mm_sys::redact::redact(&format!("{error:#}"));
    if why.contains("is newer than this build") {
        return format!("Your chats and settings were last used by a newer Marsmelo, and this older one cannot read them. Nothing was changed. Install the latest version to go on.\n\n{why}");
    }
    let advice = if why.contains("not a database") || why.contains("malformed") {
        "The file marsmelo.db in it is damaged. To start fresh, rename that file and open Marsmelo again: chats and routines start empty, saved keys stay."
    } else {
        "Check that the disk is not full and that you may write to this folder, then open Marsmelo again."
    };
    format!("Its data folder could not be opened. Nothing was deleted.\n\nFolder: {}\n{why}\n\n{advice}", data.display())
}

/// An alert that works before any window exists.
fn startup_alert(title: &str, message: &str) {
    eprintln!("{title}: {message}");
    #[cfg(windows)]
    data_reset::startup_alert(title, message);
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv\n display alert (item 1 of argv) message (item 2 of argv) as critical\nend run", title, message])
        .status();
}

#[tauri::command]
pub async fn reset_everything(confirm: String, app: AppHandle, st: State<'_, AppState>) -> R<()> {
    let home = data_reset::home().map_err(aerr)?;
    if !confirm.trim().eq_ignore_ascii_case("delete") { return Err("Type delete to confirm".into()); }
    let data = data_reset::checked_data_dir(&st.rt.data_dir, &home).map_err(aerr)?;
    let identity = data_reset::data_identity(&data).map_err(aerr)?;
    let message = format!("Restart Marsmelo and permanently delete saved data in {} and saved keys?", data.display());
    if !tokio::task::spawn_blocking(move || mm_sys::native_confirm("Reset Marsmelo?", &message)).await.unwrap_or(false) {
        return Err("Reset cancelled".into());
    }
    if data_reset::checked_data_dir(&st.rt.data_dir, &home).map_err(aerr)? != data || data_reset::data_identity(&data).map_err(aerr)? != identity {
        return Err("Data directory changed during confirmation".into());
    }
    let intent = data_reset::prepare(&confirm, &st.rt.data_dir, &home).map_err(aerr)?;
    // The successor receives the ephemeral nonce; the marker alone cannot authorize it.
    let child = std::env::current_exe().and_then(|exe| {
        use std::io::Write;
        let mut child = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1).filter(|arg| arg != "--reset-successor"))
            .arg("--reset-successor")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        child.stdin.take().ok_or_else(|| std::io::Error::other("Reset successor pipe unavailable"))?.write_all(intent.nonce.as_bytes())?;
        Ok(child)
    });
    if let Err(e) = child { return Err(crate::err(e)); }
    PENDING.set(intent.marker).map_err(|_| "A reset is already pending".to_string())?;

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
        app.exit(0);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_from_a_newer_version_gets_a_plain_answer_not_a_crash() {
        let dir = std::env::temp_dir().join(format!("mm-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        drop(mm_core::Runtime::open_for_diagnostics(&dir).unwrap());
        // The schema number sits at byte 60 of an SQLite file.
        let db = dir.join("marsmelo.db");
        let mut bytes = std::fs::read(&db).unwrap();
        bytes[60..64].copy_from_slice(&9999u32.to_be_bytes());
        std::fs::write(&db, bytes).unwrap();
        let e = mm_core::Runtime::open_for_diagnostics(&dir).err().expect("an older build must refuse it");
        let text = open_error_text(&dir, &e);
        assert!(text.contains("newer Marsmelo") && text.contains("Nothing was changed"), "{text}");
        let other = open_error_text(&dir, &anyhow::anyhow!("disk I/O error"));
        assert!(other.contains("disk I/O error") && other.contains("Nothing was deleted"), "{other}");
        std::fs::write(&db, "this is not a database at all, only some text that is long enough to be read").unwrap();
        let e = mm_core::Runtime::open_for_diagnostics(&dir).err().expect("a damaged file cannot be opened");
        assert!(open_error_text(&dir, &e).contains("marsmelo.db in it is damaged"), "{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
