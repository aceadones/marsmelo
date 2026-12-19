//! The Island: a small always-on-top glass capsule under the menu bar that shows what
//! Marsmelo is doing (orb, state word, task title, Stop, the countdown with Cancel / Now).
//!
//! Everything that decides things (speed dial, title, follow-up routing, where the capsule
//! may sit) is pure and lives in `mm_core::island`; this file wires it to the window, the
//! run and the settings. The page (island.html / island.js) listens to the same "mm", "call"
//! and "settings" events as every other window and only calls back for: resize, save the
//! dragged position, reset it, hide itself.
//!
//! The window never takes focus: it is only ever `show()`n, never `set_focus()`ed.

use super::{AppState, R, aerr, monitor_rects, pointer_monitor, spawn_run};
use mm_core::events::{Control, Event, RunStatus};
use mm_core::island::{self, FollowUp, FollowUpQueue, Speed};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const KEY: &str = "island_pos";
/// Starting size of the window (points): a capsule plus its padding. The page resizes it.
pub const SIZE: (f64, f64) = (420.0 + 2.0 * island::ISLAND_PAD, island::ISLAND_CARD_H + 2.0 * island::ISLAND_PAD);

#[derive(Default)]
pub struct IslandState {
    queue: Mutex<FollowUpQueue>,
    /// Marsmelo asked a question and waits for the answer.
    awaiting: AtomicBool,
    /// Where the window's left edge was last put by code (a move that differs was the person dragging).
    placed_x: Mutex<Option<f64>>,
}

fn legacy(app: &AppHandle) -> bool {
    app.state::<AppState>().rt.settings().legacy_pills
}

fn window_size(w: &tauri::WebviewWindow) -> (f64, f64) {
    let sf = w.scale_factor().unwrap_or(1.0);
    w.outer_size().map(|s| s.to_logical::<f64>(sf)).map(|s| (s.width, s.height)).unwrap_or(SIZE)
}

fn window_x(w: &tauri::WebviewWindow) -> Option<f64> {
    crate::logical_pos(w).map(|p| p.0)
}

fn saved_x(app: &AppHandle) -> Option<f64> {
    let v = app.state::<AppState>().rt.store.get_setting(KEY).ok()??;
    island::parse_island_pos(&v)
}

/// The monitor the capsule belongs on: the one under its centre, else the one with the pointer.
fn monitor_for(app: &AppHandle, centre_x: f64) -> island::Rect {
    let mons = monitor_rects(app);
    let primary = mons.first().copied().unwrap_or((0.0, 0.0, 1512.0, 982.0));
    mons.iter().find(|r| centre_x >= r.0 && centre_x < r.0 + r.2).copied().unwrap_or_else(|| pointer_monitor(app, &mons, primary))
}

/// Put the window at its spot: the remembered x (clamped on a monitor) or top-centre.
fn place(app: &AppHandle, use_saved: bool) {
    let Some(w) = app.get_webview_window("island") else { return };
    let win = window_size(&w);
    let mons = monitor_rects(app);
    let primary = mons.first().copied().unwrap_or((0.0, 0.0, 1512.0, 982.0));
    let (x, mon) = match use_saved.then(|| saved_x(app)).flatten() {
        Some(x) => {
            let mon = monitor_for(app, x + win.0 / 2.0);
            (island::clamp_island_x(x, win.0, mon), mon)
        }
        None => {
            let mon = pointer_monitor(app, &mons, primary);
            (island::default_island_x(mon, win.0), mon)
        }
    };
    let _ = w.set_position(tauri::LogicalPosition::new(x, island::island_y(mon)));
    *app.state::<IslandState>().placed_x.lock().unwrap() = Some(x);
}

/// Show the capsule (never focuses). Does nothing while the old pills are switched on.
pub fn show(app: &AppHandle) {
    if legacy(app) {
        return;
    }
    let Some(w) = app.get_webview_window("island") else { return };
    if !w.is_visible().unwrap_or(false) {
        place(app, true);
    }
    let _ = w.show();
}

fn busy(app: &AppHandle) -> bool {
    let st = app.state::<AppState>();
    st.rt.is_running() || st.call.active()
}

/// The page is done fading out: put the window away (unless something started meanwhile).
#[tauri::command]
pub fn island_hide(app: AppHandle) {
    if busy(&app) {
        return;
    }
    if let Some(w) = app.get_webview_window("island") {
        let _ = w.hide();
    }
}

/// The page's size changed: keep the window the size of its content, growing around the centre.
#[tauri::command]
pub fn island_resize(app: AppHandle, width: f64, height: f64) {
    let Some(w) = app.get_webview_window("island") else { return };
    let (ow, _) = window_size(&w);
    let (width, height) = (crate::guard::finite(width, 320.0), crate::guard::finite(height, 120.0));
    let (nw, nh) = (width.clamp(160.0, 900.0), height.clamp(island::ISLAND_CARD_H + 2.0 * island::ISLAND_PAD, 400.0));
    let Some(x) = window_x(&w) else { return };
    let mon = monitor_for(&app, x + ow / 2.0);
    let nx = island::resize_island_x(x, ow, nw, mon);
    let _ = w.set_size(tauri::LogicalSize::new(nw, nh));
    let _ = w.set_position(tauri::LogicalPosition::new(nx, island::island_y(mon)));
    *app.state::<IslandState>().placed_x.lock().unwrap() = Some(nx);
}

