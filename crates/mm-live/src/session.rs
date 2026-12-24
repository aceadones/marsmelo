//! The session driver: one WebSocket, any [`Adapter`]. It sends the mic audio and a screen frame
//! every second or so, plays what the model says, runs the model's function calls through a
//! [`ToolHost`], cuts playback when the person talks over the model, and reconnects (with the
//! service's resume token when it has one) when the socket drops.

use crate::adapter::{Adapter, rms_i16};
use crate::echo::{EchoGate, Gate};
use crate::types::*;
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Error as WsError, Message, client::IntoClientRequest};

/// Where function calls go. The host decides what is allowed (confirmation countdown,
/// takeover pause, practice mode, rules); this crate only carries the call and its answer.
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// Run one call to the end. `Err(text)` and `Ok(text)` both go back to the model; `ok` says which.
    async fn call(&self, name: &str, args: Value) -> (bool, String);
    /// The service took back calls it had made (the person cut in): drop what is waiting or running.
    fn cancelled(&self) {}
    /// The person started talking over the model, or pressed interrupt.
    fn person_cut_in(&self) {}
    /// The call is over, whoever ended it: stop what is still running and start nothing more.
    fn hung_up(&self) {}
}

/// Screen frames. `grab` may take a while (it runs on a blocking thread); `None` means "no frame now"
/// (nothing allowed to be shown, or the screen cannot be read).
pub trait FrameSource: Send + Sync {
    fn grab(&self) -> Option<Vec<u8>>;
}

/// Where the model's voice goes.
pub trait AudioSink: Send + Sync {
    /// 16-bit little-endian mono PCM at the adapter's output rate.
    fn play(&self, pcm: &[u8]);
    /// Drop everything queued (barge-in).
    fn flush(&self);
    /// Sound is coming out of the speakers, or just did.
    fn playing(&self) -> bool;
    /// How much of the current reply has actually been played.
    fn played_ms(&self) -> u64;
}

pub struct SessionParts {
    pub adapter: Box<dyn Adapter>,
    pub cfg: SessionConfig,
    pub opts: Options,
    /// Mic audio as 16-bit little-endian mono PCM at the adapter's `input_rate`.
    pub mic: mpsc::UnboundedReceiver<Vec<u8>>,
    pub frames: Arc<dyn FrameSource>,
    pub host: Arc<dyn ToolHost>,
    pub sink: Arc<dyn AudioSink>,
    pub events: mpsc::UnboundedSender<LiveEvent>,
    pub commands: mpsc::UnboundedReceiver<Command>,
    pub stats: Arc<Stats>,
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

enum Outcome {
    /// Finished for good, with the reason shown to the person.
    End(String),
    /// The socket went away; try again.
    Dropped(String),
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x100000001b3);
    }
    h ^ bytes.len() as u64
}

/// What the person did while the session was busy waiting, to be passed on once it can be.
#[derive(Default)]
struct Meanwhile {
    typed: VecDeque<String>,
    /// They silenced the voice; how much of the reply had been heard by then.
    hushed: Option<u64>,
}

/// Wait for `what` and keep listening to the person. None: they hung up. Everything in a session that can
/// take a while (connecting, the pause before the next try, a send on a stuck line) goes through here,
/// because otherwise End, Stop and Mute do nothing exactly when the call is in trouble.
async fn heed<T>(p: Person<'_>, what: impl Future<Output = T>) -> Option<T> {
    tokio::pin!(what);
    loop {
        tokio::select! {
            biased;
            done = &mut what => return Some(done),
            cmd = p.commands.recv() => match cmd {
                None | Some(Command::End) => return None,
                Some(Command::Mute(on)) => if on != *p.muted {
                    *p.muted = on;
                    let _ = p.events.send(LiveEvent::Muted { on });
                },
                Some(Command::Text(t)) => p.meanwhile.typed.push_back(t),
                Some(Command::Interrupt) => {
                    p.meanwhile.hushed = Some(p.sink.played_ms());
                    p.sink.flush();
                }
            }
        }
    }
}

struct Person<'a> {
    commands: &'a mut mpsc::UnboundedReceiver<Command>,
    events: &'a mpsc::UnboundedSender<LiveEvent>,
    sink: &'a dyn AudioSink,
    muted: &'a mut bool,
    meanwhile: &'a mut Meanwhile,
}

