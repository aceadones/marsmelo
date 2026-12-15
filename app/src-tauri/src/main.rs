//! Marsmelo desktop app: a chat window, a click-through overlay that shows
//! Marsmelo's cursor, and a floating command bar (Option+Space).

use mm_core::events::{Control, Event};
use mm_core::mm_store::{Connector, MemoryKind};
use mm_core::{Runtime, Settings, default_data_dir};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;

struct AppState {
    rt: Arc<Runtime>,
    voice: VoiceState,
    /// The phone link; created in `setup` once there is an app handle to emit through.
    remote: std::sync::OnceLock<Arc<mm_remote::RemoteService>>,
    /// The optional Telegram bridge; created in `setup`, off unless switched on in Settings.
    telegram: std::sync::OnceLock<Arc<mm_telegram::TelegramService>>,
}

impl AppState {
    fn telegram(&self) -> R<&Arc<mm_telegram::TelegramService>> {
        self.telegram.get().ok_or_else(|| "Marsmelo is still starting".to_string())
    }

    fn remote(&self) -> R<&Arc<mm_remote::RemoteService>> {
        self.remote.get().ok_or_else(|| "Marsmelo is still starting".to_string())
    }
}

type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn aerr(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// ------------------------------------------------------------------ state

#[tauri::command]
async fn app_state(st: State<'_, AppState>) -> R<Value> {
    let rt = &st.rt;
    let agents = rt.agents().await;
    Ok(json!({
        "settings": rt.settings(),
        "has_key": rt.has_api_key(),
        "permissions": mm_core::desktop::permissions(),
        "running": rt.is_running(),
        "active": rt.active_run().map(|(run_id, chat_id)| json!({"run_id": run_id, "chat_id": chat_id})),
        "agents": agents,
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": rt.data_dir,
    }))
}

#[tauri::command]
fn save_settings(st: State<'_, AppState>, app: AppHandle, settings: Settings) -> R<()> {
    let old = st.rt.settings();
    st.rt.save_settings(&settings).map_err(aerr)?;
    let problems = if old.hotkey != settings.hotkey || old.push_to_talk_hotkey != settings.push_to_talk_hotkey {
        reconcile_shortcuts(&app, &settings)
    } else {
        vec![]
    };
    let _ = app.emit("settings", &settings);
    if let Ok(remote) = st.remote() {
        // Applied by the service's single worker, newest settings only.
        remote.submit(&settings);
    }
    if problems.is_empty() { Ok(()) } else { Err(format!("Saved, but {}", problems.join("; "))) }
}

// ------------------------------------------------------------------ telegram

#[tauri::command]
fn telegram_status(st: State<'_, AppState>) -> R<Value> {
    Ok(st.telegram()?.status())
}

/// Save the bot token in the Keychain (never in settings). Empty removes it.
#[tauri::command]
async fn set_telegram_token(st: State<'_, AppState>, token: Option<String>) -> R<Value> {
    mm_telegram::api::set_keychain_token(token.as_deref()).map_err(aerr)?;
    let t = st.telegram()?;
    t.apply();
    Ok(t.status())
}

#[tauri::command]
async fn set_telegram_enabled(st: State<'_, AppState>, enabled: bool) -> R<Value> {
    let t = st.telegram()?;
    t.set_enabled(enabled).map_err(aerr)?;
    Ok(t.status())
}

#[tauri::command]
fn remove_telegram_chat(st: State<'_, AppState>, id: i64) -> R<Value> {
    let t = st.telegram()?;
    t.remove_chat(id).map_err(aerr)?;
    Ok(t.status())
}

// ------------------------------------------------------------------ phone

#[tauri::command]
async fn remote_status(st: State<'_, AppState>) -> R<Value> {
    let remote = st.remote()?.clone();
    let settings = st.rt.settings();
    // Read-only: settings are applied by the service's worker, never by a status poll.
    Ok(json!(remote.status(&settings).await))
}

/// New room and secret: every phone paired so far stops working.
#[tauri::command]
async fn remote_reset_pairing(st: State<'_, AppState>) -> R<()> {
    let remote = st.remote()?.clone();
    remote.reset_pairing(&st.rt.settings()).await.map_err(aerr)
}

#[tauri::command]
fn set_api_key(st: State<'_, AppState>, key: Option<String>) -> R<bool> {
    st.rt.set_api_key(key.as_deref()).map_err(aerr)?;
    Ok(st.rt.has_api_key())
}

#[tauri::command]
async fn test_key(st: State<'_, AppState>) -> R<Value> {
    let key = st.rt.api_key().ok_or("No key saved yet")?;
    mm_models::OpenAiCompat::openrouter(key).key_info().await.map_err(aerr)
}

#[tauri::command]
async fn list_models(st: State<'_, AppState>, filter: Option<String>) -> R<Value> {
    let key = st.rt.api_key().ok_or("Add an OpenRouter key first")?;
    let mut ms = mm_models::OpenAiCompat::openrouter(key).list_models().await.map_err(aerr)?;
    if let Some(f) = filter.map(|f| f.to_lowercase()).filter(|f| !f.is_empty()) {
        ms.retain(|m| m.id.to_lowercase().contains(&f) || m.name.to_lowercase().contains(&f));
    }
    ms.retain(|m| m.tools);
    ms.sort_by(|a, b| a.prompt_per_m.total_cmp(&b.prompt_per_m));
    serde_json::to_value(ms.into_iter().take(200).collect::<Vec<_>>()).map_err(err)
}

#[tauri::command]
fn request_permissions() -> Value {
    json!(mm_core::desktop::request_permissions())
}

#[tauri::command]
fn open_privacy(pane: String) -> R<()> {
    let anchor = match pane.as_str() {
        "screen" => "Privacy_ScreenCapture",
        "mic" => "Privacy_Microphone",
        _ => "Privacy_Accessibility",
    };
    std::process::Command::new("open")
        .arg(format!("x-apple.systempreferences:com.apple.preference.security?{anchor}"))
        .spawn()
        .map_err(err)?;
    Ok(())
}

#[tauri::command]
fn reveal_data_dir(st: State<'_, AppState>) -> R<()> {
    std::process::Command::new("open").arg(&st.rt.data_dir).spawn().map_err(err)?;
    Ok(())
}


// ------------------------------------------------------------------ voice
//
// Push-to-talk speech input. The `marsmelo-listen` sidecar (see voice/) does the
// on-device transcription and prints line-delimited JSON; every line is forwarded
// to the window that asked for it as a "voice" event.

#[derive(Default)]
struct VoiceState {
    cur: Mutex<Option<VoiceSession>>,
    next: AtomicU64,
    /// Session started by the push-to-talk key (0 = none): its release stops only that one.
    ptt: AtomicU64,
}

struct VoiceSession {
    id: u64,
    child: Child,
    stdin: Option<ChildStdin>,
    target: String,
}

/// How long the sidecar gets to produce its final text after "stop".
const VOICE_STOP_DEADLINE: Duration = Duration::from_secs(4);

/// Where the sidecar lives: next to the app binary (bundled, and copied there by
/// tauri-build in dev), else the source tree's binaries folder.
fn sidecar_path() -> R<std::path::PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent() {
            let p = dir.join("marsmelo-listen");
            if p.is_file() {
                return Ok(p);
            }
        }
    let dev = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/binaries/marsmelo-listen-aarch64-apple-darwin"));
    if dev.is_file() {
        return Ok(dev);
    }
    Err("Voice input is not installed. Run voice/build.sh and rebuild.".into())
}

