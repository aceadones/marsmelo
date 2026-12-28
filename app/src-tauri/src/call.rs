//! Call mode: continuous listening through the `marsmelo-listen --continuous` sidecar.
//!
//! The sidecar prints partial transcripts, segments and levels (protocol: voice/…/main.swift).
//! Everything that decides things (end of utterance, what it means, the queue, the mute and
//! pill state) is pure and lives in `mm_core::call`; this file only wires it to processes,
//! windows and the run. Events for the UI go out as "call" events:
//!   ui          {active, minimized, muted}
//!   state       {state: starting|listening|muted|restarting|unavailable, detail?}
//!   level       {rms}
//!   transcript  {text}            live words of the utterance being spoken
//!   utterance   {text, action}    a finished one: send|queue|steer|answer|stop|ignored
//!   queued      {count}
//!   status      {status, queued}  Listening | Hearing you | Working | Speaking | Muted
//!   send        {text}            to the main window: start this task in the active chat
//!   error       {message, code?, fatal}
//!   ended       {reason}

use super::{AppState, R, err, sidecar_path};
use mm_core::call::{is_echo, CONTINUE_MS, CallQueue, CallUi, Endpointer, Intent, UiAction, classify_follow, status_label};
use mm_core::events::Control;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Listener, Manager, State};

/// The floating pill window (points): a 292x40 capsule inside 14 points of transparent padding
/// so its shadow is never clipped.
pub const PILL: (f64, f64) = (320.0, 68.0);
const PILL_MARGIN: (f64, f64) = (20.0, 84.0);

/// The early-start driver (partial transcripts begin safe steps before the sentence ends).
/// Shared by call mode and push-to-talk; made on first use.
pub fn early_driver(app: &AppHandle) -> Arc<mm_core::early::EarlyDriver> {
    static D: std::sync::OnceLock<Arc<mm_core::early::EarlyDriver>> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let rt = app.state::<AppState>().rt.clone();
        mm_core::early::EarlyDriver::new(rt, super::emitter(app, false), tauri::async_runtime::handle().inner().clone())
    })
    .clone()
}

#[derive(Default)]
pub struct CallState {
    live: Mutex<Option<Arc<Live>>>,
    ui: Mutex<CallUi>,
    next: AtomicU64,
    pill_pos: Mutex<Option<(f64, f64)>>,
    pill_loaded: AtomicBool,
    /// When waiting for the wake phrase last failed (no microphone, no permission), and what was said then.
    wake_failed: Mutex<Option<(Instant, String)>>,
}

impl CallState {
    pub fn active(&self) -> bool {
        self.ui.lock().map(|u| u.active).unwrap_or(false)
    }
}

struct Live {
    id: u64,
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    core: Mutex<Core>,
    stop: AtomicBool,
    /// Only listening for the wake phrase: nothing is shown, kept or acted on.
    waiting: AtomicBool,
    t0: Instant,
}

#[derive(Default)]
struct Core {
    ep: Endpointer,
    queue: CallQueue,
    latest_gen: i64,
    committed_gen: i64,
    mic_muted: bool,
    hold_until: u64,
    /// Until then, what the mic hears is checked against Marsmelo's own spoken line.
    echo_until: u64,
    last_send: u64,
    awaiting: bool,
    last_status: String,
    last_queued: usize,
    last_text: String,
    /// The segment that began with the wake phrase: the phrase itself is not part of the request.
    woke_in: Option<i64>,
    /// Started by the wake phrase: goes back to waiting when nothing is said for a while.
    woke: bool,
    last_busy: u64,
}

/// After "Hey Mellow", how long it keeps listening with nothing said and nothing to do.
const WAKE_REST_MS: u64 = 12_000;
/// While waiting, what was heard is thrown away after this many words.
const WAKE_FORGET_WORDS: usize = 14;
/// After a failure (no microphone, permission missing), try again this much later.
const WAKE_RETRY: Duration = Duration::from_secs(300);

