//! Marsmelo desktop app: a chat window, a click-through overlay that shows
//! Marsmelo's cursor, and a floating command bar (Option+Space).

use mm_core::events::{Control, Event};
use mm_core::mm_store::{Connector, MemoryKind};
use mm_core::{Runtime, Settings, default_data_dir};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

struct AppState {
    rt: Arc<Runtime>,
    /// The phone link; created in `setup` once there is an app handle to emit through.
    remote: std::sync::OnceLock<Arc<mm_remote::RemoteService>>,
}

impl AppState {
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
    if old.hotkey != settings.hotkey {
        register_hotkey(&app, &settings.hotkey, Some(&old.hotkey));
    }
    let _ = app.emit("settings", &settings);
    if let Ok(remote) = st.remote() {
        let remote = remote.clone();
        tauri::async_runtime::spawn(async move { remote.apply(&settings).await });
    }
    Ok(())
}

// ------------------------------------------------------------------ phone

#[tauri::command]
async fn remote_status(st: State<'_, AppState>) -> R<Value> {
    let remote = st.remote()?.clone();
    let settings = st.rt.settings();
    // Make sure the link matches the settings, then describe it.
    remote.apply(&settings).await;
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
    Ok(serde_json::to_value(ms.into_iter().take(200).collect::<Vec<_>>()).map_err(err)?)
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
    if rt.is_running() {
        return Err("Marsmelo is already working on something. Stop it first.".into());
    }
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err("Type what you want done".into());
    }
    let chat_id = match chat_id {
        Some(c) => c,
        None => rt.store.create_chat(&chat_title(&task)).map_err(aerr)?.id,
    };
    spawn_run(app, rt, task, Some(chat_id));
    Ok(chat_id)
}

fn emitter(app: &AppHandle) -> mm_core::agent::Emit {
    let app = app.clone();
    Arc::new(move |e: Event| {
        if let Event::RunStarted { .. } = &e {
            show_overlay(&app, true);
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

fn spawn_run(app: AppHandle, rt: Arc<Runtime>, task: String, chat_id: Option<i64>) {
    let emit = emitter(&app);
    tauri::async_runtime::spawn(async move {
        if let Err(e) = rt.run_task(&task, chat_id, emit).await {
            let _ = app.emit("mm-error", format!("{e:#}"));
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
    st.rt.store.update_memory(id, &content).map_err(aerr)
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
}

fn register_hotkey(app: &AppHandle, combo: &str, old: Option<&str>) {
    let gs = app.global_shortcut();
    if let Some(o) = old.and_then(|o| o.parse::<Shortcut>().ok()) {
        let _ = gs.unregister(o);
    }
    match combo.parse::<Shortcut>() {
        Ok(s) => {
            if let Err(e) = gs.register(s) {
                eprintln!("could not register hotkey {combo}: {e}");
            }
        }
        Err(e) => eprintln!("bad hotkey {combo}: {e}"),
    }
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
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_bar(app);
                    }
                })
                .build(),
        )
        .manage(AppState { rt: rt.clone(), remote: std::sync::OnceLock::new() })
        .setup(move |app| {
            let handle = app.handle().clone();
            build_windows(&handle)?;
            register_hotkey(&handle, &rt.settings().hotkey, None);

            // Menu bar icon.
            let open = MenuItem::with_id(app, "open", "Open Marsmelo", true, None::<&str>)?;
            let bar = MenuItem::with_id(app, "bar", "New task…", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop current task", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Marsmelo", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &bar, &stop, &quit])?;
            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            TrayIconBuilder::with_id("tray")
                .icon(icon)
                .icon_as_template(true)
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
            let remote = Arc::new(mm_remote::RemoteService::new(rt.clone(), emitter(&handle), Arc::new(mm_remote::KeychainStore)));
            let _ = app.state::<AppState>().remote.set(remote.clone());
            let s0 = rt.settings();
            tauri::async_runtime::spawn(async move { remote.apply(&s0).await });

            // Connectors and the schedule ticker.
            let rt2 = rt.clone();
            let h2 = handle.clone();
            tauri::async_runtime::spawn(async move {
                rt2.sync_connectors().await;
                loop {
                    let emit = emitter(&h2);
                    let _ = rt2.tick_schedules(emit).await;
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps Marsmelo in the menu bar.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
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
            schedules,
            preview_schedule,
            add_schedule,
            toggle_schedule,
            delete_schedule,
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
        ])
        .build(tauri::generate_context!())
        .expect("error while building Marsmelo")
        .run(|app, event| {
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main(app.clone());
            }
        });
}