/// Forward one sidecar message, stamped with the session it belongs to.
fn voice_emit(app: &AppHandle, target: &str, session: u64, mut v: Value) {
    v["session"] = json!(session);
    let _ = app.emit_to(target, "voice", v);
}

/// Start a session; returns its id. Every "voice" event carries that id.
fn voice_start_inner(app: &AppHandle, locale: Option<String>, target: &str) -> R<u64> {
    let st = app.state::<AppState>();
    let mut cur = st.voice.cur.lock().map_err(|_| "voice lock poisoned".to_string())?;
    if cur.is_some() {
        return Err("Already listening".into());
    }
    let path = sidecar_path()?;
    let loc = locale
        .filter(|l| !l.trim().is_empty())
        .or_else(|| Some(st.rt.settings().voice_locale).filter(|l| !l.trim().is_empty()));
    let mut cmd = Command::new(path);
    if let Some(l) = loc {
        cmd.arg("--locale").arg(l.trim());
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start voice input: {e}"))?;
    let stdout = child.stdout.take().ok_or("no sidecar output")?;
    let stdin = child.stdin.take();
    let id = st.voice.next.fetch_add(1, Ordering::SeqCst) + 1;
    *cur = Some(VoiceSession { id, child, stdin, target: target.to_string() });
    drop(cur);

    let app2 = app.clone();
    let target = target.to_string();
    std::thread::spawn(move || {
        let mut terminal = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if matches!(v["type"].as_str(), Some("final") | Some("error")) {
                terminal = true;
            }
            voice_emit(&app2, &target, id, v);
        }
        // The sidecar is gone. Reap it (outside the lock) and tell the window, unless it was cancelled.
        let st = app2.state::<AppState>();
        let mine = st.voice.cur.lock().ok().and_then(|mut cur| if cur.as_ref().map(|s| s.id) == Some(id) { cur.take() } else { None });
        if let Some(mut s) = mine {
            let _ = s.child.wait();
            if !terminal {
                voice_emit(&app2, &target, id, json!({"type": "error", "message": "Voice input stopped unexpectedly."}));
            }
        }
        voice_emit(&app2, &target, id, json!({"type": "end"}));
    });
    Ok(id)
}