impl Live {
    fn now(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }
    fn send(&self, cmd: &str) {
        if let Ok(mut g) = self.stdin.lock()
            && let Some(i) = g.as_mut()
        {
            let _ = i.write_all(format!("{cmd}\n").as_bytes());
            let _ = i.flush();
        }
    }
}

fn emit(app: &AppHandle, v: Value) {
    let _ = app.emit("call", v);
}

fn emit_ui(app: &AppHandle) {
    let u = *app.state::<AppState>().call.ui.lock().unwrap();
    emit(app, json!({"type": "ui", "active": u.active, "minimized": u.minimized, "muted": u.muted}));
}

fn apply(app: &AppHandle, a: UiAction) -> CallUi {
    let st = app.state::<AppState>();
    let u = {
        let mut g = st.call.ui.lock().unwrap();
        g.apply(a);
        *g
    };
    emit_ui(app);
    crate::island::call_ui(app, u.active);
    u
}

// ------------------------------------------------------------------ start / end

pub fn start(app: &AppHandle) -> R<()> {
    let st = app.state::<AppState>();
    if st.call.active() {
        return Ok(());
    }
    if st.voice.cur.lock().map(|c| c.is_some()).unwrap_or(false) {
        return Err("Finish the push-to-talk recording first.".into());
    }
    if st.live.active() {
        return Err("You are on a live call. End it first.".into());
    }
    // Already listening for the wake phrase: the same microphone session becomes the call.
    let waiting = st.call.live.lock().unwrap().clone().filter(|l| l.waiting.load(Ordering::SeqCst));
    if let Some(live) = waiting {
        wake_up(app, &live, None);
        return Ok(());
    }
    open(app, false)
}

/// Start the listening process: as a call, or waiting for the wake phrase.
fn open(app: &AppHandle, waiting: bool) -> R<()> {
    let st = app.state::<AppState>();
    let path = sidecar_path()?;
    let cfg = st.rt.settings();
    let mut cmd = Command::new(path);
    cmd.arg("--continuous");
    if !cfg.voice_locale.trim().is_empty() {
        cmd.arg("--locale").arg(cfg.voice_locale.trim());
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start call mode: {e}"))?;
    let stdout = child.stdout.take().ok_or("no sidecar output")?;
    let stdin = child.stdin.take();
    let id = st.call.next.fetch_add(1, Ordering::SeqCst) + 1;
    let live = Arc::new(Live {
        id,
        stdin: Mutex::new(stdin),
        child: Mutex::new(Some(child)),
        core: Mutex::new(Core::default()),
        stop: AtomicBool::new(false),
        waiting: AtomicBool::new(waiting),
        t0: Instant::now(),
    });
    *st.call.live.lock().unwrap() = Some(live.clone());
    if !waiting {
        st.speaker.stop();
        apply(app, UiAction::Start);
        emit(app, json!({"type": "state", "state": "starting"}));
    }

    // Track what the run is doing: a question waiting for an answer.
    let l2 = live.clone();
    let listener = app.listen("mm", move |e| {
        let Ok(v) = serde_json::from_str::<Value>(e.payload()) else { return };
        if let Ok(mut c) = l2.core.lock() {
            match v["type"].as_str() {
                Some("ask_user") => c.awaiting = true,
                Some("finished") | Some("run_started") => c.awaiting = false,
                _ => {}
            }
        }
    });

    let (a1, l1) = (app.clone(), live.clone());
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                on_sidecar(&a1, &l1, v);
            }
        }
        if l1.waiting.load(Ordering::SeqCst) && !l1.stop.load(Ordering::SeqCst) {
            wake_failed(&a1, id, "Listening for the wake phrase stopped.");
        } else if !l1.stop.load(Ordering::SeqCst) {
            emit(&a1, json!({"type": "error", "message": "Call mode stopped unexpectedly. Start it again.", "fatal": true}));
            finish(&a1, id, "stopped unexpectedly");
        }
    });
    let (a2, l2) = (app.clone(), live.clone());
    std::thread::spawn(move || {
        tick_loop(&a2, &l2);
        a2.unlisten(listener);
    });
    Ok(())
}

