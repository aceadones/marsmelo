//! Marsmelo desktop app: a chat window, a click-through overlay that shows
//! Marsmelo's cursor, and a floating command bar (Option+Space).

use mm_core::events::{Control, Event};
use mm_core::mm_store::{Connector, MemoryKind};
use mm_core::{Runtime, Settings, default_data_dir};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Listener;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use call::{call_expand, call_minimize, call_mute, call_pill_reset, call_pill_saved, call_requeue, call_start, call_state, call_stop, call_toggle, voice_permissions};

mod bots;
mod call;
mod draw;
mod guard;
mod glass;
mod island;
mod live;
#[cfg(target_os = "macos")]
mod mac_permissions;
mod reset;
mod trust;
mod timeline;
mod updates;
mod watch;

struct AppState {
    rt: Arc<Runtime>,
    background_tasks: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
    voice: VoiceState,
    call: call::CallState,
    live: live::LiveState,
    speaker: mm_core::speech::Speaker,
    /// The current run was asked for by voice (drives "speak when asked").
    by_voice: AtomicBool,
    /// The current request is a question (it gets a spoken answer); commands run silently.
    question: AtomicBool,
    /// Last agent cursor position in screen points (for placing the countdown pill).
    cursor: Mutex<(f64, f64)>,
    /// Where the bar window's top-left was last put by code, and where the user
    /// dragged it since (saved when the bar hides).
    bar: Mutex<BarPos>,
    /// The phone link; created in `setup` once there is an app handle to emit through.
    remote: std::sync::OnceLock<Arc<mm_remote::RemoteService>>,
    /// The optional Telegram bridge; created in `setup`, off unless switched on in Settings.
    telegram: std::sync::OnceLock<Arc<mm_telegram::TelegramService>>,
}

#[derive(Default)]
struct BarPos {
    placed: Option<(f64, f64)>,
    dragged: Option<(f64, f64)>,
    /// Opened from the pill: the window's bottom edge stays here and it grows upwards.
    anchor_bottom: Option<f64>,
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

/// Errors go to the screen and sometimes to a log: a key an error happened to carry is hidden.
fn err(e: impl std::fmt::Display) -> String {
    mm_sys::redact::redact(&e.to_string())
}

fn aerr(e: anyhow::Error) -> String {
    mm_sys::redact::redact(&format!("{e:#}"))
}

// ------------------------------------------------------------------ state

#[tauri::command]
async fn app_state(st: State<'_, AppState>) -> R<Value> {
    let rt = &st.rt;
    let agents = rt.agents().await;
    Ok(json!({
        "settings": rt.settings(),
        "has_key": rt.has_api_key(),
        // Why the saved key is not being used for the current connection (another host, or no https), if so.
        "key_notice": rt.key_notice(&rt.settings()),
        "permissions": mm_core::desktop::permissions(),
        "running": rt.is_running(),
        "active_chat": rt.active_chat(),
        "active": rt.active_run().map(|(run_id, chat_id)| json!({"run_id": run_id, "chat_id": chat_id})),
        "agents": agents,
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": rt.data_dir,
    }))
}

fn check_settings_urls(settings: &Settings) -> R<()> {
    // Addresses typed in Settings become places requests (and a saved key) go to.
    guard::check_http_url(&settings.base_url, true)?;
    guard::check_http_url(&settings.stt_base_url, true)?;
    guard::check_http_url(&settings.relay_url, true)
}

/// Does this change weaken a protection or send data somewhere new?
fn sensitive_change(old: &Settings, new: &Settings) -> bool {
    (old.always_ask && !new.always_ask)
        || (old.local_only && !new.local_only)
        || (!old.delegate_writes && new.delegate_writes)
        || (!old.remote_can_use_connectors && new.remote_can_use_connectors)
        || (!old.remote_enabled && new.remote_enabled)
        || (!old.relay_lan && new.relay_lan)
        || old.relay_url != new.relay_url
        || old.base_url != new.base_url
        || old.stt_base_url != new.stt_base_url
}

fn apply_settings(st: &AppState, app: &AppHandle, old: &Settings, settings: &Settings) -> R<()> {
    st.rt.save_settings(settings).map_err(aerr)?;
    let problems = if old.hotkey != settings.hotkey || old.push_to_talk_hotkey != settings.push_to_talk_hotkey || old.call_hotkey != settings.call_hotkey {
        reconcile_shortcuts(app, settings)
    } else {
        vec![]
    };
    let _ = app.emit("settings", settings);
    if let Ok(remote) = st.remote() {
        // Applied by the service's single worker, newest settings only.
        remote.submit(settings);
    }
    if problems.is_empty() { Ok(()) } else { Err(format!("Saved, but {}", problems.join("; "))) }
}

/// Runs on the main thread, so saves keep their order. A change that needs the system's "are you sure" box
/// is refused here with this word; the page then calls `save_settings_confirmed`.
const NEEDS_CONFIRM: &str = "confirm-needed";

#[tauri::command]
fn save_settings(st: State<'_, AppState>, app: AppHandle, mut settings: Settings) -> R<()> {
    check_settings_urls(&settings)?;
    let old = st.rt.settings();
    if settings.wake_phrase != old.wake_phrase {
        settings.wake_phrase = mm_core::wake::tidy(&settings.wake_phrase)?;
    }
    settings.follow_speed_change(&old);
    if sensitive_change(&old, &settings) {
        return Err(NEEDS_CONFIRM.into());
    }
    apply_settings(&st, &app, &old, &settings)
}

/// The same, asking first. The box can stay open for minutes: the app goes on meanwhile, and whatever else
/// was changed in that time is kept.
#[tauri::command]
async fn save_settings_confirmed(st: State<'_, AppState>, app: AppHandle, mut settings: Settings) -> R<()> {
    check_settings_urls(&settings)?;
    let old = st.rt.settings();
    settings.follow_speed_change(&old);
    if sensitive_change(&old, &settings) {
        let message = format!("Confirm changes to Marsmelo's permissions or service destinations.\nModel: {}\nSpeech: {}\nRelay: {}", settings.base_url, settings.stt_base_url, settings.relay_url);
        if !tokio::task::spawn_blocking(move || mm_sys::native_confirm("Change security settings?", &message)).await.unwrap_or(false) {
            return Err("Settings change cancelled".into());
        }
    }
    let now = st.rt.settings();
    let merged = now.with_changes(&old, &settings);
    apply_settings(&st, &app, &now, &merged)
}

/// Switch Background / Visual from the command bar or tray.
#[tauri::command]
fn set_mode(st: State<'_, AppState>, app: AppHandle, mode: String) -> R<()> {
    let mode = mm_core::Mode::parse(&mode).ok_or("mode must be background or visual")?;
    let mut s = st.rt.settings();
    s.mode = mode;
    st.rt.save_settings(&s).map_err(aerr)?;
    let _ = app.emit("settings", &s);
    Ok(())
}

// ------------------------------------------------------------------ telegram

#[tauri::command]
fn telegram_status(st: State<'_, AppState>) -> R<Value> {
    Ok(st.telegram()?.status())
}

/// Save the bot token in the Keychain (never in settings). Empty removes it.
#[tauri::command]
async fn set_telegram_token(st: State<'_, AppState>, token: Option<String>) -> R<Value> {
    if !tokio::task::spawn_blocking(|| mm_sys::native_confirm("Change Telegram bot token?", "Allow Marsmelo to change or remove the saved Telegram credential?")).await.unwrap_or(false) { return Err("Telegram token change cancelled".into()); }
    mm_telegram::api::set_keychain_token(token.as_deref()).map_err(aerr)?;
    let t = st.telegram()?;
    t.apply();
    Ok(t.status())
}

#[tauri::command]
async fn set_telegram_enabled(st: State<'_, AppState>, enabled: bool) -> R<Value> {
    if enabled && !tokio::task::spawn_blocking(|| mm_sys::native_confirm("Enable Telegram control?", "Allow authorized Telegram chats to send tasks to Marsmelo?")).await.unwrap_or(false) { return Err("Telegram control cancelled".into()); }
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
async fn remote_status(st: State<'_, AppState>, reveal: Option<bool>) -> R<Value> {
    let remote = st.remote()?.clone();
    let settings = st.rt.settings();
    // Read-only: settings are applied by the service's worker, never by a status poll.
    let reveal = reveal.unwrap_or(false);
    if reveal && !tokio::task::spawn_blocking(|| mm_sys::native_confirm("Reveal phone pairing link?", "Anyone who has this link can control Marsmelo. Reveal the link and QR code in the app?")).await.unwrap_or(false) {
        return Err("Pairing link disclosure cancelled".into());
    }
    let mut status = json!(remote.status(&settings).await);
    if !reveal { status["pairing_link"] = Value::Null; status["qr_svg"] = Value::Null; }
    Ok(status)
}

/// New room and secret: every phone paired so far stops working.
#[tauri::command]
async fn remote_reset_pairing(st: State<'_, AppState>) -> R<()> {
    if !tokio::task::spawn_blocking(|| mm_sys::native_confirm("Reset phone pairing?", "Disconnect all paired phones and create a new pairing secret?")).await.unwrap_or(false) { return Err("Pairing reset cancelled".into()); }
    let remote = st.remote()?.clone();
    remote.reset_pairing(&st.rt.settings()).await.map_err(aerr)
}

#[tauri::command(async)]
fn set_api_key(st: State<'_, AppState>, key: Option<String>) -> R<bool> {
    if !mm_sys::native_confirm("Change saved model key?", "Allow Marsmelo to change or remove the saved model credential?") { return Err("Key change cancelled".into()); }
    st.rt.set_api_key(key.as_deref()).map_err(aerr)?;
    Ok(st.rt.has_api_key())
}

#[tauri::command]
async fn test_key(st: State<'_, AppState>) -> R<Value> {
    let key = openrouter_key(&st)?;
    mm_models::OpenAiCompat::openrouter(key).key_info().await.map_err(aerr)
}

#[tauri::command]
async fn list_models(st: State<'_, AppState>, filter: Option<String>) -> R<Value> {
    let key = openrouter_key(&st)?;
    let mut ms = mm_models::OpenAiCompat::openrouter(key).list_models().await.map_err(aerr)?;
    if let Some(f) = filter.map(|f| f.to_lowercase()).filter(|f| !f.is_empty()) {
        ms.retain(|m| m.id.to_lowercase().contains(&f) || m.name.to_lowercase().contains(&f));
    }
    ms.retain(|m| m.tools);
    ms.sort_by(|a, b| a.prompt_per_m.total_cmp(&b.prompt_per_m));
    serde_json::to_value(ms.into_iter().take(200).collect::<Vec<_>>()).map_err(err)
}

/// The saved key, for OpenRouter only: a key saved for another host is never sent there.
fn openrouter_key(st: &AppState) -> R<String> {
    match st.rt.key_use("openrouter.ai") {
        mm_core::keyguard::KeyUse::Key(k) => Ok(k),
        mm_core::keyguard::KeyUse::NoKey => Err("Add an OpenRouter key first".into()),
        other => Err(other.explain().unwrap_or_else(|| "The saved key is not for OpenRouter.".into())),
    }
}

/// The key to use for `base_url`: the one typed in the field; else (for an address given) the saved one,
/// but only when it was saved for that very host. An empty result means "no key", which is right for a
/// server on this Mac. A key saved for another host is never reused: the person is asked to paste it again.
fn pick_key(st: &AppState, key: Option<String>, base_url: Option<&str>) -> R<String> {
    if let Some(k) = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        return Ok(k);
    }
    let Some(url) = base_url.map(str::trim).filter(|u| !u.is_empty()) else { return Ok(String::new()) };
    if mm_core::privacy::is_local_url(url) {
        return Ok(String::new()); // a cloud key never goes to a server on this Mac
    }
    match st.rt.key_use(url) {
        mm_core::keyguard::KeyUse::Key(k) => Ok(k),
        mm_core::keyguard::KeyUse::NoKey => Ok(String::new()),
        other => Err(other.explain().unwrap_or_default()),
    }
}

/// "Connect a model": work out the provider, the models this key can use and the best one.
#[tauri::command]
async fn connect_detect(st: State<'_, AppState>, key: Option<String>, base_url: Option<String>) -> R<Value> {
    if let Some(u) = base_url.as_deref() {
        guard::check_http_url(u, true)?;
    }
    let key = pick_key(&st, key, base_url.as_deref())?;
    let configured = st.rt.settings().brain_model;
    let r = mm_models::connect::connect(&key, base_url.as_deref(), Some(&configured)).await.map_err(|e| e.message)?;
    serde_json::to_value(r).map_err(err)
}

/// The optional speed test. Only ever called from the "Test speed" button.
#[tauri::command]
async fn connect_speed(st: State<'_, AppState>, key: Option<String>, base_url: String, models: Vec<String>) -> R<Value> {
    use mm_models::connect as c;
    guard::check_http_url(&base_url, false)?;
    let key = pick_key(&st, key, Some(&base_url))?;
    let kind = c::kind_for_url(&base_url);
    let all = c::list_models_as(kind, &base_url, &key).await.map_err(|e| e.to_string())?;
    let chosen: Vec<_> = models.iter().take(3).filter_map(|id| all.iter().find(|m| &m.id == id).cloned()).collect();
    if chosen.is_empty() {
        return Err("None of those models are available with this key".into());
    }
    serde_json::to_value(c::speed_check(&base_url, &key, kind, &chosen).await).map_err(err)
}

/// Save a connection: key to the Keychain (when one was typed), provider, base URL and model to Settings.
#[tauri::command(async)]
fn connect_save(st: State<'_, AppState>, app: AppHandle, key: Option<String>, openrouter: bool, provider_name: String, base_url: String, model: String) -> R<Value> {
    guard::check_http_url(&base_url, false)?;
    if !mm_sys::native_confirm("Save model connection?", &format!("Use the model service at {base_url} and allow updating its saved credential?")) { return Err("Connection change cancelled".into()); }
    if let Some(k) = key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        // The key belongs to the host it was just checked against.
        st.rt.set_api_key_for(Some(k), &base_url).map_err(aerr)?;
    } else if !mm_core::privacy::is_local_url(&base_url) {
        // No key typed: the saved one comes along only if it is for this very host.
        if let mm_core::keyguard::KeyUse::OtherHost { .. } | mm_core::keyguard::KeyUse::Insecure { .. } = st.rt.key_use(&base_url) {
            return Err(st.rt.key_use(&base_url).explain().unwrap_or_default());
        }
    }
    let mut s = st.rt.settings();
    s.apply_connection(openrouter, &provider_name, &base_url, &model);
    st.rt.save_settings(&s).map_err(aerr)?;
    let _ = app.emit("settings", &s);
    Ok(json!({"settings": s, "has_key": st.rt.has_api_key()}))
}