/// Send a command to the running session. `session` (when given) must match, so a
/// late Stop from an old owner never ends someone else's recording.
fn voice_send(app: &AppHandle, session: Option<u64>, cmd: &str, take: bool) -> bool {
    let st = app.state::<AppState>();
    let Ok(mut cur) = st.voice.cur.lock() else { return false };
    let Some(s) = cur.as_mut() else { return false };
    if session.is_some_and(|id| id != s.id) {
        return false;
    }
    let id = s.id;
    if let Some(i) = s.stdin.as_mut() {
        let _ = i.write_all(format!("{cmd}\n").as_bytes());
        let _ = i.flush();
    }
    if take {
        // Cancelled: forget the session now; the reader thread cleans up quietly.
        if let Some(mut s) = cur.take() {
            s.stdin = None;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(800));
                let _ = s.child.kill();
                let _ = s.child.wait();
            });
        }
    } else if cmd == "stop" {
        // The sidecar must answer soon; if it stalls, kill it and say so.
        let app2 = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(VOICE_STOP_DEADLINE);
            let st = app2.state::<AppState>();
            let stuck = st.voice.cur.lock().ok().and_then(|mut cur| if cur.as_ref().map(|s| s.id) == Some(id) { cur.take() } else { None });
            if let Some(mut s) = stuck {
                let _ = s.child.kill();
                let _ = s.child.wait();
                voice_emit(&app2, &s.target, id, json!({"type": "error", "message": "Voice input did not finish in time."}));
                voice_emit(&app2, &s.target, id, json!({"type": "end"}));
            }
        });
    }
    true
}

fn voice_kill(app: &AppHandle) {
    let st = app.state::<AppState>();
    let taken = st.voice.cur.lock().ok().and_then(|mut cur| cur.take());
    if let Some(mut s) = taken {
        let _ = s.child.kill();
        let _ = s.child.wait();
    }
}

/// Start listening. Progress arrives as "voice" events on the calling window
/// (`target`, default "main"), each stamped with the returned session id:
/// ready, partial, final, level, error, end.
#[tauri::command]
fn voice_start(app: AppHandle, locale: Option<String>, target: Option<String>) -> R<u64> {
    voice_start_inner(&app, locale, target.as_deref().unwrap_or("main"))
}

