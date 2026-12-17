//! Commands for the Timeline page, Away mode and the onboarding permission checks.

use super::{AppState, R, aerr, err};
use mm_core::mm_store::{PendingQuestion, RunFilter, TimelineRun};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub fn timeline_runs(st: State<'_, AppState>, filter: Option<RunFilter>) -> R<Vec<TimelineRun>> {
    st.rt.store.timeline_runs(&filter.unwrap_or_default()).map_err(aerr)
}

/// One run with its steps and the questions it queued.
#[tauri::command]
pub fn timeline_detail(st: State<'_, AppState>, id: i64) -> R<Value> {
    let run = st.rt.store.timeline_run(id).map_err(aerr)?.ok_or("That run is gone")?;
    let steps = st.rt.store.run_steps(id).map_err(aerr)?;
    let questions: Vec<PendingQuestion> = st.rt.store.pending_questions(false).map_err(aerr)?.into_iter().filter(|q| q.run_id == Some(id)).collect();
    Ok(json!({"run": run, "steps": steps, "questions": questions}))
}

fn slug(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let t = t.split('-').filter(|p| !p.is_empty()).take(6).collect::<Vec<_>>().join("-");
    if t.is_empty() { "run".into() } else { t.chars().take(40).collect() }
}

/// Markdown of one run, also saved as a file in `<data dir>/exports`.
#[tauri::command]
pub fn timeline_export(st: State<'_, AppState>, id: i64) -> R<Value> {
    let md = st.rt.store.export_run_markdown(id).map_err(aerr)?;
    let task = st.rt.store.timeline_run(id).map_err(aerr)?.map(|r| r.run.task).unwrap_or_default();
    let dir = st.rt.data_dir.join("exports");
    mm_sys::fsperm::private_dir(&dir).map_err(aerr)?;
    let path = dir.join(format!("run-{id}-{}.md", slug(&task)));
    std::fs::write(&path, &md).map_err(err)?;
    let _ = mm_sys::fsperm::private_file(&path);
    Ok(json!({"markdown": md, "path": path.to_string_lossy()}))
}

/// Undo one step, only if it recorded a real undo (a file the bridge moved to the Trash).
#[tauri::command]
pub fn timeline_undo(st: State<'_, AppState>, run_id: i64, idx: i64) -> R<Value> {
    let step = st.rt.store.step(run_id, idx).map_err(aerr)?.ok_or("That step is gone")?;
    if step.undone_at.is_some() {
        return Err("Already undone".into());
    }
    let undo = step.undo.ok_or("This step cannot be undone")?;
    let trash = mm_core::undo::user_trash().ok_or("Could not find the Trash")?;
    let path = mm_core::undo::restore(&undo, &trash).map_err(aerr)?;
    st.rt.store.mark_step_undone(run_id, idx).map_err(aerr)?;
    Ok(json!({"path": path}))
}

#[tauri::command]
pub fn questions(st: State<'_, AppState>, open_only: Option<bool>) -> R<Vec<PendingQuestion>> {
    st.rt.store.pending_questions(open_only.unwrap_or(true)).map_err(aerr)
}

#[tauri::command]
pub fn question_resolve(st: State<'_, AppState>, id: i64, answer: Option<String>) -> R<()> {
    st.rt.store.resolve_question(id, answer.as_deref().unwrap_or("dismissed")).map_err(aerr)
}

#[tauri::command]
pub async fn away_status(st: State<'_, AppState>) -> R<Value> {
    let on = st.rt.settings().away;
    let locked = tauri::async_runtime::spawn_blocking(mm_core::away::screen_locked).await.unwrap_or(false);
    let open = st.rt.store.pending_questions(true).map(|q| q.len()).unwrap_or(0);
    Ok(json!({"on": on, "locked": locked, "open_questions": open}))
}

#[tauri::command]
pub fn set_away(st: State<'_, AppState>, app: AppHandle, on: bool) -> R<()> {
    let mut s = st.rt.settings();
    s.away = on;
    st.rt.save_settings(&s).map_err(aerr)?;
    let _ = app.emit("settings", &s);
    Ok(())
}

/// "granted" | "denied" | "not_asked" | "unavailable" for controlling Finder (the app
/// Marsmelo's file actions use). With `ask`, macOS shows its prompt if it has not been asked.
#[tauri::command]
pub async fn automation_status(ask: Option<bool>) -> String {
    tauri::async_runtime::spawn_blocking(move || automation_finder(ask.unwrap_or(false))).await.unwrap_or_else(|_| "unavailable".into())
}

#[cfg(target_os = "macos")]
fn automation_finder(ask: bool) -> String {
    use std::ffi::c_void;
    #[repr(C)]
    struct AEDesc {
        descriptor_type: u32,
        data_handle: *mut c_void,
    }
    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn AECreateDesc(type_code: u32, data: *const c_void, size: isize, result: *mut AEDesc) -> i16;
        fn AEDisposeDesc(d: *mut AEDesc) -> i16;
        fn AEDeterminePermissionToAutomateTarget(target: *const AEDesc, class: u32, id: u32, ask: u8) -> i32;
    }
    const BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
    const WILD: u32 = u32::from_be_bytes(*b"****");
    let id = b"com.apple.finder";
    let mut d = AEDesc { descriptor_type: 0, data_handle: std::ptr::null_mut() };
    // SAFETY: `d` and `id` outlive the calls; the descriptor is disposed before returning.
    let r = unsafe {
        if AECreateDesc(BUNDLE_ID, id.as_ptr().cast(), id.len() as isize, &mut d) != 0 {
            return "unavailable".into();
        }
        let r = AEDeterminePermissionToAutomateTarget(&d, WILD, WILD, ask as u8);
        AEDisposeDesc(&mut d);
        r
    };
    match r {
        0 => "granted",
        -1743 => "denied",
        -1744 => "not_asked",
        _ => "unavailable",
    }
    .into()
}

#[cfg(not(target_os = "macos"))]
fn automation_finder(_ask: bool) -> String {
    "unavailable".into()
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn export_file_names_are_safe() {
        assert_eq!(slug("Email Sam: 100% late!"), "email-sam-100-late");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("日本語"), "run");
    }
}
