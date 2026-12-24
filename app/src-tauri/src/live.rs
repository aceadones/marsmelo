//! Live voice: a real-time voice and screen call with a Gemini, OpenAI or OpenRouter model.
//! The mind of it is in the `mm-live` crate (the wire) and `mm_core::live` (the bridge onto the
//! agent and its safety gates); this file opens the mic and speaker, runs the session, and tells
//! the windows. Events go out as "live" events:
//!   ui          {active, muted}
//!   state       {state: connecting|connected|reconnecting, detail?}
//!   level       {rms}
//!   transcript  {who: you|marsmelo, text}
//!   speaking    {on}
//!   interrupted {local}
//!   muted       {on}
//!   tool_start / tool_done  {name, ok?}
//!   error       {message, fatal, code?}
//!   ended       {reason}
//! The Island listens on the "call" channel, so a few of these are echoed there with `live: true`
//! (the call bar ignores those).

use super::{AppState, R, err};
use mm_live::audio::{Mic, Speaker};
use mm_core::events::Control;
use mm_live::{Command, LiveEvent, Options, SessionParts};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;

#[derive(Default)]
pub struct LiveState {
    cur: Mutex<Option<Arc<Running>>>,
    next: AtomicU64,
    starting: AtomicBool,
    /// Stop was pressed while the call was still being set up.
    hang_up: AtomicBool,
}

struct Running {
    id: u64,
    cmd: mpsc::UnboundedSender<Command>,
    muted: AtomicBool,
}

impl LiveState {
    pub fn active(&self) -> bool {
        self.cur.lock().map(|c| c.is_some()).unwrap_or(false) || self.starting.load(Ordering::SeqCst)
    }
    fn send(&self, c: Command) -> bool {
        match self.cur.lock().unwrap().as_ref() {
            Some(r) => r.cmd.send(c).is_ok(),
            None => false,
        }
    }
    fn end(&self) {
        if !self.send(Command::End) && self.starting.load(Ordering::SeqCst) {
            self.hang_up.store(true, Ordering::SeqCst);
        }
    }
    /// The call is set up: from now on it takes commands, starting with a Stop that came too early.
    fn begin(&self, r: Arc<Running>) {
        *self.cur.lock().unwrap() = Some(r);
        if self.hang_up.swap(false, Ordering::SeqCst) {
            self.send(Command::End);
        }
    }
    /// Typed words for the model (from the bar's text box during a call). False when no call is on.
    pub fn text(&self, t: String) -> bool {
        self.send(Command::Text(t))
    }
    /// A control from any window. Words typed while a call is on are for the voice model: nobody reads
    /// the run's own inbox then, so there they would be lost although the window shows them as sent.
    pub fn takes(&self, c: &Control) -> bool {
        match c {
            Control::Steer { text } | Control::Answer { text } => self.text(text.clone()),
            _ => false,
        }
    }
}

fn emit(app: &AppHandle, v: Value) {
    let _ = app.emit("live", v);
}

/// What the Island and the Timeline need to know, in the shapes the call mode already uses.
fn island(app: &AppHandle, v: Value) {
    let mut v = v;
    v["live"] = json!(true);
    let _ = app.emit("call", v);
}

fn ui(app: &AppHandle, active: bool, muted: bool) {
    emit(app, json!({"type": "ui", "active": active, "muted": muted}));
    island(app, json!({"type": "ui", "active": active, "minimized": false, "muted": muted}));
    crate::island::call_ui(app, active);
}

pub fn end(app: &AppHandle) {
    app.state::<AppState>().live.end();
}

// ------------------------------------------------------------------ start

const MIC_HELP: &str = "Open System Settings → Privacy & Security → Microphone and switch Marsmelo on, then try again.";

#[tauri::command]
pub async fn live_start(app: AppHandle) -> R<Value> {
    let st = app.state::<AppState>();
    if st.live.active() {
        return Ok(json!({"already": true}));
    }
    if st.call.active() {
        return Err("End the hands-free call first, then go live.".into());
    }
    if st.voice.cur.lock().map(|c| c.is_some()).unwrap_or(false) {
        return Err("Finish the push-to-talk recording first.".into());
    }
    st.live.hang_up.store(false, Ordering::SeqCst);
    st.live.starting.store(true, Ordering::SeqCst);
    let r = start_inner(&app).await;
    st.live.starting.store(false, Ordering::SeqCst);
    r
}