/// Finish: the final text arrives as a "voice" event. Only the given session is stopped.
#[tauri::command]
fn voice_stop(app: AppHandle, session: Option<u64>) -> bool {
    voice_send(&app, session, "stop", false)
}

/// Throw the recording away.
#[tauri::command]
fn voice_cancel(app: AppHandle, session: Option<u64>) -> bool {
    voice_send(&app, session, "cancel", true)
}

fn parse_shortcut(combo: &str) -> Option<Shortcut> {
    combo.trim().parse::<Shortcut>().ok()
}

/// Make the registered global shortcuts match the settings: the command bar
/// shortcut, and push-to-talk when it is set and different. Safe to call whenever
/// either one changes. Returns what could not be registered.
fn reconcile_shortcuts(app: &AppHandle, s: &Settings) -> Vec<String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut problems = vec![];
    let bar = parse_shortcut(&s.hotkey);
    match &bar {
        Some(b) => {
            if let Err(e) = gs.register(*b) {
                problems.push(format!("could not register {}: {e}", s.hotkey));
            }
        }
        None => problems.push(format!("\"{}\" is not a valid shortcut", s.hotkey)),
    }
    if !s.push_to_talk_hotkey.trim().is_empty() {
        match parse_shortcut(&s.push_to_talk_hotkey) {
            Some(p) if Some(p) == bar => problems.push("push-to-talk uses the same shortcut as the command bar".to_string()),
            Some(p) => {
                if let Err(e) = gs.register(p) {
                    problems.push(format!("could not register push-to-talk {}: {e}", s.push_to_talk_hotkey));
                }
            }
            None => problems.push(format!("\"{}\" is not a valid push-to-talk shortcut", s.push_to_talk_hotkey)),
        }
    }
    for p in &problems {
        eprintln!("{p}");
    }
    problems
}

/// Hold-to-talk: key down opens the command bar and starts listening, key up finishes.
fn on_ptt(app: &AppHandle, state: ShortcutState) {
    match state {
        ShortcutState::Pressed => {
            show_bar(app);
            let st = app.state::<AppState>();
            match voice_start_inner(app, None, "bar") {
                Ok(id) => st.voice.ptt.store(id, Ordering::SeqCst),
                // Someone else (the main window's mic) owns the session: release must not touch it.
                Err(e) if e == "Already listening" => st.voice.ptt.store(0, Ordering::SeqCst),
                Err(e) => {
                    st.voice.ptt.store(0, Ordering::SeqCst);
                    let _ = app.emit_to("bar", "voice", json!({"type": "error", "message": e, "session": 0}));
                }
            }
        }
        ShortcutState::Released => {
            let id = app.state::<AppState>().voice.ptt.swap(0, Ordering::SeqCst);
            if id != 0 {
                voice_send(app, Some(id), "stop", false);
            }
        }
    }
}

// ------------------------------------------------------------------ chats

#[tauri::command]
fn chats(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_chats(200).map_err(aerr)?))
}

#[tauri::command]
fn messages(st: State<'_, AppState>, chat_id: i64) -> R<Value> {
    Ok(json!(st.rt.store.messages(chat_id).map_err(aerr)?))
}

#[tauri::command]
fn rename_chat(st: State<'_, AppState>, chat_id: i64, title: String) -> R<()> {
    st.rt.store.rename_chat(chat_id, &title).map_err(aerr)
}

#[tauri::command]
fn delete_chat(st: State<'_, AppState>, chat_id: i64) -> R<()> {
    st.rt.store.delete_chat(chat_id).map_err(aerr)
}

fn chat_title(task: &str) -> String {
    let t: String = task.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "New task".into(),
    }
}

/// Start a task. Returns the chat id at once; progress arrives as "mm" events.
#[tauri::command]
fn run_task(st: State<'_, AppState>, app: AppHandle, task: String, chat_id: Option<i64>) -> R<i64> {
    let rt = st.rt.clone();
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err("Type what you want done".into());
    }
    // Take the run slot before saying yes: a double click or a ticker race is refused here.
    let slot = rt.try_reserve().map_err(|_| "Marsmelo is already working on something. Stop it first.".to_string())?;
    let chat_id = match chat_id {
        Some(c) => c,
        None => rt.store.create_chat(&chat_title(&task)).map_err(aerr)?.id,
    };
    spawn_run(app, rt, slot, task, Some(chat_id), None);
    Ok(chat_id)
}