/// After a drag: keep it along the top, snap into a corner when dropped near one, remember the x.
#[tauri::command]
pub fn island_saved(app: AppHandle) {
    let Some(w) = app.get_webview_window("island") else { return };
    let win = window_size(&w);
    let Some(x) = window_x(&w) else { return };
    let mon = monitor_for(&app, x + win.0 / 2.0);
    let nx = island::snap_island_x(x, win.0, mon);
    let _ = w.set_position(tauri::LogicalPosition::new(nx, island::island_y(mon)));
    *app.state::<IslandState>().placed_x.lock().unwrap() = Some(nx);
    let _ = app.state::<AppState>().rt.store.set_setting(KEY, &format!("{nx:.0}"));
}

/// Double-click on the grip: forget the spot and go back to top-centre.
#[tauri::command]
pub fn island_reset(app: AppHandle) {
    let _ = app.state::<AppState>().rt.store.set_setting(KEY, "");
    place(&app, false);
}

/// Cycle or set the speed dial (the chip on the Island, the bar, commands).
#[tauri::command]
pub fn set_action_speed(st: State<'_, AppState>, app: AppHandle, speed: Option<String>) -> R<Value> {
    let mut s = st.rt.settings();
    let next = match speed.as_deref().and_then(Speed::parse) {
        Some(sp) => sp,
        None => s.action_speed.cycle(),
    };
    s.set_action_speed(next);
    st.rt.save_settings(&s).map_err(aerr)?;
    let _ = app.emit("settings", &s);
    Ok(json!({"speed": next.as_str(), "label": next.label(), "confirm_seconds": s.confirm_seconds}))
}

/// A line typed (or spoken) in the bar while a run is going. Returns what was done with it:
/// `{kind: idle|steer|answer|queued|stop|ignored, queued}`. `idle` means nothing is running,
/// so the caller starts a normal task instead.
#[tauri::command]
pub fn follow_up(st: State<'_, AppState>, ist: State<'_, IslandState>, app: AppHandle, text: String) -> Value {
    // On a live call, typed words go straight to the live model.
    if st.live.text(text.clone()) {
        return json!({"kind": "steer", "queued": 0});
    }
    if !st.rt.is_running() {
        return json!({"kind": "idle", "queued": ist.queue.lock().unwrap().len()});
    }
    let awaiting = ist.awaiting.load(Ordering::SeqCst);
    let decision = ist.queue.lock().unwrap().accept(&text, awaiting);
    let (kind, queued) = match decision {
        FollowUp::Steer(t) => {
            st.rt.control(Control::Steer { text: t });
            ("steer", None)
        }
        FollowUp::Answer(t) => {
            ist.awaiting.store(false, Ordering::SeqCst);
            st.rt.control(Control::Answer { text: t });
            ("answer", None)
        }
        FollowUp::Stop => {
            st.speaker.stop();
            ist.queue.lock().unwrap().clear();
            st.rt.control(Control::Stop);
            ("stop", Some(0))
        }
        FollowUp::Queued(_) => ("queued", Some(ist.queue.lock().unwrap().len())),
        FollowUp::Ignore => ("ignored", None),
    };
    let n = queued.unwrap_or_else(|| ist.queue.lock().unwrap().len());
    let _ = app.emit("island", json!({"type": "queued", "count": n}));
    json!({"kind": kind, "queued": n})
}

/// Called from the run emitter for every event: show the capsule, track questions, and
/// start the next typed request when a run ends.
pub fn on_event(app: &AppHandle, e: &Event) {
    let Some(ist) = app.try_state::<IslandState>() else { return };
    match e {
        Event::RunStarted { .. } | Event::Confirm { .. } => {
            ist.awaiting.store(false, Ordering::SeqCst);
            show(app);
        }
        Event::AskUser { .. } => {
            ist.awaiting.store(true, Ordering::SeqCst);
            show(app);
        }
        // A watch keeps the capsule up while it waits, and shows what it found.
        Event::WatchStarted { .. } | Event::WatchFired { .. } => show(app),
        Event::Speed { .. } | Event::SettingsChanged => {
            let s = app.state::<AppState>().rt.settings();
            let _ = app.emit("settings", &s);
        }
        Event::Finished { status, .. } => {
            ist.awaiting.store(false, Ordering::SeqCst);
            if *status == RunStatus::Stopped {
                ist.queue.lock().unwrap().clear();
                let _ = app.emit("island", json!({"type": "queued", "count": 0}));
            } else {
                let app2 = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    start_next(&app2);
                });
            }
        }
        _ => {}
    }
}

/// Run the next waiting typed request, if nothing is running.
fn start_next(app: &AppHandle) {
    let st = app.state::<AppState>();
    let ist = app.state::<IslandState>();
    let Some(text) = ist.queue.lock().unwrap().next(st.rt.is_running()) else { return };
    let rt = st.rt.clone();
    let back = |t: String| ist.queue.lock().unwrap().put_back(t);
    let slot = match rt.try_reserve() {
        Ok(s) => s,
        Err(_) => return back(text),
    };
    let Ok(chat_id) = rt.resolve_chat(None, &text) else { return back(text) };
    st.speaker.stop();
    st.by_voice.store(false, Ordering::SeqCst);
    let n = ist.queue.lock().unwrap().len();
    let _ = app.emit("island", json!({"type": "queued", "count": n}));
    spawn_run(app.clone(), rt, slot, text, Some(chat_id), None);
}

/// A call started or ended: the Island stays up while a call is on.
pub fn call_ui(app: &AppHandle, active: bool) {
    if active {
        show(app);
    }
}

/// Push-to-talk started listening.
pub fn listening(app: &AppHandle, on: bool) {
    if on {
        show(app);
    }
    let _ = app.emit_to("island", "pill-listen", on);
}