macro_rules! person {
    ($p:expr, $muted:expr, $meanwhile:expr) => {
        Person { commands: &mut $p.commands, events: &$p.events, sink: &*$p.sink, muted: &mut *$muted, meanwhile: &mut *$meanwhile }
    };
}

/// Close politely, but never wait for a line that is stuck.
async fn bye(ws: &mut Ws) {
    let _ = tokio::time::timeout(Duration::from_millis(300), ws.close(None)).await;
}

const HUNG_UP: &str = "ended";
/// Sound recorded while the connection was away for longer than this is dropped. A model that suddenly
/// hears half a minute of old talk would act on it.
const OLD_NEWS: Duration = Duration::from_secs(2);

/// Run a session until it ends. Returns the reason.
pub async fn run(mut p: SessionParts) -> String {
    let mut resume: Option<String> = None;
    let mut attempt = 0usize;
    let mut first = true;
    let mut muted = false;
    let mut meanwhile = Meanwhile::default();
    let mut away = Instant::now();
    let reason = loop {
        let state = if first { "connecting" } else { "reconnecting" };
        let _ = p.events.send(LiveEvent::State { state, detail: None });
        let Some(connected) = heed(person!(p, &mut muted, &mut meanwhile), connect(&*p.adapter)).await else { break HUNG_UP.into() };
        let ws = match connected {
            Ok(ws) => ws,
            Err((msg, fatal)) => {
                if fatal || attempt >= p.opts.backoff.len() {
                    let _ = p.events.send(LiveEvent::Error { message: msg.clone(), fatal: true });
                    break msg;
                }
                let wait = tokio::time::sleep(p.opts.backoff[attempt]);
                if heed(person!(p, &mut muted, &mut meanwhile), wait).await.is_none() { break HUNG_UP.into(); }
                attempt += 1;
                continue;
            }
        };
        let started = Instant::now();
        let out = once(&mut p, ws, &mut resume, &mut muted, &mut meanwhile, first, away).await;
        first = false;
        away = Instant::now();
        match out {
            Outcome::End(r) => break r,
            Outcome::Dropped(why) => {
                // A connection that held for a while earns a fresh set of retries.
                if started.elapsed() >= Duration::from_secs(5) {
                    attempt = 0;
                }
                if attempt >= p.opts.backoff.len() {
                    let msg = format!("The live connection keeps dropping ({why}).");
                    let _ = p.events.send(LiveEvent::Error { message: msg.clone(), fatal: true });
                    break msg;
                }
                let wait = p.opts.backoff.get(attempt).copied().unwrap_or_default();
                attempt += 1;
                if heed(person!(p, &mut muted, &mut meanwhile), tokio::time::sleep(wait)).await.is_none() { break HUNG_UP.into(); }
            }
        }
    };
    p.host.hung_up();
    p.sink.flush();
    let _ = p.events.send(LiveEvent::Ended { reason: reason.clone() });
    reason
}

/// Connect. The error is plain words and whether retrying is pointless.
async fn connect(adapter: &dyn Adapter) -> Result<Ws, (String, bool)> {
    let info = adapter.connect_info();
    let kind = adapter.kind();
    let mut req = info.url.as_str().into_client_request().map_err(|e| (format!("Bad live address: {e}"), true))?;
    for (k, v) in &info.headers {
        let name = tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(k.as_bytes()).map_err(|e| (e.to_string(), true))?;
        let val = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(v).map_err(|_| ("The key has characters that cannot be sent.".to_string(), true))?;
        req.headers_mut().insert(name, val);
    }
    match tokio::time::timeout(Duration::from_secs(15), tokio_tungstenite::connect_async(req)).await {
        Err(_) => Err(("Could not reach the live service (timed out).".into(), false)),
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(WsError::Http(resp))) => {
            let s = resp.status().as_u16();
            let msg = match (kind, s) {
                (ProviderKind::OpenRouter, s) => crate::openrouter::connect_failure(s),
                (_, 401 | 403) => format!("{} did not accept this key.", kind.label()),
                (_, 404) => format!("{} does not know that live model. Check the model name.", kind.label()),
                (_, 429) => format!("{} is rate limiting this key. Try again in a minute.", kind.label()),
                (_, s) => format!("{} refused the connection (HTTP {s}).", kind.label()),
            };
            Err((msg, (400..=404).contains(&s)))
        }
        Ok(Err(e)) => Err((format!("Could not reach the live service: {e}"), false)),
    }
}