/// A native notification, only when it is useful: the setting is on and the
/// main window is not in front (or the run was a scheduled routine).
fn notify(app: &AppHandle, scheduled: bool, body: String) {
    if !app.state::<AppState>().rt.settings().notify {
        return;
    }
    let focused = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    if focused && !scheduled {
        return;
    }
    let _ = app.notification().builder().title("Marsmelo").body(body).show();
}

fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

fn emitter(app: &AppHandle, scheduled: bool) -> mm_core::agent::Emit {
    let app = app.clone();
    Arc::new(move |e: Event| {
        if let Event::RunStarted { .. } = &e {
            show_overlay(&app, true);
        }
        match &e {
            Event::AskUser { .. } => notify(&app, scheduled, "Needs you".into()),
            Event::Confirm { needs_click: true, .. } => notify(&app, scheduled, "Needs you".into()),
            Event::Finished { status, summary, .. } => notify(
                &app,
                scheduled,
                match status {
                    mm_core::events::RunStatus::Stopped => "Stopped".into(),
                    mm_core::events::RunStatus::Failed | mm_core::events::RunStatus::GaveUp => format!("Could not finish: {}", short(summary, 90)),
                    _ => format!("Done: {}", short(summary, 90)),
                },
            ),
            _ => {}
        }
        let finished = matches!(e, Event::Finished { .. });
        let _ = app.emit("mm", &e);
        if finished {
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(2600)).await;
                show_overlay(&app2, false);
            });
        }
    })
}

fn spawn_run(app: AppHandle, rt: Arc<Runtime>, slot: mm_core::Reservation, task: String, chat_id: Option<i64>, schedule_id: Option<i64>) {
    let emit = emitter(&app, false);
    tauri::async_runtime::spawn(async move {
        let res = rt.run_reserved(slot, &task, chat_id, emit.clone(), None).await;
        if let Some(id) = schedule_id {
            let status = match &res {
                Ok(o) => o.status.as_str().to_string(),
                Err(e) => format!("failed: {e}"),
            };
            let _ = rt.store.mark_schedule_manual_run(id, chrono::Local::now(), &status);
        }
        if let Err(e) = res {
            let msg = format!("{e:#}");
            let _ = app.emit("mm-error", &msg);
            emit(Event::Finished {
                run_id: 0,
                status: mm_core::events::RunStatus::Failed,
                summary: msg,
                steps: 0,
                cost_usd: 0.0,
                ms: 0,
            });
        }
    });
}

#[tauri::command]
fn control(st: State<'_, AppState>, c: Control) -> bool {
    st.rt.control(c)
}

// ------------------------------------------------------------------ memory, skills

#[tauri::command]
fn memories(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_memories(None).map_err(aerr)?))
}

#[tauri::command]
fn add_memory(st: State<'_, AppState>, kind: String, content: String) -> R<Value> {
    let k: MemoryKind = kind.parse().map_err(aerr)?;
    Ok(json!(st.rt.store.add_memory(k, &content, "you").map_err(aerr)?))
}

#[tauri::command]
fn update_memory(st: State<'_, AppState>, id: i64, content: String) -> R<()> {
    st.rt.store.edit_memory_by_user(id, &content).map_err(aerr)
}

#[tauri::command]
fn delete_memory(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.delete_memory(id).map_err(aerr)
}

#[tauri::command]
fn skills(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_skills().map_err(aerr)?))
}

#[tauri::command]
fn delete_skill(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.delete_skill(id).map_err(aerr)
}

#[tauri::command]
fn dream_status(st: State<'_, AppState>) -> Value {
    let log = mm_core::dream::log(&st.rt.store);
    json!({"enabled": st.rt.settings().dream, "last": log.first(), "log": log})
}

