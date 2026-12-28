//! The Island: a capsule of glass under the menu bar that shows what MarsMelo is doing, and opens into
//! a card for answers and questions.
//!
//! Everything that decides things (speed dial, title, follow-up routing, where the capsule may sit) is
//! pure and lives in `mm_core::island`; this file wires it to the window, the run and the settings. The
//! page (island.html / island.js) says how big the capsule is; `glass.rs` moves the glass there.
//!
//! The window is a fixed, see-through stage. It lets the mouse through everywhere except over the capsule,
//! and it never takes focus: it is only ever `show()`n, never `set_focus()`ed.

use super::{AppState, R, aerr, glass, monitor_rects, pointer_monitor, spawn_run};
use mm_core::events::{Control, Event, RunStatus};
use mm_core::island::{self, FollowUp, FollowUpQueue, Speed};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/// The remembered centre of the capsule's stage.
const KEY: &str = "island_centre";

#[derive(Default)]
pub struct IslandState {
    queue: Mutex<FollowUpQueue>,
    /// Marsmelo asked a question and waits for the answer.
    awaiting: AtomicBool,
    /// The capsule inside the window, as the page last put it.
    shape: Mutex<Option<glass::Shape>>,
    /// Counts showings, so a late "hide" cannot put away a capsule that is back.
    showing: AtomicU64,
    /// The pointer is being watched.
    watching: AtomicBool,
}

fn legacy(app: &AppHandle) -> bool {
    app.state::<AppState>().rt.settings().legacy_pills
}

fn saved_centre(app: &AppHandle) -> Option<f64> {
    let v = app.state::<AppState>().rt.store.get_setting(KEY).ok()??;
    island::parse_island_pos(&v)
}

/// The monitor that holds `cx`, else the one with the pointer.
fn monitor_for(app: &AppHandle, cx: Option<f64>) -> island::Rect {
    let mons = monitor_rects(app);
    let primary = mons.first().copied().unwrap_or((0.0, 0.0, 1512.0, 982.0));
    cx.and_then(|cx| mons.iter().find(|r| cx >= r.0 && cx < r.0 + r.2).copied()).unwrap_or_else(|| pointer_monitor(app, &mons, primary))
}

/// Where the menu bar of that monitor ends.
fn menu_bottom(app: &AppHandle, m: island::Rect) -> f64 {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .find(|x| (x.position().to_logical::<f64>(x.scale_factor()).x - m.0).abs() < 1.0)
        .map_or(m.1, |x| x.work_area().position.to_logical::<f64>(x.scale_factor()).y)
}

/// Put the stage at the remembered spot, or top centre.
fn place(app: &AppHandle, centre: Option<f64>) {
    let Some(w) = app.get_webview_window("island") else { return };
    let mon = monitor_for(app, centre);
    let cx = island::clamp_centre(centre.unwrap_or(mon.0 + mon.2 / 2.0), mon);
    let _ = w.set_position(tauri::LogicalPosition::new(cx - island::STAGE.0 / 2.0, island::island_y(mon, menu_bottom(app, mon))));
    let (min, max) = island::room(cx, mon);
    let _ = app.emit_to("island", "island", json!({"type": "room", "min": min, "max": max}));
}

/// Show the capsule (never focuses). Does nothing while the old pills are switched on.
pub fn show(app: &AppHandle) {
    if legacy(app) {
        return;
    }
    let Some(w) = app.get_webview_window("island") else { return };
    app.state::<IslandState>().showing.fetch_add(1, Ordering::SeqCst);
    if !w.is_visible().unwrap_or(false) {
        place(app, saved_centre(app));
        glass::fade(app, "island", 0.0, 0);
        let _ = w.set_ignore_cursor_events(true);
        let _ = w.show();
    }
    glass::fade(app, "island", 1.0, 160);
    watch_pointer(app);
}

fn busy(app: &AppHandle) -> bool {
    let st = app.state::<AppState>();
    st.rt.is_running() || st.call.active()
}

/// The page has nothing to show: fade out and put the window away (unless something started meanwhile).
#[tauri::command]
pub fn island_hide(app: AppHandle) {
    if busy(&app) {
        return;
    }
    let at = app.state::<IslandState>().showing.load(Ordering::SeqCst);
    glass::fade(&app, "island", 0.0, 200);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(230)).await;
        if app.state::<IslandState>().showing.load(Ordering::SeqCst) == at
            && let Some(w) = app.get_webview_window("island")
        {
            let _ = w.hide();
        }
    });
}

/// The page put the capsule here: move the glass with it, in the same time.
#[tauri::command]
pub fn island_shape(app: AppHandle, x: f64, y: f64, w: f64, h: f64, ms: u32) {
    let fit = |v: f64, max: f64| crate::guard::finite(v, 0.0).clamp(0.0, max);
    let to = glass::Shape { x: fit(x, island::STAGE.0), y: fit(y, island::STAGE.1), w: fit(w, island::STAGE.0), h: fit(h, island::STAGE.1) };
    *app.state::<IslandState>().shape.lock().unwrap() = Some(to);
    glass::shape(&app, "island", to, ms.min(1000));
}