/// Tear the call down. `id` guards against ending a newer call.
fn finish(app: &AppHandle, id: u64, reason: &str) {
    let st = app.state::<AppState>();
    let live = {
        let mut g = st.call.live.lock().unwrap();
        if g.as_ref().map(|l| l.id) == Some(id) { g.take() } else { None }
    };
    let Some(live) = live else { return };
    live.stop.store(true, Ordering::SeqCst);
    live.send("stop");
    if let Ok(mut g) = live.stdin.lock() {
        *g = None;
    }
    if let Some(mut c) = live.child.lock().unwrap().take() {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let _ = c.kill();
            let _ = c.wait();
        });
    }
    if live.waiting.load(Ordering::SeqCst) {
        return; // nobody saw it start
    }
    apply(app, UiAction::End);
    hide_pill(app);
    emit(app, json!({"type": "ended", "reason": reason}));
}

// ------------------------------------------------------------------ the wake phrase

/// The phrase was heard (or a call was started by hand): from now on this is a call.
fn wake_up(app: &AppHandle, live: &Arc<Live>, segment: Option<i64>) {
    let now = live.now();
    {
        let mut c = live.core.lock().unwrap();
        *c = Core { latest_gen: c.latest_gen, committed_gen: c.committed_gen, ..Core::default() };
        c.woke = segment.is_some();
        c.woke_in = segment;
        c.last_busy = now;
        if segment.is_none() {
            // Whatever was said before the button was pressed is not a request.
            c.committed_gen = c.latest_gen;
        }
    }
    if segment.is_none() {
        live.send("commit");
    }
    live.waiting.store(false, Ordering::SeqCst);
    app.state::<AppState>().speaker.stop();
    apply(app, UiAction::Start);
    emit(app, json!({"type": "state", "state": "listening"}));
}

/// Nothing more was said: wait for the phrase again.
fn doze(app: &AppHandle, live: &Arc<Live>) {
    live.waiting.store(true, Ordering::SeqCst);
    live.send("commit");
    {
        let mut c = live.core.lock().unwrap();
        c.ep.reset();
        c.last_text.clear();
        c.woke_in = None;
    }
    apply(app, UiAction::End);
    hide_pill(app);
    emit(app, json!({"type": "ended", "reason": "waiting"}));
}

fn wake_failed(app: &AppHandle, id: u64, why: &str) {
    *app.state::<AppState>().call.wake_failed.lock().unwrap() = Some((Instant::now(), why.to_string()));
    finish(app, id, "wake");
    let _ = app.emit("wake", json!({"error": why}));
}

/// Keep the wake listener in step with the settings, for as long as the app runs. It gives way to calls,
/// push-to-talk and live calls, and comes back afterwards.
pub fn watch_wake(app: &AppHandle) {
    if cfg!(windows) {
        return; // the on-device listener is Mac only
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut before = None;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let st = app.state::<AppState>();
            let s = st.rt.settings();
            let set = (s.wake, s.wake_phrase.clone(), s.voice_locale.clone());
            if before.as_ref() != Some(&set) {
                // Switched on again, or changed: a past failure does not count any more.
                *st.call.wake_failed.lock().unwrap() = None;
                before = Some(set);
            }
            let busy = st.voice.cur.lock().map(|c| c.is_some()).unwrap_or(false) || st.live.active();
            let want = s.wake && s.onboarded && !busy && !crate::reset::in_progress();
            let live = st.call.live.lock().unwrap().clone();
            match live {
                Some(l) if !want && l.waiting.load(Ordering::SeqCst) => finish(&app, l.id, "wake"),
                None if want => {
                    let rest = st.call.wake_failed.lock().unwrap().as_ref().is_some_and(|(at, _)| at.elapsed() < WAKE_RETRY);
                    if !rest && let Err(e) = open(&app, true) {
                        *st.call.wake_failed.lock().unwrap() = Some((Instant::now(), e.clone()));
                        let _ = app.emit("wake", json!({"error": e}));
                    }
                }
                _ => {}
            }
        }
    });
}