#[tauri::command]
async fn dream_now(st: State<'_, AppState>, app: AppHandle) -> R<Value> {
    let log = st.rt.dream_now(emitter(&app, true)).await.map_err(aerr)?;
    Ok(json!(log))
}

// Skill files: <data_dir>/skills/<name>/SKILL.md

fn skills_dir(st: &AppState) -> std::path::PathBuf {
    mm_core::skills::skills_dir(&st.rt.data_dir)
}

#[tauri::command]
fn list_skill_files(st: State<'_, AppState>) -> Value {
    json!(mm_core::skills::list(&skills_dir(&st)))
}

#[tauri::command]
fn save_skill_file(st: State<'_, AppState>, name: String, content: String) -> R<Value> {
    Ok(json!(mm_core::skills::save(&skills_dir(&st), &name, &content).map_err(aerr)?))
}

#[tauri::command]
fn delete_skill_file(st: State<'_, AppState>, name: String) -> R<()> {
    mm_core::skills::delete(&skills_dir(&st), &name).map_err(aerr)
}

#[tauri::command]
fn import_skill_file(st: State<'_, AppState>, path: String) -> R<Value> {
    Ok(json!(mm_core::skills::import(&skills_dir(&st), std::path::Path::new(path.trim())).map_err(aerr)?))
}

#[tauri::command]
fn export_skill_file(st: State<'_, AppState>, id: i64) -> R<Value> {
    let sk = st.rt.store.list_skills().map_err(aerr)?.into_iter().find(|s| s.id == id).ok_or("that routine is gone")?;
    let steps: Vec<String> = serde_json::from_str(&sk.steps_json).unwrap_or_default();
    Ok(json!(mm_core::skills::export_routine(&skills_dir(&st), &sk.name, &sk.trigger, &steps).map_err(aerr)?))
}

#[tauri::command]
fn reveal_skills_dir(st: State<'_, AppState>) -> R<()> {
    let d = skills_dir(&st);
    std::fs::create_dir_all(&d).map_err(err)?;
    std::process::Command::new("open").arg(d).spawn().map_err(err)?;
    Ok(())
}

// ------------------------------------------------------------------ schedules

#[tauri::command]
fn schedules(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_schedules().map_err(aerr)?))
}

#[tauri::command]
fn preview_schedule(spec: String) -> R<Value> {
    let s = mm_core::mm_store::schedule::parse(&spec).map_err(aerr)?;
    let next = mm_core::mm_store::schedule::next_after(&s, chrono::Local::now());
    Ok(json!({"human": s.to_string(), "next": next.map(|n| n.format("%a %-d %b, %-I:%M %p").to_string())}))
}

#[tauri::command]
fn add_schedule(st: State<'_, AppState>, name: String, spec: String, task: String) -> R<Value> {
    Ok(json!(st.rt.store.add_schedule(&name, &task, &spec).map_err(aerr)?))
}

#[tauri::command]
fn toggle_schedule(st: State<'_, AppState>, id: i64, enabled: bool) -> R<()> {
    st.rt.store.set_schedule_enabled(id, enabled).map_err(aerr)
}

/// Run a routine's task right now, in a new "⏰ name" chat.
#[tauri::command]
fn run_schedule_now(st: State<'_, AppState>, app: AppHandle, id: i64) -> R<i64> {
    let rt = st.rt.clone();
    let slot = rt.try_reserve().map_err(|_| "Marsmelo is already working on something. Stop it first.".to_string())?;
    let s = rt.store.list_schedules().map_err(aerr)?.into_iter().find(|s| s.id == id).ok_or("No such routine")?;
    let chat_id = rt.store.create_chat(&format!("⏰ {}", s.name)).map_err(aerr)?.id;
    let _ = rt.store.mark_schedule_manual_run(id, chrono::Local::now(), "running");
    spawn_run(app, rt, slot, s.task, Some(chat_id), Some(id));
    Ok(chat_id)
}