async fn send_all(ws: &mut Ws, msgs: Vec<Value>) -> Result<(), String> {
    for m in msgs {
        ws.send(Message::text(m.to_string())).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn parse(msg: Message) -> Option<Value> {
    match msg {
        Message::Text(t) => serde_json::from_str(t.as_str()).ok(),
        // Gemini Live sends its JSON in binary frames.
        Message::Binary(b) => serde_json::from_slice(&b).ok(),
        _ => None,
    }
}

async fn once(p: &mut SessionParts, mut ws: Ws, resume: &mut Option<String>, muted: &mut bool, meanwhile: &mut Meanwhile, first: bool, away: Instant) -> Outcome {
    p.adapter.reset();
    let setup = p.adapter.setup(&p.cfg, resume.as_deref());
    // Send it, and wait for the service to accept it.
    let ready = heed(person!(p, muted, meanwhile), tokio::time::timeout(p.opts.setup_timeout, async {
        send_all(&mut ws, setup).await.map_err(|e| (false, e))?;
        loop {
            let m = match ws.next().await {
                Some(Ok(Message::Close(_))) | None => return Err((true, "The live service closed the connection during setup.".to_string())),
                Some(Err(e)) => return Err((true, e.to_string())),
                Some(Ok(m)) => m,
            };
            let Some(v) = parse(m) else { continue };
            for i in p.adapter.decode(&v) {
                match i {
                    Incoming::Ready => return Ok(()),
                    Incoming::Error { message, .. } => return Err((true, message)),
                    Incoming::Resume(h) => *resume = Some(h),
                    _ => {}
                }
            }
        }
    }))
    .await;
    let Some(ready) = ready else {
        bye(&mut ws).await;
        return Outcome::End(HUNG_UP.into());
    };
    match ready {
        Err(_) => return Outcome::Dropped("setup timed out".into()),
        Ok(Err((false, e))) => return Outcome::Dropped(e),
        Ok(Err((_, msg))) => {
            // A refused setup (bad model name, bad key) will not get better by retrying.
            let _ = p.events.send(LiveEvent::Error { message: msg.clone(), fatal: true });
            return Outcome::End(msg);
        }
        Ok(Ok(())) => {}
    }
    let _ = p.events.send(LiveEvent::State { state: "connected", detail: (!first).then(|| "reconnected".to_string()) });

    let (tools_tx, mut tools_rx) = mpsc::unbounded_channel::<Vec<ToolResult>>();
    let (frame_tx, mut frame_rx) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
    let mut frame_busy = false;
    let mut last_hash = 0u64;
    let mut cancelled: HashSet<String> = HashSet::new();
    let mut gate = EchoGate::new(p.opts.barge_rms, p.opts.barge_chunks);
    let mut held: VecDeque<Vec<u8>> = VecDeque::new();
    let mut last_sent = Instant::now();
    let mut speaking = false;
    let mut last_level = Instant::now();
    let mut level_peak = 0f32;
    let mut frame_tick = tokio::time::interval(p.opts.frame_every.unwrap_or_else(|| p.adapter.frame_every()).max(Duration::from_millis(10)));
    frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut housekeeping = tokio::time::interval(Duration::from_millis(100));
    let mut told_muted = *muted;
    let (mut last_heard, mut last_ping, mut answers_pings) = (Instant::now(), Instant::now(), false);
    if *muted || away.elapsed() > OLD_NEWS {
        while p.mic.try_recv().is_ok() {}
    }
    // Quiet mode: replies wait here until the model's turn ends (see crate::quiet).
    let quiet = p.opts.quiet;
    let mut turn = crate::quiet::Turn::default();

    macro_rules! out {
        ($msgs:expr) => {{
            let m = $msgs;
            if !m.is_empty() {
                let sending = tokio::time::timeout(p.opts.send_timeout, send_all(&mut ws, m));
                match heed(person!(p, muted, meanwhile), sending).await {
                    Some(Ok(Ok(()))) => last_sent = Instant::now(),
                    Some(Ok(Err(e))) => return Outcome::Dropped(e),
                    Some(Err(_)) => return Outcome::Dropped("the connection is stuck".into()),
                    None => {
                        bye(&mut ws).await;
                        return Outcome::End(HUNG_UP.into());
                    }
                }
            }
        }};
    }

    loop {
        // What the person did while something was being sent, or while there was no connection.
        if told_muted != *muted {
            told_muted = *muted;
            if told_muted { out!(p.adapter.audio_end()); }
        }
        if let Some(played) = meanwhile.hushed.take() {
            p.host.person_cut_in();
            turn.interrupted();
            let _ = p.events.send(LiveEvent::Interrupted { local: true });
            out!(p.adapter.barge_in(played));
        }
        while let Some(t) = meanwhile.typed.front().cloned() {
            out!(p.adapter.text(&t));
            meanwhile.typed.pop_front();
        }
        tokio::select! {
            incoming = ws.next() => {
                let msg = match incoming {
                    None | Some(Ok(Message::Close(_))) => return Outcome::Dropped("the live service closed the connection".into()),
                    Some(Err(e)) => return Outcome::Dropped(e.to_string()),
                    Some(Ok(m)) => m,
                };
                last_heard = Instant::now();
                answers_pings |= matches!(msg, Message::Pong(_));
                let Some(v) = parse(msg) else { continue };
                for inc in p.adapter.decode(&v) {
                    match inc {
                        Incoming::Ready => {}
                        Incoming::TurnComplete => {
                            if quiet {
                                for pcm in turn.finish() {
                                    p.sink.play(&pcm);
                                }
                            }
                        }
                        Incoming::Audio(pcm) => if quiet { turn.audio.push(pcm) } else { p.sink.play(&pcm) },
                        Incoming::UserText(t) => { let _ = p.events.send(LiveEvent::Transcript { who: "you", text: t }); }
                        Incoming::ModelText(t) => {
                            if quiet { turn.text.push_str(&t); }
                            let _ = p.events.send(LiveEvent::Transcript { who: "marsmelo", text: t });
                        }
                        Incoming::Interrupted => {
                            turn.interrupted();
                            p.host.person_cut_in();
                            let was = p.sink.playing();
                            let played = p.sink.played_ms();
                            p.sink.flush();
                            out!(p.adapter.barge_in(played));
                            if was {
                                let _ = p.events.send(LiveEvent::Interrupted { local: false });
                            }
                        }
                        Incoming::ToolCalls(calls) => {
                            if quiet {
                                for pcm in turn.tools_called(calls.iter().map(|c| c.name.as_str()), &p.opts.observe) {
                                    p.sink.play(&pcm);
                                }
                            }
                            let (host, tx, ev) = (p.host.clone(), tools_tx.clone(), p.events.clone());
                            tokio::spawn(async move {
                                let mut results = vec![];
                                for c in calls {
                                    let _ = ev.send(LiveEvent::ToolStart { name: c.name.clone() });
                                    let (ok, text) = host.call(&c.name, c.args).await;
                                    let _ = ev.send(LiveEvent::ToolDone { name: c.name.clone(), ok });
                                    results.push(ToolResult { id: c.id, name: c.name, ok, text });
                                }
                                let _ = tx.send(results);
                            });
                        }
                        Incoming::ToolCancelled(ids) => {
                            cancelled.extend(ids);
                            p.host.cancelled();
                        }
                        Incoming::Resume(h) => *resume = Some(h),
                        Incoming::GoAway => return Outcome::Dropped("the live service asked for a fresh connection".into()),
                        Incoming::Error { message, fatal } => {
                            let _ = p.events.send(LiveEvent::Error { message: message.clone(), fatal });
                            if fatal {
                                bye(&mut ws).await;
                                return Outcome::End(message);
                            }
                        }
                    }
                }
            }
            chunk = p.mic.recv() => {
                let Some(chunk) = chunk else {
                    let message = "The microphone stopped.".to_string();
                    let _ = p.events.send(LiveEvent::Error { message: message.clone(), fatal: true });
                    bye(&mut ws).await;
                    return Outcome::End(message);
                };
                let rms = rms_i16(&chunk);
                if !*muted {
                    p.stats.audio_bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                }
                level_peak = level_peak.max(rms);
                if last_level.elapsed() >= Duration::from_millis(100) {
                    let _ = p.events.send(LiveEvent::Level { rms: if *muted { 0.0 } else { level_peak } });
                    level_peak = 0.0;
                    last_level = Instant::now();
                }
                if *muted {
                    continue;
                }
                match gate.process(rms, p.sink.playing()) {
                    Gate::Send => {
                        held.clear();
                        out!(p.adapter.audio(&chunk));
                    }
                    Gate::Silence => {
                        held.push_back(chunk.clone());
                        while held.len() > 3 { held.pop_front(); }
                        out!(p.adapter.audio(&vec![0u8; chunk.len()]));
                    }
                    Gate::BargeIn => {
                        turn.interrupted();
                        p.host.person_cut_in();
                        let played = p.sink.played_ms();
                        p.sink.flush();
                        let _ = p.events.send(LiveEvent::Interrupted { local: true });
                        out!(p.adapter.barge_in(played));
                        // The first moments of what they said were muted as "echo": send them now.
                        while let Some(h) = held.pop_front() {
                            out!(p.adapter.audio(&h));
                        }
                        out!(p.adapter.audio(&chunk));
                    }
                }
            }
            cmd = p.commands.recv() => {
                match cmd {
                    None | Some(Command::End) => {
                        bye(&mut ws).await;
                        return Outcome::End(HUNG_UP.into());
                    }
                    Some(Command::Mute(on)) => {
                        if on != *muted {
                            *muted = on;
                            let _ = p.events.send(LiveEvent::Muted { on });
                        }
                    }
                    Some(Command::Text(t)) => meanwhile.typed.push_back(t),
                    Some(Command::Interrupt) => {
                        meanwhile.hushed = Some(p.sink.played_ms());
                        p.sink.flush();
                    }
                }
            }
            results = tools_rx.recv() => {
                let Some(results) = results else { continue };
                if quiet {
                    turn.results(results.iter().any(|r| !r.ok));
                }
                let keep: Vec<ToolResult> = results.into_iter().filter(|r| !cancelled.remove(&r.id)).collect();
                if !keep.is_empty() {
                    out!(p.adapter.tool_results(&keep));
                }
            }
            _ = frame_tick.tick() => {
                if !frame_busy {
                    frame_busy = true;
                    let (src, tx) = (p.frames.clone(), frame_tx.clone());
                    tokio::task::spawn_blocking(move || { let _ = tx.send(src.grab()); });
                }
            }
            frame = frame_rx.recv() => {
                frame_busy = false;
                if let Some(Some(jpeg)) = frame {
                    let h = fnv(&jpeg);
                    // A screen that did not change is not sent again.
                    if h != last_hash {
                        last_hash = h;
                        p.stats.frames.fetch_add(1, Ordering::Relaxed);
                        p.stats.frame_bytes.fetch_add(jpeg.len() as u64, Ordering::Relaxed);
                        out!(p.adapter.frame(&jpeg));
                    }
                }
            }
            _ = housekeeping.tick() => {
                let now_speaking = p.sink.playing();
                if now_speaking != speaking {
                    speaking = now_speaking;
                    let _ = p.events.send(LiveEvent::Speaking { on: speaking });
                }
                if answers_pings && last_heard.elapsed() >= p.opts.ping_every * 3 {
                    return Outcome::Dropped("the live service went quiet".into());
                }
                if last_ping.elapsed() >= p.opts.ping_every {
                    last_ping = Instant::now();
                    match heed(person!(p, muted, meanwhile), tokio::time::timeout(p.opts.send_timeout, ws.send(Message::Ping(Vec::new().into())))).await {
                        Some(Ok(Ok(()))) => {}
                        Some(Ok(Err(e))) => return Outcome::Dropped(e.to_string()),
                        Some(Err(_)) => return Outcome::Dropped("the connection is stuck".into()),
                        None => {
                            bye(&mut ws).await;
                            return Outcome::End(HUNG_UP.into());
                        }
                    }
                }
                if last_sent.elapsed() >= p.opts.keepalive {
                    // Idle sockets get closed by the services: a little silence says we are here.
                    let n = (p.adapter.input_rate() as usize / 25) * 2;
                    out!(p.adapter.audio(&vec![0u8; n]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