// ------------------------------------------------------------------ local models

/// Look for Ollama and LM Studio (and `url`, if given) on this Mac: what runs, what is installed, what each
/// model can do, and which one to use. Nothing leaves the Mac.
#[tauri::command]
async fn local_scan(st: State<'_, AppState>, url: Option<String>) -> R<Value> {
    let extra: Vec<String> = url.into_iter().filter(|u| !u.trim().is_empty()).collect();
    for u in &extra {
        guard::check_http_url(u, false)?;
        if !mm_core::privacy::is_local_url(u) {
            return Err("That address is not on this Mac. This scan only looks at servers running here.".into());
        }
    }
    let ram = tauri::async_runtime::spawn_blocking(mm_models::local::mac_ram_gb).await.ok().flatten();
    let scan = mm_models::local::scan(&extra, ram).await;
    let s = st.rt.settings();
    let mut v = serde_json::to_value(scan).map_err(err)?;
    v["current"] = json!({
        "provider": s.provider, "provider_name": s.provider_name, "base_url": s.base_url, "model": s.brain_model,
        "local": mm_core::privacy::is_local_url(&s.base_url) && s.provider == "openai-compatible",
        "local_only": s.local_only,
    });
    Ok(v)
}

/// "Use this": save a local model (no key). `local_only` (when given) also sets the Local only switch.
/// What a local model would be like on this Mac: which one, what it needs, about how fast. None on Windows.
#[tauri::command]
async fn local_fit() -> Option<mm_models::fit::Fit> {
    if cfg!(windows) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(mm_models::fit::this_mac).await.ok().flatten()
}

/// Download the suggested model into Ollama. Progress arrives as "local-pull" events.
#[tauri::command]
async fn local_pull(app: AppHandle) -> R<String> {
    let model = tauri::async_runtime::spawn_blocking(mm_models::fit::this_mac).await.ok().flatten().ok_or("No model is suggested for this computer")?.model;
    let last = Mutex::new(std::time::Instant::now() - Duration::from_secs(1));
    mm_models::local::pull(mm_models::local::OLLAMA_ROOT, &model, |status, done, total| {
        let mut l = last.lock().unwrap();
        if l.elapsed() > Duration::from_millis(250) || status == "success" {
            *l = std::time::Instant::now();
            let _ = app.emit("local-pull", json!({"status": status, "done": done, "total": total}));
        }
    })
    .await?;
    Ok(model)
}

/// The apps MarsMelo knows: when it met them, and what usually works there.
#[tauri::command]
fn known_apps(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.known_apps().map_err(aerr)?))
}

/// Forget what was learned about one app, or about all of them.
#[tauri::command]
fn forget_app(st: State<'_, AppState>, name: Option<String>) -> R<()> {
    st.rt.store.forget_app(name.as_deref()).map_err(aerr)
}

#[tauri::command]
fn local_use(st: State<'_, AppState>, app: AppHandle, label: String, api_url: String, model: String, local_only: Option<bool>) -> R<Value> {
    if !mm_core::privacy::is_local_url(&api_url) {
        return Err("That address is not on this Mac.".into());
    }
    let mut s = st.rt.settings();
    s.apply_connection(false, &label, &api_url, &model);
    if let Some(l) = local_only {
        s.local_only = l;
    }
    st.rt.save_settings(&s).map_err(aerr)?;
    let _ = app.emit("settings", &s);
    Ok(json!({"settings": s, "has_key": st.rt.has_api_key()}))
}

/// The usual speech-to-text servers and whether something listens at their address.
#[tauri::command]
async fn stt_find() -> R<Value> {
    serde_json::to_value(mm_models::transcribe::find_presets().await).map_err(err)
}

/// Send one second of silence to a speech server: proves the address, the model and the key work.
#[tauri::command]
async fn stt_test(st: State<'_, AppState>, url: String, model: Option<String>) -> R<Value> {
    guard::check_http_url(&url, false)?;
    let mut s = st.rt.settings();
    s.stt_base_url = url;
    s.stt_model = model.filter(|m| !m.trim().is_empty()).unwrap_or(s.stt_model);
    let t = s.transcriber("").map_err(aerr)?;
    // Same privacy rules as a real recording (Local only refuses a server off this Mac).
    st.rt.guard_speech(&s, mm_models::transcribe::silence_wav(1).len()).map_err(|e| mm_core::privacy::explain_speech(&e))?;
    let r = t.test().await.map_err(aerr)?;
    Ok(json!({"ms": r.ms, "text": r.text, "base_url": t.base_url(), "local": mm_core::privacy::is_local_url(t.base_url())}))
}

#[tauri::command]
async fn request_permissions() -> R<Value> {
    tauri::async_runtime::spawn_blocking(|| json!(mm_core::desktop::request_permissions()))
        .await
        .map_err(err)
}

/// "Control other apps" (Automation): what macOS says per app, or with `request` ask for all of them now.
#[tauri::command]
async fn automation_permissions(request: bool) -> R<Value> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || if request { mac_permissions::request_automation() } else { mac_permissions::check_automation() })
            .await
            .map_err(err)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = request;
        Ok(json!({"supported": false, "apps": []}))
    }
}