#[tauri::command]
fn delete_schedule(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.delete_schedule(id).map_err(aerr)
}

// ------------------------------------------------------------------ connectors

#[tauri::command]
async fn connectors(st: State<'_, AppState>) -> R<Value> {
    let stored = st.rt.store.list_connectors().map_err(aerr)?;
    let status = st.rt.connector_status().await;
    Ok(json!({"stored": stored, "status": status, "presets": mm_mcp::presets()}))
}

#[tauri::command]
async fn save_connector(st: State<'_, AppState>, connector: Connector) -> R<Value> {
    let c = st.rt.store.upsert_connector(&connector).map_err(aerr)?;
    if c.enabled {
        st.rt.connectors.restart(&c).await.map_err(aerr)?;
    }
    st.rt.sync_connectors().await;
    Ok(json!(c))
}

#[tauri::command]
async fn restart_connector(st: State<'_, AppState>, id: i64) -> R<()> {
    let c = st.rt.store.list_connectors().map_err(aerr)?.into_iter().find(|c| c.id == id).ok_or("No such connector")?;
    st.rt.connectors.restart(&c).await.map_err(aerr)
}

#[tauri::command]
async fn delete_connector(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.delete_connector(id).map_err(aerr)?;
    st.rt.sync_connectors().await;
    Ok(())
}

// ------------------------------------------------------------------ usage, runs

#[tauri::command]
async fn usage(st: State<'_, AppState>) -> R<Value> {
    Ok(st.rt.usage().await)
}

#[tauri::command]
fn runs(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_runs(100).map_err(aerr)?))
}

// ------------------------------------------------------------------ windows