/// While waiting: look for the phrase, and forget everything else.
fn while_waiting(app: &AppHandle, live: &Arc<Live>, v: &Value) -> bool {
    match v["type"].as_str() {
        Some("partial" | "segment") => {
            let (g, text) = (v["gen"].as_i64().unwrap_or(0), v["text"].as_str().unwrap_or(""));
            {
                let mut c = live.core.lock().unwrap();
                c.latest_gen = c.latest_gen.max(g);
                if g <= c.committed_gen {
                    return false;
                }
            }
            if mm_core::wake::heard(text, &app.state::<AppState>().rt.settings().wake_phrase).is_some() {
                wake_up(app, live, Some(g));
                return true;
            }
            if text.split_whitespace().count() > WAKE_FORGET_WORDS {
                live.send("commit");
                let mut c = live.core.lock().unwrap();
                c.committed_gen = c.latest_gen;
            }
        }
        Some("error") if v["fatal"].as_bool().unwrap_or(false) => wake_failed(app, live.id, v["message"].as_str().unwrap_or("The microphone is not available.")),
        _ => {}
    }
    false
}

pub fn end(app: &AppHandle, reason: &str) {
    let id = app.state::<AppState>().call.live.lock().unwrap().as_ref().map(|l| l.id);
    if let Some(id) = id {
        finish(app, id, reason);
    }
}

pub fn toggle(app: &AppHandle) -> R<()> {
    if app.state::<AppState>().call.active() {
        end(app, "ended");
        Ok(())
    } else {
        start(app)
    }
}

// ------------------------------------------------------------------ sidecar events