async fn start_inner(app: &AppHandle) -> R<Value> {
    let st = app.state::<AppState>();
    let session = Arc::new(st.rt.prepare_live(super::emitter(app, false)).await.map_err(|e| format!("{e:#}"))?);
    let Some(adapter) = session.take_adapter() else { return Err("The live session could not be built.".into()) };
    let (in_rate, out_rate) = (adapter.input_rate(), adapter.output_rate());

    // Speakers first (a failure there is rare), then the microphone, which is where permission trouble shows.
    let opened = tauri::async_runtime::spawn_blocking(move || -> Result<(Mic, mpsc::UnboundedReceiver<Vec<u8>>, Speaker), String> {
        let speaker = Speaker::start(out_rate, Duration::from_millis(250)).map_err(|e| format!("Marsmelo cannot play sound: {e}"))?;
        let (mic, rx) = Mic::start(in_rate).map_err(|e| format!("[mic] Marsmelo cannot use the microphone ({e}). {MIC_HELP}"))?;
        Ok((mic, rx, speaker))
    })
    .await
    .map_err(err)?;
    let (mic, mic_rx, speaker) = match opened {
        Ok(x) => x,
        Err(e) => {
            session.finish(&format!("Could not start: {e}"));
            return Err(e);
        }
    };
    let (mic, speaker) = (Arc::new(mic), Arc::new(speaker));

    let (cmd_tx, commands) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<LiveEvent>();
    let id = st.live.next.fetch_add(1, Ordering::SeqCst) + 1;
    let running = Arc::new(Running { id, cmd: cmd_tx, muted: AtomicBool::new(false) });
    st.live.begin(running.clone());
    st.speaker.stop();
    ui(app, true, false);

    let parts = SessionParts {
        adapter,
        cfg: session.cfg.clone(),
        // Work silently: only answers, and failures, are heard (see mm_live::quiet).
        opts: Options { quiet: true, observe: mm_core::live::OBSERVE_TOOLS.iter().map(|s| s.to_string()).collect(), ..Options::default() },
        mic: mic_rx,
        frames: session.host.clone(),
        host: session.host.clone(),
        sink: speaker.clone(),
        events: ev_tx,
        commands,
        stats: session.stats.clone(),
    };

    // Words, levels and states to the windows.
    let (a1, s1, r1) = (app.clone(), session.clone(), running.clone());
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            match &ev {
                LiveEvent::Transcript { who, text } => s1.note(who, text),
                LiveEvent::Muted { on } => {
                    r1.muted.store(*on, Ordering::SeqCst);
                    island(&a1, json!({"type": "status", "status": if *on { "Muted" } else { "Listening" }, "queued": 0}));
                }
                LiveEvent::Speaking { on } => island(&a1, json!({"type": "status", "status": if *on { "Speaking" } else { "Listening" }, "queued": 0})),
                LiveEvent::Level { rms } => island(&a1, json!({"type": "level", "rms": rms})),
                _ => {}
            }
            if let Ok(v) = serde_json::to_value(&ev) {
                emit(&a1, v);
            }
        }
    });

    // A microphone that never hears anything is almost always a denied permission.
    let (a2, m2, r2) = (app.clone(), mic.clone(), running.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let still_on = a2.state::<AppState>().live.cur.lock().unwrap().as_ref().map(|r| r.id) == Some(r2.id);
        if still_on && !m2.heard_anything() {
            emit(&a2, json!({"type": "error", "fatal": false, "code": "mic_silent", "message": format!("Marsmelo hears nothing from the microphone. {MIC_HELP}")}));
        }
    });

    let (a3, s3) = (app.clone(), session.clone());
    tauri::async_runtime::spawn(async move {
        let reason = mm_live::run(parts).await;
        let _ = forward.await;
        s3.finish(&reason);
        {
            let st = a3.state::<AppState>();
            let mut g = st.live.cur.lock().unwrap();
            if g.as_ref().map(|r| r.id) == Some(id) {
                *g = None;
            }
        }
        drop((mic, speaker));
        emit(&a3, json!({"type": "ended", "reason": reason}));
        island(&a3, json!({"type": "ended", "reason": reason}));
        ui(&a3, false, false);
    });
    Ok(json!({"provider": session.kind.label(), "model": session.model}))
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub fn live_support(st: tauri::State<'_, AppState>) -> Value {
    let mut v = serde_json::to_value(st.rt.live_support()).unwrap_or_else(|_| json!({"available": false}));
    v["screen_recording"] = json!(mm_core::desktop::permissions().screen_recording);
    v
}

#[tauri::command]
pub fn live_state(st: tauri::State<'_, AppState>) -> Value {
    let g = st.live.cur.lock().unwrap();
    json!({"active": g.is_some(), "muted": g.as_ref().is_some_and(|r| r.muted.load(Ordering::SeqCst))})
}

#[tauri::command]
pub fn live_stop(app: AppHandle) {
    end(&app);
}

#[tauri::command]
pub fn live_mute(st: tauri::State<'_, AppState>) {
    let muted = st.live.cur.lock().unwrap().as_ref().map(|r| r.muted.load(Ordering::SeqCst)).unwrap_or(false);
    st.live.send(Command::Mute(!muted));
}

/// Make the model stop talking now.
#[tauri::command]
pub fn live_interrupt(st: tauri::State<'_, AppState>) {
    st.live.send(Command::Interrupt);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_typed_during_a_call_reach_the_voice_model() {
        let live = LiveState::default();
        let typed = Control::Steer { text: "use the blue one".into() };
        assert!(!live.takes(&typed), "no call: the running task gets them");
        let (cmd, mut heard) = mpsc::unbounded_channel();
        *live.cur.lock().unwrap() = Some(Arc::new(Running { id: 1, cmd, muted: AtomicBool::new(false) }));
        assert!(live.takes(&typed));
        assert!(matches!(heard.try_recv(), Ok(Command::Text(t)) if t == "use the blue one"));
        // The buttons of a question or a countdown still go to the run.
        assert!(!live.takes(&Control::Approve { id: 1 }) && !live.takes(&Control::Cancel { id: 1 }));
    }

    #[test]
    fn a_stop_while_the_call_is_starting_counts() {
        let live = LiveState::default();
        live.starting.store(true, Ordering::SeqCst);
        live.end();
        let (cmd, mut heard) = mpsc::unbounded_channel();
        live.begin(Arc::new(Running { id: 1, cmd, muted: AtomicBool::new(false) }));
        assert!(matches!(heard.try_recv(), Ok(Command::End)));
        assert!(heard.try_recv().is_err(), "once");
    }
}