#[tauri::command]
fn show_main(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[tauri::command]
fn hide_bar(app: AppHandle) {
    if let Some(w) = app.get_webview_window("bar") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn bar_resize(app: AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window("bar") {
        let _ = w.set_size(tauri::LogicalSize::new(640.0, height.clamp(64.0, 520.0)));
    }
}

fn show_overlay(app: &AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window("overlay") {
        if on {
            let _ = w.show();
            let _ = w.set_ignore_cursor_events(true);
        } else if !app.state::<AppState>().rt.is_running() {
            let _ = w.hide();
        }
    }
}

fn toggle_bar(app: &AppHandle) {
    let Some(w) = app.get_webview_window("bar") else { return };
    if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
        let _ = w.hide();
    } else {
        show_bar(app);
    }
}

fn show_bar(app: &AppHandle) {
    let Some(w) = app.get_webview_window("bar") else { return };
    mm_core::desktop::track_front_app();
    let _ = w.center();
    if let Ok(Some(m)) = w.current_monitor() {
        let size = m.size().to_logical::<f64>(m.scale_factor());
        let pos = m.position().to_logical::<f64>(m.scale_factor());
        let _ = w.set_position(tauri::LogicalPosition::new(pos.x + (size.width - 640.0) / 2.0, pos.y + size.height * 0.22));
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to("bar", "bar-open", ());
}

fn build_windows(app: &AppHandle) -> tauri::Result<()> {
    // Click-through overlay over the main display: Marsmelo's cursor and highlights.
    let (w, h) = mm_capture_size();
    WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("Marsmelo overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .position(0.0, 0.0)
        .inner_size(w, h)
        .visible(false)
        .build()
        .map(|w| {
            let _ = w.set_ignore_cursor_events(true);
        })?;

    // Floating command bar.
    WebviewWindowBuilder::new(app, "bar", WebviewUrl::App("bar.html".into()))
        .title("Marsmelo")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .inner_size(640.0, 72.0)
        .visible(false)
        .build()?;
    Ok(())
}

/// The main display in points (the space the agent's coordinates use).
fn mm_capture_size() -> (f64, f64) {
    mm_core::desktop::main_display_size().unwrap_or((1512.0, 982.0))
}

fn main() {
    let rt = Runtime::open(&std::env::var("MARSMELO_DATA").map(Into::into).unwrap_or_else(|_| default_data_dir()))
        .expect("could not open Marsmelo's data folder");

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    let cfg = app.state::<AppState>().rt.settings();
                    let ptt = parse_shortcut(&cfg.push_to_talk_hotkey);
                    if ptt.is_some() && ptt.as_ref() == Some(shortcut) && ptt != parse_shortcut(&cfg.hotkey) {
                        on_ptt(app, event.state());
                    } else if event.state() == ShortcutState::Pressed {
                        toggle_bar(app);
                    }
                })
                .build(),
        )
        .manage(AppState { rt: rt.clone(), voice: VoiceState::default(), remote: std::sync::OnceLock::new(), telegram: std::sync::OnceLock::new() })
        .setup(move |app| {
            let handle = app.handle().clone();
            build_windows(&handle)?;
            reconcile_shortcuts(&handle, &rt.settings());

            // Menu bar icon.
            let open = MenuItem::with_id(app, "open", "Open Marsmelo", true, None::<&str>)?;
            let bar = MenuItem::with_id(app, "bar", "New task…", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop current task", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Marsmelo", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &bar, &stop, &quit])?;
            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            TrayIconBuilder::with_id("tray")
                .icon_templated(icon)
                .menu(&menu)
                .tooltip("Marsmelo")
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "open" => show_main(app.clone()),
                    "bar" => toggle_bar(app),
                    "stop" => {
                        app.state::<AppState>().rt.control(Control::Stop);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            // Remember which app the person was using (Marsmelo acts there).
            std::thread::spawn(|| loop {
                mm_core::desktop::track_front_app();
                std::thread::sleep(Duration::from_millis(400));
            });

            // Phone link (off unless switched on in Settings).
            let remote = Arc::new(mm_remote::RemoteService::new(rt.clone(), emitter(&handle, false), Arc::new(mm_remote::KeychainStore)));
            let _ = app.state::<AppState>().remote.set(remote.clone());
            remote.submit(&rt.settings());
            tauri::async_runtime::spawn(remote.run_worker());

            // Telegram bridge (off unless switched on in Settings).
            let telegram = mm_telegram::TelegramService::new(rt.clone(), emitter(&handle, false));
            let _ = app.state::<AppState>().telegram.set(telegram.clone());
            tauri::async_runtime::spawn(async move { telegram.apply() });

            // Connectors and the schedule ticker.
            let rt2 = rt.clone();
            let h2 = handle.clone();
            tauri::async_runtime::spawn(async move {
                rt2.sync_connectors().await;
                loop {
                    let emit = emitter(&h2, true);
                    let _ = rt2.tick_schedules(emit.clone()).await;
                    let _ = rt2.maybe_dream(emit, mm_core::dream::IDLE_SECS, mm_core::dream::EVERY_SECS).await;
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps Marsmelo in the menu bar.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
        })
        .invoke_handler(tauri::generate_handler![
            app_state,
            save_settings,
            remote_status,
            remote_reset_pairing,
            set_api_key,
            test_key,
            list_models,
            request_permissions,
            open_privacy,
            chats,
            messages,
            rename_chat,
            delete_chat,
            run_task,
            control,
            memories,
            add_memory,
            update_memory,
            delete_memory,
            skills,
            delete_skill,
            telegram_status,
            set_telegram_token,
            set_telegram_enabled,
            remove_telegram_chat,
            dream_status,
            dream_now,
            list_skill_files,
            save_skill_file,
            delete_skill_file,
            import_skill_file,
            export_skill_file,
            reveal_skills_dir,
            schedules,
            preview_schedule,
            add_schedule,
            toggle_schedule,
            delete_schedule,
            run_schedule_now,
            connectors,
            save_connector,
            delete_connector,
            restart_connector,
            reveal_data_dir,
            usage,
            runs,
            show_main,
            hide_bar,
            bar_resize,
            voice_start,
            voice_stop,
            voice_cancel,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Marsmelo")
        .run(|app, event| {
            match event {
                tauri::RunEvent::Reopen { .. } => show_main(app.clone()),
                tauri::RunEvent::Exit => voice_kill(app),
                _ => {}
            }
        });
}