fn on_sidecar(app: &AppHandle, live: &Arc<Live>, v: Value) {
    if live.waiting.load(Ordering::SeqCst) && !while_waiting(app, live, &v) {
        return;
    }
    let now = live.now();
    match v["type"].as_str() {
        Some("level") => {
            let rms = v["rms"].as_f64().unwrap_or(0.0);
            if let Ok(mut c) = live.core.lock()
                && !c.mic_muted
            {
                c.ep.level(now, rms);
                early_driver(app).level(rms);
            }
            emit(app, json!({"type": "level", "rms": rms}));
        }
        Some(t @ ("partial" | "segment")) => {
            let g = v["gen"].as_i64().unwrap_or(0);
            let text = v["text"].as_str().unwrap_or("");
            let mut c = live.core.lock().unwrap();
            c.latest_gen = c.latest_gen.max(g);
            // Late words of a segment we already took, or of a muted moment: ignore.
            if g <= c.committed_gen || c.mic_muted {
                return;
            }
            // "Hey Mellow, open Spotify": the request is what comes after the phrase.
            let after = (c.woke_in == Some(g)).then(|| mm_core::wake::heard(text, &app.state::<AppState>().rt.settings().wake_phrase));
            let text = match &after {
                None => text,
                Some(Some(rest)) if !rest.is_empty() => rest,
                Some(_) => return,
            };
            // While Marsmelo talks the mic stays open: its own voice coming back is dropped, and the
            // person talking over it stops the voice at once so they are heard.
            if now < c.echo_until {
                let st = app.state::<AppState>();
                if is_echo(text, &st.speaker.last_line()) {
                    live.send("commit");
                    c.committed_gen = c.latest_gen;
                    c.ep.reset();
                    c.last_text.clear();
                    return;
                }
                if text.split_whitespace().count() < 2 {
                    return;
                }
                st.speaker.stop();
                c.echo_until = 0;
                c.hold_until = 0;
                emit(app, json!({"type": "barge_in"}));
            }
            if t == "partial" { c.ep.partial(now, text) } else { c.ep.segment(now, text) }
            let shown = c.ep.text();
            if shown != c.last_text {
                c.last_text = shown.clone();
                // "Let me finish ...": nothing starts early until the person says they are done.
                let held = c.ep.holding();
                drop(c);
                if !held {
                    early_driver(app).partial(&shown);
                }
                emit(app, json!({"type": "transcript", "text": shown}));
            }
        }
        Some("state") => emit(app, v),
        Some("error") => {
            let fatal = v["fatal"].as_bool().unwrap_or(false);
            emit(app, v);
            if fatal {
                finish(app, live.id, "error");
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ the 100 ms loop

fn tick_loop(app: &AppHandle, live: &Arc<Live>) {
    let st = app.state::<AppState>();
    while !live.stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
        if live.waiting.load(Ordering::SeqCst) {
            continue;
        }
        let now = live.now();
        early_driver(app).tick();
        let speaking = st.speaker.is_speaking();
        let ui = *st.call.ui.lock().unwrap();
        let running = st.rt.is_running();
        let mut utts: Vec<String> = vec![];
        let mut sends: Vec<String> = vec![];
        let status;
        let queued;
        {
            let mut c = live.core.lock().unwrap();
            if speaking {
                // Our own voice is filtered out (see on_sidecar) for a moment after it stops too;
                // the mic stays open so the person can interrupt.
                c.hold_until = now + 700;
                c.echo_until = now + 1500;
            }
            let want_mute = ui.muted;
            if want_mute != c.mic_muted {
                if want_mute {
                    let pending = c.ep.text();
                    if !pending.is_empty() {
                        utts.push(pending);
                    }
                    c.ep.reset();
                    c.last_text.clear();
                    c.committed_gen = c.latest_gen;
                    live.send("mute");
                } else {
                    live.send("unmute");
                }
                c.mic_muted = want_mute;
            }
            if !c.mic_muted
                && let Some(t) = c.ep.tick(now)
            {
                live.send("commit");
                c.committed_gen = c.latest_gen;
                c.last_text.clear();
                utts.push(t);
            }
            // Free again: run the next thing that was said while it was busy.
            let busy = running || speaking || now < c.hold_until || now < c.last_send + 2000 || c.awaiting;
            if !busy && let Some(next) = c.queue.pop() {
                c.last_send = now;
                sends.push(next);
            }
            if busy || running || !c.ep.is_empty() || !c.last_text.is_empty() || ui.muted {
                c.last_busy = now;
            } else if c.woke && now > c.last_busy + WAKE_REST_MS && st.rt.settings().wake {
                drop(c);
                doze(app, live);
                continue;
            }
            status = status_label(ui.muted, speaking, running || now < c.last_send + 1500, !c.ep.is_empty()).to_string();
            queued = c.queue.len();
        }
        for t in utts {
            handle_utterance(app, live, &t);
        }
        for t in sends {
            emit_send(app, &t);
        }
        let mut c = live.core.lock().unwrap();
        let queued = queued.max(c.queue.len());
        if c.last_status != status || c.last_queued != queued {
            c.last_status = status.clone();
            c.last_queued = queued;
            drop(c);
            emit(app, json!({"type": "status", "status": status, "queued": queued}));
        } else if !c.last_text.is_empty() && c.ep.is_empty() {
            c.last_text.clear();
        }
    }
}

fn emit_send(app: &AppHandle, text: &str) {
    // The main window owns the chat view, so it picks the chat and starts the run.
    let _ = app.emit_to("main", "call", json!({"type": "send", "text": text}));
}

fn handle_utterance(app: &AppHandle, live: &Arc<Live>, text: &str) {
    let st = app.state::<AppState>();
    let now = live.now();
    // Steps that already started while the person was talking are not run again: only the rest goes on.
    let plan = early_driver(app).finish(text);
    let Some(text) = plan.remaining.as_deref() else {
        emit(app, json!({"type": "utterance", "text": text, "action": "early"}));
        return;
    };
    let (running, awaiting, joins) = {
        let c = live.core.lock().unwrap();
        let really_running = st.rt.is_running();
        (really_running || now < c.last_send + 1500, c.awaiting, really_running && now < c.last_send + CONTINUE_MS)
    };
    if running && !awaiting && crate::bots::take(app, text) {
        emit(app, json!({"type": "utterance", "text": text, "action": "bot"}));
        return;
    }
    let intent = classify_follow(text, running, awaiting, joins);
    let (action, shown) = match &intent {
        Intent::Ignore => ("ignored", text.to_string()),
        Intent::EndCall => ("end", text.to_string()),
        Intent::Stop => ("stop", text.to_string()),
        Intent::Answer(t) => ("answer", t.clone()),
        Intent::Steer(t) => ("steer", t.clone()),
        Intent::Queue(t) => ("queue", t.clone()),
        Intent::Send(t) => ("send", t.clone()),
    };
    emit(app, json!({"type": "utterance", "text": shown, "action": action}));
    match intent {
        Intent::Ignore => {}
        Intent::EndCall => end(app, "ended by voice"),
        Intent::Stop => {
            st.speaker.stop();
            live.core.lock().unwrap().queue.clear();
            st.rt.control(Control::Stop);
        }
        Intent::Answer(t) => {
            live.core.lock().unwrap().awaiting = false;
            st.rt.control(Control::Answer { text: t });
        }
        Intent::Steer(t) => {
            st.rt.control(Control::Steer { text: t });
        }
        Intent::Queue(t) => {
            live.core.lock().unwrap().queue.push(t);
        }
        Intent::Send(t) => {
            live.core.lock().unwrap().last_send = now;
            st.speaker.stop();
            emit_send(app, &t);
        }
    }
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub fn call_start(app: AppHandle) -> R<()> {
    start(&app)
}

#[tauri::command]
pub fn call_stop(app: AppHandle) {
    end(&app, "ended");
}

#[tauri::command]
pub fn call_toggle(app: AppHandle) -> R<()> {
    toggle(&app)
}

#[tauri::command]
pub fn call_mute(app: AppHandle) {
    if app.state::<AppState>().call.active() {
        apply(&app, UiAction::ToggleMute);
    }
}

#[tauri::command]
pub fn call_state(st: State<'_, AppState>) -> Value {
    let u = *st.call.ui.lock().unwrap();
    json!({"active": u.active, "minimized": u.minimized, "muted": u.muted})
}

/// A task the driver could not start (the run slot was taken): keep it for later.
#[tauri::command]
pub fn call_requeue(st: State<'_, AppState>, text: String) {
    if let Some(l) = st.call.live.lock().unwrap().as_ref() {
        l.core.lock().unwrap().queue.push_front(text);
    }
}

/// The big view is put away (bar lost focus, or the Minimise button): show the pill.
#[tauri::command]
pub fn call_minimize(app: AppHandle) {
    let u = apply(&app, UiAction::Minimize);
    if u.pill_visible() {
        if let Some(b) = app.get_webview_window("bar") {
            let _ = b.hide();
        }
        show_pill(&app);
    }
}

/// Back to the full view.
#[tauri::command]
pub fn call_expand(app: AppHandle, open_bar: Option<bool>) {
    apply(&app, UiAction::Expand);
    hide_pill(&app);
    if open_bar.unwrap_or(true) {
        crate::show_bar(&app);
    }
}

// ------------------------------------------------------------------ the pill window

fn pill_file(app: &AppHandle) -> std::path::PathBuf {
    app.state::<AppState>().rt.data_dir.join("call_pill.json")
}

fn load_pill_pos(app: &AppHandle) {
    let st = app.state::<AppState>();
    if st.call.pill_loaded.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(raw) = std::fs::read_to_string(pill_file(app))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64())
    {
        *st.call.pill_pos.lock().unwrap() = Some((x, y));
    }
}

/// Keep the window fully on the screen (points).
pub fn clamp_pos(p: (f64, f64), screen: (f64, f64, f64, f64)) -> (f64, f64) {
    let (sx, sy, sw, sh) = screen;
    (p.0.clamp(sx, (sx + sw - PILL.0).max(sx)), p.1.clamp(sy, (sy + sh - PILL.1).max(sy)))
}

/// Default spot: bottom right of the main screen, above the Dock.
pub fn default_pos(screen: (f64, f64, f64, f64)) -> (f64, f64) {
    let (sx, sy, sw, sh) = screen;
    (sx + sw - PILL.0 - PILL_MARGIN.0, sy + sh - PILL.1 - PILL_MARGIN.1)
}

fn screen_of(app: &AppHandle) -> (f64, f64, f64, f64) {
    if let Some(m) = app.primary_monitor().ok().flatten() {
        let s = m.scale_factor();
        let p = m.position().to_logical::<f64>(s);
        let z = m.size().to_logical::<f64>(s);
        return (p.x, p.y, z.width, z.height);
    }
    let (w, h) = crate::mm_capture_size();
    (0.0, 0.0, w, h)
}

fn show_pill(app: &AppHandle) {
    // The Island replaces the minimised pill unless the old pills are switched on.
    if !app.state::<AppState>().rt.settings().legacy_pills {
        crate::island::call_ui(app, true);
        return;
    }
    let Some(w) = app.get_webview_window("callpill") else { return };
    load_pill_pos(app);
    let screen = screen_of(app);
    let saved = *app.state::<AppState>().call.pill_pos.lock().unwrap();
    let (x, y) = clamp_pos(saved.unwrap_or_else(|| default_pos(screen)), screen);
    let _ = w.set_position(tauri::LogicalPosition::new(x, y));
    // show() only: the pill must never take focus from the app the person is using.
    let _ = w.show();
    let _ = app.emit_to("callpill", "call", json!({"type": "pill-open"}));
}

fn hide_pill(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("callpill") {
        let _ = w.hide();
    }
}

/// After a drag: remember where the pill now is (clamped on screen).
#[tauri::command]
pub fn call_pill_saved(app: AppHandle) {
    let Some(w) = app.get_webview_window("callpill") else { return };
    let Ok(p) = w.outer_position() else { return };
    let s = w.scale_factor().unwrap_or(1.0);
    let screen = screen_of(&app);
    let pos = clamp_pos((p.x as f64 / s, p.y as f64 / s), screen);
    let _ = w.set_position(tauri::LogicalPosition::new(pos.0, pos.1));
    *app.state::<AppState>().call.pill_pos.lock().unwrap() = Some(pos);
    let _ = std::fs::write(pill_file(&app), json!({"x": pos.0, "y": pos.1}).to_string());
}

/// Double click on the grip: back to the default corner.
#[tauri::command]
pub fn call_pill_reset(app: AppHandle) {
    *app.state::<AppState>().call.pill_pos.lock().unwrap() = None;
    let _ = std::fs::remove_file(pill_file(&app));
    app.state::<AppState>().call.pill_loaded.store(true, Ordering::SeqCst);
    show_pill(&app);
}

// ------------------------------------------------------------------ permissions

/// Request or check the responsible application's native microphone permissions on macOS.
#[tauri::command]
pub async fn voice_permissions(request: Option<bool>) -> Value {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || super::mac_permissions::voice_permissions(request.unwrap_or(false)))
            .await
            .unwrap_or_else(|e| json!({"mic": "unknown", "speech": "unknown", "error": err(e)}))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = request;
        json!({"mic": "unsupported", "speech": "unsupported"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: (f64, f64, f64, f64) = (0.0, 0.0, 1512.0, 982.0);

    #[test]
    fn pill_defaults_to_bottom_right() {
        let (x, y) = default_pos(SCREEN);
        assert!(x + PILL.0 <= 1512.0 && y + PILL.1 <= 982.0);
        assert!(x > 1512.0 / 2.0 && y > 982.0 / 2.0);
    }

    #[test]
    fn pill_is_clamped_on_screen() {
        assert_eq!(clamp_pos((-500.0, -9.0), SCREEN), (0.0, 0.0));
        let (x, y) = clamp_pos((99999.0, 99999.0), SCREEN);
        assert_eq!((x, y), (1512.0 - PILL.0, 982.0 - PILL.1));
        assert_eq!(clamp_pos((300.0, 200.0), SCREEN), (300.0, 200.0));
        // A second display to the left keeps its own origin.
        assert_eq!(clamp_pos((-1900.0, 10.0), (-1920.0, 0.0, 1920.0, 1080.0)), (-1900.0, 10.0));
    }
}