// Onboarding's fixed external link; no arbitrary URL is accepted from the webview.
#[tauri::command]
fn open_openrouter_keys() -> R<()> {
    mm_input::open_url("https://openrouter.ai/keys").map_err(err)
}

#[tauri::command]
fn open_ollama_page() -> R<()> {
    mm_input::open_url("https://ollama.com/download").map_err(err)
}

#[tauri::command]
async fn open_privacy(pane: String) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || open_privacy_blocking(pane))
        .await
        .map_err(err)?
}

fn open_privacy_blocking(pane: String) -> R<()> {
    // Let the system's first permission prompt remain visible before opening Settings.
    // A second click opens the pane if the user still needs to change the permission.
    #[cfg(target_os = "macos")]
    {
        static SCREEN_REQUESTED: AtomicBool = AtomicBool::new(false);
        static ACCESS_REQUESTED: AtomicBool = AtomicBool::new(false);
        if pane == "screen" && !mm_core::desktop::permissions().screen_recording
            && !SCREEN_REQUESTED.swap(true, Ordering::SeqCst)
        {
            mac_permissions::request_screen_recording();
            return Ok(());
        }
        if pane == "accessibility" && !mm_core::desktop::permissions().accessibility
            && !ACCESS_REQUESTED.swap(true, Ordering::SeqCst)
        {
            mm_core::desktop::request_accessibility();
            return Ok(());
        }
    }
    match pane.as_str() {
        "screen" => {
            #[cfg(target_os = "macos")]
            mac_permissions::request_screen_recording();
            #[cfg(not(target_os = "macos"))]
            mm_core::desktop::request_screen_recording();
        }
        "mic" => {
            #[cfg(target_os = "macos")]
            mac_permissions::request_microphone();
        }
        "speech" => {
            #[cfg(target_os = "macos")]
            mac_permissions::request_speech();
        }
        // Automation is asked for every app together by `automation_permissions`; this only opens its page.
        "automation" => {}
        _ => mm_core::desktop::request_accessibility(),
    }
    // Windows has no per-app privacy gate for what Marsmelo does, except the microphone.
    if cfg!(windows) {
        let page = if matches!(pane.as_str(), "mic" | "speech") { "ms-settings:privacy-microphone" } else { "ms-settings:privacy" };
        return mm_input::open_system_page(page).map_err(err);
    }
    let anchor = match pane.as_str() {
        "screen" => "Privacy_ScreenCapture",
        "mic" => "Privacy_Microphone",
        "speech" => "Privacy_SpeechRecognition",
        "automation" => "Privacy_Automation",
        _ => "Privacy_Accessibility",
    };
    // Newer macOS versions moved the privacy panes; try the current link, then the old one.
    let modern = format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?{anchor}");
    let legacy = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
    let ok = std::process::Command::new("open").arg(&modern).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        std::process::Command::new("open").arg(&legacy).spawn().map_err(err)?;
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn app_bundle_path(exe: &std::path::Path) -> Option<&std::path::Path> {
    exe.parent()?.ancestors().find(|p| p.extension().is_some_and(|ext| ext == "app"))
}

#[tauri::command(async)]
fn reveal_app() -> R<()> {
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().map_err(err)?;
        let bundle = app_bundle_path(&exe).ok_or("Marsmelo is not running inside an app bundle.")?;
        let status = std::process::Command::new("/usr/bin/open").arg("-R").arg(bundle).status().map_err(err)?;
        if status.success() {
            return Ok(());
        }
        Err("Could not reveal Marsmelo in Finder.".into())
    }
    #[cfg(not(target_os = "macos"))]
    Err("Finder is only available on macOS.".into())
}

#[cfg(test)]
mod bundle_tests {
    use super::app_bundle_path;
    use std::path::Path;

    #[test]
    fn finds_the_running_app_bundle() {
        for bundle in ["/Applications/Marsmelo.app", "/Users/amal/Downloads/Marsmelo Beta.app"] {
            let exe = Path::new(bundle).join("Contents/MacOS/marsmelo-app");
            assert_eq!(app_bundle_path(&exe), Some(Path::new(bundle)));
        }
        assert_eq!(app_bundle_path(Path::new("/tmp/target/debug/marsmelo-app")), None);
    }
}

/// Forget Marsmelo's saved permission so macOS asks again. Fixes the "it is switched on but
/// still says Needed" case that happens after the app is rebuilt or updated.
#[tauri::command(async)]
fn reset_permissions() -> R<()> {
    if cfg!(windows) {
        return Ok(()); // nothing is remembered per app on Windows
    }
    for svc in ["Accessibility", "ScreenCapture", "Microphone", "SpeechRecognition"] {
        let _ = std::process::Command::new("tccutil").args(["reset", svc, "app.marsmelo.desktop"]).status();
    }
    Ok(())
}

#[tauri::command]
fn reveal_data_dir(st: State<'_, AppState>) -> R<()> {
    mm_input::open_path(&st.rt.data_dir).map_err(err)?;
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
    /// The recording goes to a speech server (Settings, Voice): finishing can take a while.
    server: bool,
}

/// How long the sidecar gets to produce its final text after "stop".
const VOICE_STOP_DEADLINE: Duration = Duration::from_secs(4);
/// Same, when a speech server turns the recording into text (a long recording on a big model takes a while).
const VOICE_SERVER_DEADLINE: Duration = Duration::from_secs(190);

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
    if cfg!(windows) {
        return Err("Voice input is not available on Windows yet. Type your task instead.".into());
    }
    Err("Voice input is not installed. Run voice/build.sh and rebuild.".into())
}

/// Forward one sidecar message, stamped with the session it belongs to.
fn voice_emit(app: &AppHandle, target: &str, session: u64, mut v: Value) {
    v["session"] = json!(session);
    // The cursor pill shows a mic ripple while listening.
    match v["type"].as_str() {
        Some("ready") => {
            show_overlay(app, true);
            let _ = app.emit_to("overlay", "pill-listen", true);
            island::listening(app, true);
        }
        Some("final") | Some("error") | Some("end") => {
            let _ = app.emit_to("overlay", "pill-listen", false);
            island::listening(app, false);
            show_overlay(app, false);
        }
        _ => {}
    }
    let _ = app.emit_to(target, "voice", v);
}