fn over(app: &AppHandle) -> bool {
    let Some(s) = *app.state::<IslandState>().shape.lock().unwrap() else { return false };
    let (Some(w), Some(p)) = (app.get_webview_window("island"), crate::draw::pointer(app)) else { return false };
    let Some((wx, wy)) = crate::logical_pos(&w) else { return false };
    let (x, y) = (p.0 - wx, p.1 - wy);
    x >= s.x - 3.0 && x <= s.x + s.w + 3.0 && y >= s.y - 3.0 && y <= s.y + s.h + 3.0
}

/// While the capsule is on screen, look where the pointer is 30 times a second: the window takes the mouse
/// only over the capsule, and the page is told about hovering (it gets no hover events itself while another
/// app is in front).
fn watch_pointer(app: &AppHandle) {
    if app.state::<IslandState>().watching.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let (mut on, mut left_at) = (false, None::<Instant>);
        loop {
            std::thread::sleep(Duration::from_millis(33));
            let visible = app.get_webview_window("island").is_some_and(|w| w.is_visible().unwrap_or(false));
            let now = visible && over(&app);
            if now != on {
                // Leaving counts after a moment, so brushing the edge does not make it flap.
                if !now && visible && left_at.get_or_insert_with(Instant::now).elapsed() < Duration::from_millis(260) {
                    continue;
                }
                on = now;
                if let Some(w) = app.get_webview_window("island") {
                    let _ = w.set_ignore_cursor_events(!on);
                }
                let _ = app.emit_to("island", "island", json!({"type": "hover", "on": on}));
            }
            left_at = None;
            if !visible {
                app.state::<IslandState>().watching.store(false, Ordering::SeqCst);
                return;
            }
        }
    });
}

/// After a drag: back up to the top edge, against a side when dropped near one, and remembered.
#[tauri::command]
pub fn island_saved(app: AppHandle) {
    let Some(w) = app.get_webview_window("island") else { return };
    let (Some((x, _)), Some(s)) = (crate::logical_pos(&w), *app.state::<IslandState>().shape.lock().unwrap()) else { return };
    let cx = x + s.x + s.w / 2.0;
    let to = island::drop_centre(cx, s.w, monitor_for(&app, Some(cx)));
    place(&app, Some(to));
    let _ = app.state::<AppState>().rt.store.set_setting(KEY, &format!("{to:.0}"));
}

/// Double-click on the logo: forget the spot and go back to top centre.
#[tauri::command]
pub fn island_reset(app: AppHandle) {
    let _ = app.state::<AppState>().rt.store.set_setting(KEY, "");
    place(&app, None);
}

/// Copy an answer from the card.
#[tauri::command]
pub fn copy_text(text: String) -> R<()> {
    let text: String = text.chars().take(20_000).collect();
    mm_sys::clipboard::copy(&text).map_err(|e| e.to_string())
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

/// "Type an answer" in the Island: the place where typing happens. The bar for the person's own task, the
/// Bots page for a bot.
#[tauri::command]
pub fn open_page(app: AppHandle, page: String) {
    if page == "bar" {
        return crate::show_bar(&app);
    }
    crate::show_main(app.clone());
    let _ = app.emit_to("main", "menu-nav", json!({"page": page}));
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
    // "in the background, check my mail": a bot starts now, and the task in progress goes on.
    if !awaiting && crate::bots::take(&app, &text) {
        return json!({"kind": "bot", "queued": ist.queue.lock().unwrap().len()});
    }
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
        Event::RunStarted { task, .. } => {
            ist.awaiting.store(false, Ordering::SeqCst);
            let _ = app.emit_to("island", "island", json!({"type": "question", "on": mm_core::speech::is_question(task)}));
            show(app);
        }
        // Answers and failures are read here, so the capsule must be up for them.
        Event::Confirm { .. } | Event::Say { .. } => show(app),
        Event::AskUser { .. } => {
            ist.awaiting.store(true, Ordering::SeqCst);
            show(app);
        }
        Event::OpenPage { page } => {
            crate::show_main(app.clone());
            let _ = app.emit_to("main", "menu-nav", json!({"page": page}));
        }
        // A watch keeps the capsule up while it waits, and shows what it found.
        Event::WatchStarted { .. } | Event::WatchFired { .. } => show(app),
        Event::Speed { .. } | Event::SettingsChanged => {
            let s = app.state::<AppState>().rt.settings();
            let _ = app.emit("settings", &s);
        }
        Event::Finished { status, .. } => {
            show(app);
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