/// Start a session; returns its id. Every "voice" event carries that id.
fn voice_start_inner(app: &AppHandle, locale: Option<String>, target: &str) -> R<u64> {
    guard::check_voice_target(target)?;
    if let Some(l) = locale.as_deref() {
        guard::check_locale(l)?;
    }
    let st = app.state::<AppState>();
    if st.call.active() {
        return Err("You are on a call: just talk, or end the call first.".into());
    }
    if st.live.active() {
        return Err("You are on a live call: just talk, or end it first.".into());
    }
    let mut cur = st.voice.cur.lock().map_err(|_| "voice lock poisoned".to_string())?;
    if cur.is_some() {
        return Err("Already listening".into());
    }
    let path = sidecar_path()?;
    let cfg = st.rt.settings();
    let loc = locale.filter(|l| !l.trim().is_empty()).or_else(|| Some(cfg.voice_locale.clone()).filter(|l| !l.trim().is_empty()));
    // Speech server chosen in Settings: the helper only records, and Marsmelo sends the file.
    let server = cfg.stt_uses_server();
    if server && cfg.stt_base_url.trim().is_empty() {
        return Err(mm_core::stt::NO_ADDRESS.into());
    }
    let mut cmd = Command::new(path);
    if server {
        cmd.arg("--record");
    }
    if let Some(l) = loc.as_ref() {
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
    *cur = Some(VoiceSession { id, child, stdin, target: target.to_string(), server });
    drop(cur);

    let app2 = app.clone();
    let target = target.to_string();
    let loc = loc.unwrap_or_default();
    std::thread::spawn(move || {
        let mut terminal = false;
        // Early start: safe steps begin while the person is still holding the key.
        let early = call::early_driver(&app2);
        early.reset();
        let ticking = Arc::new(AtomicBool::new(true));
        {
            let (early, ticking) = (early.clone(), ticking.clone());
            std::thread::spawn(move || {
                while ticking.load(Ordering::SeqCst) {
                    early.tick();
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
            // A finished recording goes to the speech server; its text (or its error) replaces the event.
            if v["type"].as_str() == Some("recorded") {
                // Tell the window to wait longer than its usual limit.
                voice_emit(&app2, &target, id, json!({"type": "busy", "ms": 190_000, "text": "Transcribing…"}));
                v = voice_transcribe(&app2, v["path"].as_str().unwrap_or(""), &loc);
            }
            if matches!(v["type"].as_str(), Some("final") | Some("error")) {
                terminal = true;
            }
            match v["type"].as_str() {
                Some("partial") => early.partial(v["text"].as_str().unwrap_or("")),
                Some("level") => early.level(v["rms"].as_f64().unwrap_or(0.0)),
                Some("final") => {
                    let text = v["text"].as_str().unwrap_or("").to_string();
                    let plan = early.finish(&text);
                    match plan.remaining {
                        Some(rest) => v["text"] = json!(rest),
                        None => {
                            // Everything already ran: the window clears the box and sends nothing.
                            v["text"] = json!("");
                            v["early_consumed"] = json!(true);
                        }
                    }
                }
                _ => {}
            }
            voice_emit(&app2, &target, id, v);
        }
        ticking.store(false, Ordering::SeqCst);
        early.reset();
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

/// Send a recording (a WAV file the helper wrote) to the speech server and turn the answer into a
/// "final" or "error" voice event. The file is deleted afterwards.
fn voice_transcribe(app: &AppHandle, path: &str, locale: &str) -> Value {
    let rt = app.state::<AppState>().rt.clone();
    // Only a .wav in the temp folder is read (and then deleted), whatever the helper says.
    if !guard::is_recording_path(path) {
        return json!({"type": "error", "message": "Could not read the recording."});
    }
    let wav = std::fs::read(path);
    let _ = std::fs::remove_file(path);
    let Ok(wav) = wav else { return json!({"type": "error", "message": "Could not read the recording."}) };
    match tauri::async_runtime::block_on(rt.transcribe_wav(&wav, locale)) {
        Ok(text) => json!({"type": "final", "text": text}),
        Err(e) => json!({"type": "error", "message": mm_core::privacy::explain_speech(&e)}),
    }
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
    let deadline = if s.server { VOICE_SERVER_DEADLINE } else { VOICE_STOP_DEADLINE };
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
            std::thread::sleep(deadline);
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
    if !s.call_hotkey.trim().is_empty() {
        match parse_shortcut(&s.call_hotkey) {
            Some(c) if Some(c) == bar || Some(c) == parse_shortcut(&s.push_to_talk_hotkey) => problems.push("the call shortcut is already used by another shortcut".to_string()),
            Some(c) => {
                if let Err(e) = gs.register(c) {
                    problems.push(format!("could not register call shortcut {}: {e}", s.call_hotkey));
                }
            }
            None => problems.push(format!("\"{}\" is not a valid call shortcut", s.call_hotkey)),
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
            st.speaker.stop();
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

/// The conversation everything continues (None once it went idle or was closed).
#[tauri::command]
fn active_chat(st: State<'_, AppState>) -> Option<i64> {
    st.rt.active_chat()
}

/// Close the current conversation: the next request starts a fresh one.
#[tauri::command]
fn new_conversation(st: State<'_, AppState>, app: AppHandle) -> R<()> {
    st.rt.new_conversation().map_err(aerr)?;
    let _ = app.emit("conversation", json!({"chat_id": Value::Null}));
    Ok(())
}

/// The tail of the active conversation, for the command bar's compact thread line.
#[tauri::command]
fn bar_thread(st: State<'_, AppState>) -> R<Value> {
    let Some(id) = st.rt.active_chat() else { return Ok(Value::Null) };
    let chat = st.rt.store.get_chat(id).map_err(aerr)?;
    let last: Vec<Value> = st
        .rt
        .store
        .recent_messages(id, 2)
        .map_err(aerr)?
        .into_iter()
        .map(|m| json!({"role": m.role, "content": mm_core::short_text(&m.content, 240)}))
        .collect();
    Ok(json!({"chat_id": id, "title": chat.map(|c| c.title), "last": last}))
}

/// Start a task. Returns the chat id at once; progress arrives as "mm" events.
#[tauri::command]
fn run_task(st: State<'_, AppState>, app: AppHandle, task: String, chat_id: Option<i64>, by_voice: Option<bool>) -> R<i64> {
    let rt = st.rt.clone();
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err("Type what you want done".into());
    }
    // Take the run slot before saying yes: a double click or a ticker race is refused here.
    let slot = match rt.try_reserve() {
        Ok(s) => s,
        // Busy, but this one is for the background anyway.
        Err(_) if bots::take(&app, &task) => return rt.resolve_chat(chat_id, &task).map_err(aerr),
        Err(_) => return Err("Marsmelo is already working on something. Stop it first.".into()),
    };
    // Bar, composer, voice and instant commands all continue the one active chat.
    let chat_id = rt.resolve_chat(chat_id, &task).map_err(aerr)?;
    st.speaker.stop();
    st.by_voice.store(by_voice.unwrap_or(false), Ordering::SeqCst);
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
            if scheduled {
                app.state::<AppState>().by_voice.store(false, Ordering::SeqCst);
            }
        }
        talk_and_pill(&app, &e);
        island::on_event(&app, &e);
        match &e {
            Event::AskUser { .. } => notify(&app, scheduled, "Needs you".into()),
            // Budget notices always reach you, even with the window in front.
            Event::Budget { message, .. } => {
                let _ = app.notification().builder().title("Marsmelo budget").body(message.clone()).show();
            }
            // A watch you asked for speaks up even with the window in front. The line is the one matched line.
            Event::WatchFired { app: name, line, .. } => {
                if app.state::<AppState>().rt.settings().notify {
                    let _ = app.notification().builder().title(format!("{name}: watch")).body(short(line, 120)).show();
                }
            }
            Event::Queued { question, .. } => notify(&app, true, format!("Away: saved a question for you: {}", short(question, 80))),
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
        if let Event::Draw { .. } = &e {
            show_overlay(&app, true);
        }
        let _ = app.emit("mm", &e);
        if finished {
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(3400)).await;
                show_overlay(&app2, false);
            });
        }
    })
}

/// Track the cursor, run the countdown pill's window, and speak the few things worth saying.
fn talk_and_pill(app: &AppHandle, e: &Event) {
    use mm_core::speech::{confirm_phrase, one_sentence, should_speak};
    let st = app.state::<AppState>();
    let cfg = st.rt.settings();
    let speak = |text: &str| {
        if should_speak(cfg.speak_replies, st.by_voice.load(Ordering::SeqCst)) || (cfg.call_speak_replies && st.call.active()) {
            st.speaker.speak(text, &cfg.speech_voice, cfg.speech_rate);
        }
    };
    let question = || st.question.load(Ordering::SeqCst);
    match e {
        Event::RunStarted { task, .. } => {
            st.question.store(mm_core::speech::is_question(task), Ordering::SeqCst);
        }
        Event::Cursor { x, y, .. } => {
            if let Ok(mut c) = st.cursor.lock() {
                *c = (*x, *y);
            }
        }
        Event::Confirm { seconds, needs_click, action, .. } => {
            show_pill_ctl(app);
            speak(&confirm_phrase(action, *seconds, *needs_click));
        }
        Event::ConfirmResolved { .. } => hide_pill_ctl(app),
        Event::AskUser { question, .. } => speak(question),
        // The model's say is reserved for answers and things the person must know (see the prompt).
        Event::Say { text } if question() => speak(&mm_core::speech::answer_text(text)),
        Event::WatchFired { app: name, line, .. } => {
            use mm_core::speech::SpeakReplies;
            if matches!(cfg.speak_replies, SpeakReplies::Always) || (cfg.speak_replies == SpeakReplies::WhenAsked && st.by_voice.load(Ordering::SeqCst)) {
                st.speaker.speak(&format!("{name}: {}", one_sentence(line)), &cfg.speech_voice, cfg.speech_rate);
            }
        }
        Event::Finished { status, summary, .. } => {
            hide_pill_ctl(app);
            // Quiet unless there is something to hear: an answer or a failure. No "Opened Spotify", no "Done".
            if let Some(line) = mm_core::speech::finish_line(*status, summary, question()) {
                speak(&line);
            }
        }
        _ => {}
    }
}

/// Size of the countdown pill window (points). The overlay is click-through, so
/// the two buttons live in this small separate window instead.
const PILL_CTL: (f64, f64) = (268.0, 30.0);
/// Transparent room around the countdown pill so its shadow is not clipped:
/// left/right, top, bottom.
const PILL_PAD: (f64, f64, f64) = (16.0, 10.0, 20.0);

fn show_pill_ctl(app: &AppHandle) {
    // The Island carries the countdown now; the small separate pill is the legacy one.
    if !app.state::<AppState>().rt.settings().legacy_pills {
        return;
    }
    let Some(w) = app.get_webview_window("pillctl") else { return };
    let (sw, sh) = mm_capture_size();
    let cur = app.state::<AppState>().cursor.lock().map(|c| *c).unwrap_or((sw / 2.0, sh / 2.0));
    // A hidden cursor leaves it at the corner: park the pill low and central then.
    let cur = if cur.0 <= 0.0 && cur.1 <= 0.0 { (sw / 2.0 - 20.0, sh - 140.0) } else { cur };
    let (x, y) = mm_core::pill::pill_origin(cur, PILL_CTL, (sw, sh));
    let _ = w.set_position(tauri::LogicalPosition::new(x - PILL_PAD.0, y - PILL_PAD.1));
    let _ = w.show();
}

fn hide_pill_ctl(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("pillctl") {
        let _ = w.hide();
    }
}

fn spawn_run(app: AppHandle, rt: Arc<Runtime>, slot: mm_core::Reservation, task: String, chat_id: Option<i64>, schedule_id: Option<i64>) {
    let emit = emitter(&app, false);
    tauri::async_runtime::spawn(async move {
        let res = rt.run_reserved_from(mm_core::RunOrigin::Webview, slot, &task, chat_id, emit.clone(), None).await;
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
fn control(app: AppHandle, st: State<'_, AppState>, c: Control) -> bool {
    if matches!(c, Control::Stop) {
        return stop_everything(&app);
    }
    st.live.takes(&c) || st.rt.control(c)
}

/// Every way to say Stop does this: the button, the menu bar, the app menu, Esc Esc.
fn stop_everything(app: &AppHandle) -> bool {
    // Esc Esc in our own window arrives twice (from the page and from the key watcher). The second one
    // finds the task already gone, and must not take that for "hang up the call".
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let again = LAST.lock().unwrap().replace(std::time::Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_millis(500));
    let st = app.state::<AppState>();
    st.speaker.stop();
    // On a Live call the whole call is the "task": Stop hangs up.
    if st.live.active() {
        live::end(app);
        return true;
    }
    let landed = st.rt.control(Control::Stop);
    // Nothing was running but a call is on: Stop ends the call.
    if !landed && !again && st.call.active() {
        call::end(app, "ended");
        return true;
    }
    landed || again
}

/// Esc Esc stops the task whichever app is in front. The key is only looked at while there is
/// something to stop.
fn watch_esc_esc(app: AppHandle) {
    std::thread::spawn(move || {
        let mut keys = mm_input::EscEsc::default();
        loop {
            let st = app.state::<AppState>();
            if !(st.rt.is_running() || st.live.active()) {
                keys = Default::default();
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            if keys.poll() {
                stop_everything(&app);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// Esc or the talk shortcut: silence the voice at once.
#[tauri::command]
fn speak_stop(st: State<'_, AppState>) {
    st.speaker.stop();
}

/// Say a line with the saved voice settings (the Settings "Try it" button).
#[tauri::command]
fn speak_test(st: State<'_, AppState>, text: Option<String>, voice: Option<String>, rate: Option<f32>) {
    let cfg = st.rt.settings();
    let text = text.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "Hi, this is how I sound.".into());
    st.speaker.speak(&text, voice.as_deref().unwrap_or(&cfg.speech_voice), rate.unwrap_or(cfg.speech_rate));
}

/// Installed system voices, for the Settings picker.
#[tauri::command(async)]
fn voices() -> Vec<mm_core::speech::Voice> {
    mm_core::speech::voices()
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
    let path = guard::clean_path(&path)?;
    Ok(json!(mm_core::skills::import(&skills_dir(&st), &path).map_err(aerr)?))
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
    mm_input::open_path(&d).map_err(err)?;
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
    st.by_voice.store(false, Ordering::SeqCst);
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
    // The screen gets names and no token values.
    let stored = st.rt.store.list_connectors_redacted().map_err(aerr)?;
    let status = st.rt.connector_status().await;
    Ok(json!({"stored": stored, "status": status, "catalogue": mm_mcp::catalogue()}))
}

/// Start a connector the person just asked for. A remote one that wants a sign-in opens their
/// browser, and the tokens are saved with the connector's other secrets.
async fn connect_connector(rt: &Runtime, c: &Connector) -> anyhow::Result<()> {
    let open = |page: &str| mm_input::open_url(page);
    rt.connectors
        .connect(c, &open, |tokens| {
            let mut signed_in = c.clone();
            signed_in.env.insert("OAUTH".into(), tokens);
            rt.store.upsert_connector(&signed_in)
        })
        .await
}

#[tauri::command]
async fn save_connector(st: State<'_, AppState>, mut connector: Connector) -> R<Value> {
    // What a connector may start is checked before anything is saved.
    guard::check_connector(&connector)?;
    let stored = st.rt.store.list_connectors_redacted().map_err(aerr)?;
    let old = stored.iter().find(|c| if connector.id != 0 { c.id == connector.id } else { c.name == connector.name });
    guard::forget_for_another_server(&mut connector, old);
    let remote = connector.kind == "mcp-http";
    let message = if remote {
        let host = mm_mcp::check_url(&connector.command)?.host_str().unwrap_or_default().to_string();
        format!("Connect {} to the server at {host}?\nMarsMelo will send it what a task needs and use the tools it offers.", connector.name)
    } else {
        format!("Save connector {} and allow it to run this program?\n{}\nArguments: {:?}\nCredential names: {:?}", connector.name, connector.command, connector.args, connector.env.keys().collect::<Vec<_>>())
    };
    let message = mm_sys::redact::redact(&message);
    if !tokio::task::spawn_blocking(move || mm_sys::native_confirm("Allow plugin?", &message)).await.unwrap_or(false) {
        return Err("Plugin change cancelled".into());
    }
    let c = st.rt.store.upsert_connector(&connector).map_err(aerr)?;
    if c.enabled
        && let Err(e) = connect_connector(&st.rt, &c).await
    {
        // A server that never connected is not left behind; the page says why.
        if remote && old.is_none() {
            st.rt.store.delete_connector(c.id).map_err(aerr)?;
            st.rt.sync_connectors().await;
        }
        return Err(aerr(e));
    }
    st.rt.sync_connectors().await;
    Ok(json!(c.redacted()))
}

#[tauri::command]
async fn restart_connector(st: State<'_, AppState>, id: i64) -> R<()> {
    let c = st.rt.store.list_connectors().map_err(aerr)?.into_iter().find(|c| c.id == id).ok_or("No such connector")?;
    connect_connector(&st.rt, &c).await.map_err(aerr)
}

/// The page where the person gets a plugin's key. Only addresses from our own catalogue: the screen
/// names a plugin, never an address.
#[tauri::command]
fn open_plugin_page(id: String) -> R<()> {
    let entry = mm_mcp::catalogue().servers.into_iter().find(|e| e.id == id).ok_or("No such plugin")?;
    mm_input::open_url(&entry.auth.page).map_err(err)
}

/// Stop waiting for a sign-in in the browser.
#[tauri::command]
fn cancel_sign_in() {
    mm_mcp::cancel_sign_in();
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

/// Phrases that missed the instant list but were one simple action, and the shortcuts saved from them.
#[tauri::command]
fn instant_info(st: State<'_, AppState>) -> R<Value> {
    Ok(json!({"suggestions": st.rt.store.list_suggestions(30).map_err(aerr)?, "shortcuts": st.rt.store.list_shortcuts().map_err(aerr)?}))
}

#[tauri::command]
fn instant_save(st: State<'_, AppState>, id: i64) -> R<Value> {
    Ok(json!(st.rt.store.save_suggestion_as_shortcut(id).map_err(aerr)?))
}

#[tauri::command]
fn instant_dismiss(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.dismiss_suggestion(id).map_err(aerr)
}

#[tauri::command]
fn instant_delete(st: State<'_, AppState>, id: i64) -> R<()> {
    st.rt.store.delete_shortcut(id).map_err(aerr)
}

#[tauri::command]
fn runs(st: State<'_, AppState>) -> R<Value> {
    Ok(json!(st.rt.store.list_runs(100).map_err(aerr)?))
}

// ------------------------------------------------------------------ windows

/// The bold "Marsmelo" menu at the top left of the screen, plus Edit (copy and paste in text
/// fields need it) and Window. Replaces the default menu.
#[cfg(target_os = "macos")]
fn app_menu(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{AboutMetadata, Submenu};
    let item = |id: &str, label: &str, accel: Option<&str>| MenuItem::with_id(app, id, label, true, accel);
    let sep = || PredefinedMenuItem::separator(app);
    let about = PredefinedMenuItem::about(app, Some("About Marsmelo"), Some(AboutMetadata { name: Some("Marsmelo".into()), ..Default::default() }))?;
    let marsmelo = Submenu::with_items(app, "Marsmelo", true, &[
        &about,
        &item("am-update", "Check for Updates…", None)?,
        &sep()?,
        &item("am-settings", "Settings…", Some("CmdOrCtrl+,"))?,
        &item("am-permissions", "Permissions…", None)?,
        &sep()?,
        &item("am-new", "New Task…", Some("CmdOrCtrl+N"))?,
        &item("am-stop", "Stop Current Task", Some("CmdOrCtrl+."))?,
        &sep()?,
        &PredefinedMenuItem::hide(app, None)?,
        &PredefinedMenuItem::hide_others(app, None)?,
        &PredefinedMenuItem::show_all(app, None)?,
        &sep()?,
        &PredefinedMenuItem::quit(app, Some("Quit Marsmelo"))?,
    ])?;
    let edit = Submenu::with_items(app, "Edit", true, &[
        &PredefinedMenuItem::undo(app, None)?,
        &PredefinedMenuItem::redo(app, None)?,
        &sep()?,
        &PredefinedMenuItem::cut(app, None)?,
        &PredefinedMenuItem::copy(app, None)?,
        &PredefinedMenuItem::paste(app, None)?,
        &PredefinedMenuItem::select_all(app, None)?,
    ])?;
    let window = Submenu::with_items(app, "Window", true, &[
        &PredefinedMenuItem::minimize(app, None)?,
        &PredefinedMenuItem::close_window(app, None)?,
    ])?;
    let menu = Menu::with_items(app, &[&marsmelo, &edit, &window])?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, e| match e.id.as_ref() {
        _ if reset::in_progress() => (),
        "am-update" => updates::on_tray(app),
        "am-settings" | "am-permissions" => {
            show_main(app.clone());
            let section = if e.id.as_ref() == "am-permissions" { "Permissions" } else { "" };
            let _ = app.emit_to("main", "menu-nav", json!({"page": "settings", "section": section}));
        }
        "am-new" => toggle_bar(app),
        "am-stop" => {
            stop_everything(app);
        }
        _ => {}
    });
    Ok(())
}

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
    persist_bar_pos(&app);
    if let Some(w) = app.get_webview_window("bar") {
        let _ = w.hide();
    }
    // Closed while it still works: keep the small pill so the run can be reopened.
    if app.state::<AppState>().rt.is_running() {
        show_bar_pill(&app);
    } else {
        hide_bar_pill(&app);
    }
}

/// The collapsed bar's window size (points): a fixed 146 x 34 capsule with 12 pt of padding
/// all round, so the native glass layer behind it matches it exactly.
const BAR_PILL: (f64, f64) = (170.0, 58.0);
/// The pill window's padding around its capsule (points).
const BAR_PILL_PAD: f64 = 12.0;

/// The pill is on screen (hover opens the bar from it).
static PILL_SHOWN: AtomicBool = AtomicBool::new(false);
/// The bar was opened by hovering the pill and not used yet: it folds back when the pointer leaves.
static HOVER_OPEN: AtomicBool = AtomicBool::new(false);

/// Main screen as a logical rectangle (x, y, w, h).
fn primary_rect(app: &AppHandle) -> (f64, f64, f64, f64) {
    match app.primary_monitor().ok().flatten() {
        Some(m) => {
            let s = m.scale_factor();
            let p = m.position().to_logical::<f64>(s);
            let z = m.size().to_logical::<f64>(s);
            (p.x, p.y, z.width, z.height)
        }
        None => {
            let (w, h) = mm_capture_size();
            (0.0, 0.0, w, h)
        }
    }
}

/// Where the pill window sits: bottom right of the main screen, above the Dock.
fn bar_pill_origin(app: &AppHandle) -> (f64, f64) {
    let (sx, sy, sw, sh) = primary_rect(app);
    (sx + sw - BAR_PILL.0 - 8.0, sy + sh - BAR_PILL.1 - 76.0)
}

/// The pill page draws its capsule right-aligned with 12 pt padding, 34 pt tall, vertically centred.
const PILL_INSET_RIGHT: f64 = 12.0;
const PILL_H: f64 = 34.0;

/// Where the bar window goes when it opens from the pill: its card's bottom-right corner on the
/// pill's, so the pill seems to grow into the bar. Returns (x, y, bottom of the window).
fn bar_above_pill(pill: (f64, f64), bar_h: f64, screen_x: f64) -> (f64, f64, f64) {
    let pad = mm_core::pill::BAR_PAD;
    let pill_right = pill.0 + BAR_PILL.0 - PILL_INSET_RIGHT;
    let pill_bottom = pill.1 + (BAR_PILL.1 + PILL_H) / 2.0;
    let x = (pill_right + pad - BAR_W).max(screen_x - pad);
    let bottom = pill_bottom + pad;
    (x, bottom - bar_h, bottom)
}

/// The collapsed pill's glass, inside its own window.
fn pill_shape() -> glass::Shape {
    glass::Shape { x: BAR_PILL_PAD, y: BAR_PILL_PAD, w: BAR_PILL.0 - 2.0 * BAR_PILL_PAD, h: PILL_H }
}

/// The bar's glass in a window `h` points tall.
fn card_shape(h: f64) -> glass::Shape {
    let pad = mm_core::pill::BAR_PAD;
    glass::Shape { x: pad, y: pad, w: mm_core::pill::BAR_CARD_W, h: h - 2.0 * pad }
}

/// The same spot as the collapsed pill, seen from the bar's window: its bottom right corner.
fn seed_shape(h: f64) -> glass::Shape {
    let c = card_shape(h);
    let w = pill_shape().w;
    glass::Shape { x: c.x + c.w - w, y: c.y + c.h - PILL_H, w, h: PILL_H }
}

fn bar_height(w: &tauri::WebviewWindow) -> f64 {
    w.outer_size().ok().and_then(|s| w.scale_factor().ok().map(|f| s.to_logical::<f64>(f).height)).unwrap_or(72.0)
}

const CARD_RADIUS: f64 = 20.0;
/// Growing out of the pill, and folding back into it (the page uses the same times, see bar.html).
const GROW_MS: u32 = 300;
const FOLD_MS: u32 = 200;
/// Counts openings, so a fold that is under way cannot put away a bar that is open again.
static BAR_OPENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The bar shrinks to a small pill at the bottom right of the main screen, above the Dock.
fn show_bar_pill(app: &AppHandle) {
    let Some(w) = app.get_webview_window("barpill") else { return };
    let (x, y) = bar_pill_origin(app);
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
    // show() only: the pill never takes focus from the app being used.
    let _ = w.show();
    PILL_SHOWN.store(true, Ordering::SeqCst);
}

fn hide_bar_pill(app: &AppHandle) {
    PILL_SHOWN.store(false, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("barpill") {
        let _ = w.hide();
    }
}

/// The pointer is over `label`'s window, less `pad` points of transparent padding.
fn pointer_over(app: &AppHandle, label: &str, pad: f64, at: tauri::PhysicalPosition<f64>) -> bool {
    let Some(w) = app.get_webview_window(label) else { return false };
    let (Ok(p), Ok(z), Ok(f)) = (w.outer_position(), w.outer_size(), w.scale_factor()) else { return false };
    let inset = pad * f;
    at.x >= p.x as f64 + inset
        && at.x <= (p.x + z.width as i32) as f64 - inset
        && at.y >= p.y as f64 + inset
        && at.y <= (p.y + z.height as i32) as f64 - inset
}

/// Hover is watched natively, not by the pages: a web view gets no mouse-over events while
/// Marsmelo is not the active app, which is nearly always the case for the pill. Resting on the
/// pill for 220 ms opens the bar above it; leaving a hover-opened bar, unused, for 500 ms folds it
/// back. After it folds, the pointer must leave the pill once before hovering opens it again
/// (otherwise the bar would flap open and shut under a resting pointer).
fn watch_pill_hover(app: AppHandle) {
    use std::time::Instant;
    std::thread::spawn(move || {
        let mut armed = true;
        let mut over_since: Option<Instant> = None;
        let mut away_since: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let Ok(at) = app.cursor_position() else { continue };
            if PILL_SHOWN.load(Ordering::SeqCst) {
                away_since = None;
                if !pointer_over(&app, "barpill", BAR_PILL_PAD, at) {
                    armed = true;
                    over_since = None;
                    continue;
                }
                if armed && over_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(220) {
                    armed = false;
                    over_since = None;
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || bar_expand(a, Some(true)));
                }
            } else if HOVER_OPEN.load(Ordering::SeqCst) {
                over_since = None;
                if pointer_over(&app, "bar", mm_core::pill::BAR_PAD, at) {
                    away_since = None;
                    continue;
                }
                if away_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(500) {
                    away_since = None;
                    armed = false;
                    HOVER_OPEN.store(false, Ordering::SeqCst);
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || bar_collapse(a));
                }
            } else {
                over_since = None;
                away_since = None;
            }
        }
    });
}

/// The person typed, clicked or spoke in a bar that hovering opened: it stays open now.
#[tauri::command]
fn bar_hover_used() {
    HOVER_OPEN.store(false, Ordering::SeqCst);
}

/// The pill was hovered or clicked: the bar opens right where the pill is, growing up out of it.
/// `hover` tells the bar it may fold back when the pointer leaves without using it.
#[tauri::command]
fn bar_expand(app: AppHandle, hover: Option<bool>) {
    let Some(w) = app.get_webview_window("bar") else { return };
    mm_core::desktop::track_front_app();
    let h = bar_height(&w);
    let (x, y, bottom) = bar_above_pill(bar_pill_origin(&app), h, primary_rect(&app).0);
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
    {
        let st = app.state::<AppState>();
        let mut b = st.bar.lock().unwrap();
        b.placed = Some((x, y));
        b.anchor_bottom = Some(bottom);
    }
    BAR_OPENS.fetch_add(1, Ordering::SeqCst);
    HOVER_OPEN.store(hover == Some(true), Ordering::SeqCst);
    // The bar's glass starts exactly where the pill is, then grows to its full size.
    glass::shape(&app, "bar", seed_shape(h), 0);
    glass::fade(&app, "bar", 1.0, 0);
    let _ = app.emit_to("bar", "bar-open", json!({"hover": hover.unwrap_or(false), "grow": true}));
    let _ = w.show();
    let _ = w.set_focus();
    hide_bar_pill(&app);
    glass::shape(&app, "bar", card_shape(h), GROW_MS);
}

/// The pointer left a bar that was only opened by hovering the pill: fold it back and give
/// the keyboard back to the app that had it.
#[tauri::command]
fn bar_collapse(app: AppHandle) {
    collapse_bar(&app);
    mm_core::desktop::give_focus_back();
}

/// The bar lost focus while open: tuck it into the pill instead of leaving it over the work.
fn collapse_bar(app: &AppHandle) {
    let Some(w) = app.get_webview_window("bar") else { return };
    if !w.is_visible().unwrap_or(false) {
        return;
    }
    let from_pill = app.state::<AppState>().bar.lock().unwrap().anchor_bottom.is_some();
    HOVER_OPEN.store(false, Ordering::SeqCst);
    let opens = BAR_OPENS.load(Ordering::SeqCst);
    let ms = if from_pill {
        // Back into the pill it came from.
        let _ = app.emit_to("bar", "bar-fold", ());
        glass::shape(app, "bar", seed_shape(bar_height(&w)), FOLD_MS);
        FOLD_MS
    } else {
        glass::fade(app, "bar", 0.0, 120);
        120
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(u64::from(ms))).await;
        if BAR_OPENS.load(Ordering::SeqCst) != opens {
            return;
        }
        app.state::<AppState>().bar.lock().unwrap().anchor_bottom = None;
        show_bar_pill(&app);
        let _ = w.hide();
        glass::fade(&app, "bar", 1.0, 0);
    });
}

/// The bar window is its card plus transparent padding all round, so the shadow
/// is never cut off by the window edge.
const BAR_W: f64 = mm_core::pill::BAR_CARD_W + 2.0 * mm_core::pill::BAR_PAD;
const BAR_KEY: &str = "bar_pos";

#[tauri::command]
fn bar_resize(app: AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window("bar") {
        let h = guard::finite(height, 72.0).clamp(64.0, 760.0);
        let grows_down = app.state::<AppState>().bar.lock().unwrap().anchor_bottom.is_none();
        let _ = w.set_size(tauri::LogicalSize::new(BAR_W, h));
        glass::shape(&app, "bar", card_shape(h), if grows_down { 220 } else { 0 });
        let st = app.state::<AppState>();
        let mut b = st.bar.lock().unwrap();
        // Opened from the pill: keep the bottom edge still so it grows upwards.
        if let (Some(bottom), Some(p)) = (b.anchor_bottom, logical_pos(&w)) {
            let _ = w.set_position(tauri::LogicalPosition::new(p.0, bottom - h));
            b.placed = Some((p.0, bottom - h));
        } else if let Some(p) = logical_pos(&w) {
            // Resizing can shift the origin; it is not the user dragging.
            b.placed = Some(p);
        }
    }
}

fn logical_pos(w: &tauri::WebviewWindow) -> Option<(f64, f64)> {
    let p = w.outer_position().ok()?;
    let sf = w.scale_factor().ok()?;
    let l = p.to_logical::<f64>(sf);
    Some((l.x, l.y))
}

/// The user moved the bar (a move we did not make ourselves): remember it.
fn note_bar_moved(window: &tauri::Window) {
    let Some(w) = window.app_handle().get_webview_window("bar") else { return };
    let Some(p) = logical_pos(&w) else { return };
    let st = window.app_handle().state::<AppState>();
    let mut b = st.bar.lock().unwrap();
    if b.placed.is_none_or(|q| (q.0 - p.0).abs() > 1.5 || (q.1 - p.1).abs() > 1.5) {
        b.dragged = Some(p);
        b.anchor_bottom = None;
    }
}

fn persist_bar_pos(app: &AppHandle) {
    let st = app.state::<AppState>();
    let dragged = st.bar.lock().unwrap().dragged.take();
    if let Some((x, y)) = dragged {
        let _ = st.rt.store.set_setting(BAR_KEY, &format!("{x:.0},{y:.0}"));
    }
}

fn saved_bar_pos(app: &AppHandle) -> Option<(f64, f64)> {
    let v = app.state::<AppState>().rt.store.get_setting(BAR_KEY).ok()??;
    let (x, y) = v.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Double-click on the grip: forget the remembered spot and go back to top-centre.
#[tauri::command]
fn bar_reset_pos(app: AppHandle) {
    let st = app.state::<AppState>();
    let _ = st.rt.store.set_setting(BAR_KEY, "");
    st.bar.lock().unwrap().dragged = None;
    place_bar(&app, false);
}

/// Monitors as logical rectangles (x, y, w, h).
fn monitor_rects(app: &AppHandle) -> Vec<mm_core::pill::Rect> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let sf = m.scale_factor();
            let p = m.position().to_logical::<f64>(sf);
            let s = m.size().to_logical::<f64>(sf);
            (p.x, p.y, s.width, s.height)
        })
        .collect()
}

/// Put the bar window where it belongs: the remembered spot (clamped onto a
/// visible monitor) or the default top-centre of the monitor with the pointer.
fn place_bar(app: &AppHandle, use_saved: bool) {
    let Some(w) = app.get_webview_window("bar") else { return };
    let mons = monitor_rects(app);
    let Some(&primary) = mons.first() else { return };
    let height = w.outer_size().ok().and_then(|s| w.scale_factor().ok().map(|f| s.to_logical::<f64>(f).height)).unwrap_or(72.0);
    let win = (BAR_W, height);
    let contains = |r: &mm_core::pill::Rect, x: f64, y: f64| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3;
    let pos = match use_saved.then(|| saved_bar_pos(app)).flatten() {
        Some((x, y)) => {
            // Which monitor holds the card's centre? If none (unplugged), use the pointer's.
            let (cx, cy) = (x + win.0 / 2.0, y + mm_core::pill::BAR_PAD + 20.0);
            let mon = mons.iter().find(|r| contains(r, cx, cy)).copied().unwrap_or_else(|| pointer_monitor(app, &mons, primary));
            mm_core::pill::clamp_bar_origin((x, y), win, mon)
        }
        None => mm_core::pill::default_bar_origin(pointer_monitor(app, &mons, primary), win.0),
    };
    let _ = w.set_position(tauri::LogicalPosition::new(pos.0, pos.1));
    app.state::<AppState>().bar.lock().unwrap().placed = Some(pos);
}

fn pointer_monitor(app: &AppHandle, mons: &[mm_core::pill::Rect], fallback: mm_core::pill::Rect) -> mm_core::pill::Rect {
    let Ok(c) = app.cursor_position() else { return fallback };
    mons.iter()
        .find(|r| {
            // cursor_position is physical; compare in logical via the monitor scale.
            let sf = app.available_monitors().ok().and_then(|ms| ms.into_iter().find(|m| {
                let p = m.position().to_logical::<f64>(m.scale_factor());
                (p.x - r.0).abs() < 0.5 && (p.y - r.1).abs() < 0.5
            })).map(|m| m.scale_factor()).unwrap_or(1.0);
            let (x, y) = (c.x / sf, c.y / sf);
            x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
        })
        .copied()
        .unwrap_or(fallback)
}

fn show_overlay(app: &AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window("overlay") {
        if on {
            let _ = w.show();
            let _ = w.set_ignore_cursor_events(true);
            draw::show_secondary(app, true);
        } else if !app.state::<AppState>().rt.is_running() && !draw::has_shapes() {
            // Drawings outlive the run that made them: stay up until the last one fades or is closed.
            let _ = w.hide();
            draw::show_secondary(app, false);
        }
    }
}

fn toggle_bar(app: &AppHandle) {
    app.state::<AppState>().speaker.stop();
    let Some(w) = app.get_webview_window("bar") else { return };
    if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
        hide_bar(app.clone());
    } else {
        show_bar(app);
    }
}

fn show_bar(app: &AppHandle) {
    let Some(w) = app.get_webview_window("bar") else { return };
    mm_core::desktop::track_front_app();
    // Already on screen (just refocusing): leave it where the user put it.
    if !w.is_visible().unwrap_or(false) {
        app.state::<AppState>().bar.lock().unwrap().anchor_bottom = None;
        place_bar(app, true);
    }
    hide_bar_pill(app);
    HOVER_OPEN.store(false, Ordering::SeqCst);
    BAR_OPENS.fetch_add(1, Ordering::SeqCst);
    glass::shape(app, "bar", card_shape(bar_height(&w)), 0);
    if !w.is_visible().unwrap_or(false) {
        glass::fade(app, "bar", 0.0, 0);
    }
    let _ = w.show();
    let _ = w.set_focus();
    glass::fade(app, "bar", 1.0, 110);
    let _ = app.emit_to("bar", "bar-open", json!({"hover": false}));
}

fn build_windows(app: &AppHandle) -> tauri::Result<()> {
    app.manage(island::IslandState::default());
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
        .accept_first_mouse(true)
        .position(0.0, 0.0)
        // One pixel short of the screen on Windows, so it is never taken for a full-screen app
        // (which would hide the taskbar and pause games).
        .inner_size(w, if cfg!(windows) { h - 1.0 } else { h })
        .visible(false)
        .build()
        .map(|w| {
            let _ = w.set_ignore_cursor_events(true);
        })?;

    // The countdown pill's buttons (Cancel, Now). The overlay ignores the mouse, so
    // the only clickable bit is this tiny window, shown only while a confirm waits.
    WebviewWindowBuilder::new(app, "pillctl", WebviewUrl::App("pillctl.html".into()))
        .title("Marsmelo countdown")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .accept_first_mouse(true)
        .inner_size(PILL_CTL.0 + 2.0 * PILL_PAD.0, PILL_CTL.1 + PILL_PAD.1 + PILL_PAD.2)
        .visible(false)
        .build()?;

    // The collapsed bar: a small always-on-top pill at the bottom right; a click reopens the bar.
    WebviewWindowBuilder::new(app, "barpill", WebviewUrl::App("barpill.html".into()))
        .title("Marsmelo")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .accept_first_mouse(true)
        .inner_size(BAR_PILL.0, BAR_PILL.1)
        .visible(false)
        .build()?;
    // Real macOS glass behind the capsule, light like the Island's, active even when not focused.
    glass::attach(app, "barpill", pill_shape(), PILL_H / 2.0, false);

    // The call-mode pill: a tiny always-on-top capsule shown while a call is minimised.
    // Never focused (it must not steal focus from the app being used); padded so its shadow is not clipped.
    WebviewWindowBuilder::new(app, "callpill", WebviewUrl::App("callpill.html".into()))
        .title("Marsmelo call")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .accept_first_mouse(true)
        .inner_size(call::PILL.0, call::PILL.1)
        .visible(false)
        .build()?;

    // The Island: a glass capsule under the menu bar, inside a see-through window that never changes
    // size. It can never take the keyboard from the app being used.
    WebviewWindowBuilder::new(app, "island", WebviewUrl::App("island.html".into()))
        .title("Marsmelo Island")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .accept_first_mouse(true)
        .inner_size(mm_core::island::STAGE.0, mm_core::island::STAGE.1)
        .visible(false)
        .build()?;
    let r = mm_core::island::CAPSULE_H;
    glass::attach(app, "island", glass::Shape { x: (mm_core::island::STAGE.0 - r) / 2.0, y: mm_core::island::STAGE_TOP, w: r, h: r }, r / 2.0, false);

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
        .maximizable(false)
        .minimizable(false)
        .inner_size(BAR_W, 72.0 + 2.0 * mm_core::pill::BAR_PAD)
        .visible(false)
        .build()?;
    glass::attach(app, "bar", card_shape(72.0 + 2.0 * mm_core::pill::BAR_PAD), CARD_RADIUS, false);
    glass::dress(app, &app.state::<AppState>().rt.settings());
    Ok(())
}

/// The main display in points (the space the agent's coordinates use).
fn mm_capture_size() -> (f64, f64) {
    mm_core::desktop::main_display_size().unwrap_or((1512.0, 982.0))
}

/// Windows: switch "Start with Windows" on or off.
#[cfg(windows)]
fn toggle_login(app: &AppHandle) {
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if al.is_enabled().unwrap_or(false) {
        let _ = al.disable();
    } else {
        let _ = al.enable();
    }
}

fn main() {
    // A crash message never carries a key.
    mm_sys::redact::install_panic_hook();
    let data = std::env::var("MARSMELO_DATA").map(Into::into).unwrap_or_else(|_| default_data_dir());
    if let Err(e) = reset::before_store(&data) {
        reset::report_startup_error(e);
        return;
    }
    let Some(only) = mm_sys::only_copy::claim(&data, mm_sys::only_copy::PATIENCE) else {
        return; // already open: that one now shows its window
    };
    let rt = match Runtime::open(&data) {
        Ok(rt) => rt,
        Err(e) => return reset::report_open_error(&data, &e),
    };

    let builder = tauri::Builder::default();
    // Windows: lets the tray menu start Marsmelo at sign-in (a registry Run entry).
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None));
    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if reset::in_progress() {
                        return;
                    }
                    let cfg = app.state::<AppState>().rt.settings();
                    let ptt = parse_shortcut(&cfg.push_to_talk_hotkey);
                    let call = parse_shortcut(&cfg.call_hotkey);
                    if call.is_some() && call.as_ref() == Some(shortcut) && call != parse_shortcut(&cfg.hotkey) {
                        if event.state() == ShortcutState::Pressed {
                            let _ = call::toggle(app);
                        }
                    } else if ptt.is_some() && ptt.as_ref() == Some(shortcut) && ptt != parse_shortcut(&cfg.hotkey) {
                        on_ptt(app, event.state());
                    } else if event.state() == ShortcutState::Pressed {
                        toggle_bar(app);
                    }
                })
                .build(),
        )
        .manage(AppState {
            rt: rt.clone(),
            background_tasks: Default::default(),
            voice: VoiceState::default(),
            call: Default::default(),
            live: Default::default(),
            speaker: Default::default(),
            by_voice: AtomicBool::new(false),
            question: AtomicBool::new(false),
            cursor: Mutex::new((0.0, 0.0)),
            bar: Mutex::new(BarPos::default()),
            remote: std::sync::OnceLock::new(),
            telegram: std::sync::OnceLock::new(),
        })
        .manage(updates::TrayItem::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            build_windows(&handle)?;
            {
                let app = handle.clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_millis(300));
                    if only.asked_to_show() {
                        let a = app.clone();
                        let _ = app.run_on_main_thread(move || show_main(a));
                    }
                });
            }
            bots::listen(&handle);
            // Notice new apps, now and every hour: nothing is opened, only the list of installed apps is read.
            {
                let app = handle.clone();
                tauri::async_runtime::spawn(async move {
                    app.state::<AppState>().rt.refresh_notes(false).await;
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    let mut hour = 0u32;
                    loop {
                        let new = app.state::<AppState>().rt.note_installed_apps().await;
                        let _ = app.emit("apps-known", &new);
                        if hour.is_multiple_of(24) {
                            app.state::<AppState>().rt.refresh_notes(true).await;
                        }
                        hour = hour.wrapping_add(1);
                        tokio::time::sleep(Duration::from_secs(3600)).await;
                    }
                });
            }
            watch_pill_hover(handle.clone());
            watch_esc_esc(handle.clone());
            reconcile_shortcuts(&handle, &rt.settings());

            // Menu bar icon (the system tray on Windows).
            let open = MenuItem::with_id(app, "open", "Open Marsmelo", true, None::<&str>)?;
            let bar = MenuItem::with_id(app, "bar", "New task…", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop current task", true, None::<&str>)?;
            let upd = MenuItem::with_id(app, "update", "Check for updates…", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Marsmelo", true, None::<&str>)?;
            let cur = rt.settings().mode;
            let bg_item = CheckMenuItem::with_id(app, "mode-background", "Background mode", true, cur == mm_core::Mode::Background, None::<&str>)?;
            let vis_item = CheckMenuItem::with_id(app, "mode-visual", "Visual mode", true, cur == mm_core::Mode::Visual, None::<&str>)?;
            let away_item = CheckMenuItem::with_id(app, "away", "Away mode", true, rt.settings().away, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&open, &bar, &stop, &upd, &sep, &bg_item, &vis_item, &away_item, &sep, &quit])?;
            #[cfg(windows)]
            {
                use tauri_plugin_autostart::ManagerExt;
                let on = app.autolaunch().is_enabled().unwrap_or(false);
                let login = CheckMenuItem::with_id(app, "login", "Start with Windows", true, on, None::<&str>)?;
                menu.insert(&login, 9)?;
            }
            *app.state::<updates::TrayItem>().0.lock().unwrap() = Some(upd);
            call::watch_wake(&handle);
            // Keep the checkmarks in step with the mode, whoever changed it.
            {
                let (b, v, a, app2) = (bg_item.clone(), vis_item.clone(), away_item.clone(), handle.clone());
                handle.listen("settings", move |e| {
                    if let Ok(s) = serde_json::from_str::<Settings>(e.payload()) {
                        glass::dress(&app2, &s);
                        let _ = a.set_checked(s.away);
                        let _ = b.set_checked(s.mode == mm_core::Mode::Background);
                        let _ = v.set_checked(s.mode == mm_core::Mode::Visual);
                    }
                });
            }
            #[cfg(target_os = "macos")]
            app_menu(&handle)?;
            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            TrayIconBuilder::with_id("tray")
                .icon_templated(icon)
                .menu(&menu)
                .tooltip("Marsmelo")
                .on_menu_event(|app, e| match e.id.as_ref() {
                    _ if reset::in_progress() => (),
                    "open" => show_main(app.clone()),
                    "bar" => toggle_bar(app),
                    "stop" => {
                        stop_everything(app);
                    }
                    "mode-background" | "mode-visual" => {
                        let name = e.id.as_ref().trim_start_matches("mode-").to_string();
                        let st = app.state::<AppState>();
                        let _ = set_mode(st, app.clone(), name);
                    }
                    "away" => {
                        let st = app.state::<AppState>();
                        let on = !st.rt.settings().away;
                        let _ = timeline::set_away(st, app.clone(), on);
                    }
                    "update" => updates::on_tray(app),
                    #[cfg(windows)]
                    "login" => toggle_login(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            updates::start(&handle, rt.clone());

            // Remember which app the person was using (Marsmelo acts there).
            std::thread::spawn(|| loop {
                mm_core::desktop::track_front_app();
                std::thread::sleep(Duration::from_millis(400));
            });

            // Phone link (off unless switched on in Settings).
            let remote = Arc::new(mm_remote::RemoteService::new(rt.clone(), emitter(&handle, false), Arc::new(mm_remote::KeychainStore)));
            let _ = app.state::<AppState>().remote.set(remote.clone());
            remote.submit(&rt.settings());
            let remote_task = tauri::async_runtime::spawn(remote.run_worker());

            // Telegram bridge (off unless switched on in Settings).
            let telegram = mm_telegram::TelegramService::new(rt.clone(), emitter(&handle, false));
            let _ = app.state::<AppState>().telegram.set(telegram.clone());
            let telegram_task = tauri::async_runtime::spawn(async move { telegram.apply() });

            // Connectors and the schedule ticker.
            // Watches run in the background; their events go through the same emitter as a run's.
            rt.set_watch_emit(emitter(&handle, false));
            // `marsmelo mcp` (started by a coding agent) asks for confirmations and draws highlights here.
            let link_task = {
                let (rt_link, emit_link) = (rt.clone(), emitter(&handle, false));
                let sock = mm_core::applink::socket_path(&rt.data_dir);
                tauri::async_runtime::spawn(async move {
                    let _ = mm_core::applink::serve(rt_link, emit_link, sock).await;
                })
            };
            let rt2 = rt.clone();
            let h2 = handle.clone();
            let schedule_task = tauri::async_runtime::spawn(async move {
                rt2.sync_connectors().await;
                loop {
                    let emit = emitter(&h2, true);
                    let _ = rt2.tick_schedules(emit.clone()).await;
                    let _ = rt2.maybe_dream(emit, mm_core::dream::IDLE_SECS, mm_core::dream::EVERY_SECS).await;
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
            });
            app.state::<AppState>().background_tasks.lock().unwrap().extend([remote_task, telegram_task, link_task, schedule_task]);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "bar" {
                match event {
                    tauri::WindowEvent::Moved(_) => note_bar_moved(window),
                    tauri::WindowEvent::Focused(false) => {
                        persist_bar_pos(window.app_handle());
                        collapse_bar(window.app_handle());
                    }
                    _ => {}
                }
            }
            // Closing the main window keeps Marsmelo in the menu bar.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
        })
        .invoke_handler(reset::guard(tauri::generate_handler![
            bar_expand,
            draw::draw_hits,
            timeline::timeline_runs,
            timeline::timeline_detail,
            timeline::timeline_export,
            timeline::timeline_undo,
            timeline::questions,
            timeline::question_resolve,
            timeline::away_status,
            timeline::set_away,
            timeline::automation_status,
            app_state,
            save_settings,
            save_settings_confirmed,
            set_mode,
            remote_status,
            remote_reset_pairing,
            set_api_key,
            test_key,
            list_models,
            connect_detect,
            connect_speed,
            connect_save,
            local_scan,
            local_use,
            local_fit,
            open_ollama_page,
            local_pull,
            known_apps,
            forget_app,
            island::open_page,
            stt_find,
            stt_test,
            request_permissions,
            automation_permissions,
            reset_permissions,
            open_privacy,
            reveal_app,
            open_openrouter_keys,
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
            cancel_sign_in,
            open_plugin_page,
            reveal_data_dir,
            usage,
            runs,
            instant_info,
            instant_save,
            instant_dismiss,
            instant_delete,
            show_main,
            hide_bar,
            bar_reset_pos,
            bar_collapse,
            bar_hover_used,
            bar_thread,
            active_chat,
            new_conversation,
            glass::bar_glass,
            bar_resize,
            voice_start,
            voice_stop,
            voice_cancel,
            voice_permissions,
            call_start,
            call_stop,
            call_toggle,
            live::live_start,
            live::live_stop,
            live::live_mute,
            live::live_state,
            live::live_support,
            live::live_interrupt,
            call_mute,
            call_state,
            call_requeue,
            call_minimize,
            call_expand,
            call_pill_saved,
            call_pill_reset,
            island::island_hide,
            island::island_shape,
            island::copy_text,
            island::island_saved,
            island::island_reset,
            island::set_action_speed,
            island::follow_up,
            speak_stop,
            speak_test,
            voices,
            trust::rules_list,
            trust::rules_set,
            trust::rules_delete,
            trust::rules_reset,
            trust::installed_apps,
            trust::privacy_report,
            trust::privacy_clear,
            trust::reset_memory,
            reset::reset_everything,
            trust::budget_status,
            trust::budget_continue,
            watch::watch_start,
            watch::watch_stop,
            watch::watch_list,
            bots::bots_list,
            bots::bot_start,
            bots::bot_stop,
            bots::bot_answer,
            bots::bot_clear,
            watch::watch_apps,
            updates::update_status,
            updates::update_skip,
            updates::update_launched,
            updates::update_apply,
        ]))
        .build(tauri::generate_context!())
        .expect("error while building Marsmelo")
        .run(|app, event| {
            match event {
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => show_main(app.clone()),
                tauri::RunEvent::Exit => {
                    mm_sys::close_confirms();
                    voice_kill(app);
                    call::end(app, "quit");
                    live::end(app);
                    app.state::<AppState>().speaker.stop();
                    app.state::<AppState>().rt.cut_off_active_run();
                }
                _ => {}
            }
        });
}
