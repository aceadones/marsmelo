//! Microphone capture and speaker playback through CoreAudio (cpal). cpal streams are not `Send`
//! on macOS, so each one lives on its own thread until it is dropped.
//!
//! * [`Mic::start`] delivers 40 ms chunks of 16-bit mono PCM at the rate the live service wants.
//! * [`Speaker::start`] plays the model's PCM, can drop what is queued (barge-in) and says how
//!   much of the current reply was actually heard.

use crate::resample::{Resampler, f32_to_i16_le, i16_le_to_f32};
use crate::session::AudioSink;
use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Length of each mic chunk sent on.
pub const CHUNK_MS: u32 = 40;

// ------------------------------------------------------------------ microphone

pub struct Mic {
    stop: Arc<AtomicBool>,
    /// True once any non-zero sample was heard. macOS hands a denied microphone all zeros.
    heard_anything: Arc<AtomicBool>,
    pub device_name: String,
}

impl Mic {
    /// Open the default input. Chunks arrive on the returned receiver as 16-bit LE mono PCM at `rate`.
    pub fn start(rate: u32) -> Result<(Mic, mpsc::UnboundedReceiver<Vec<u8>>)> {
        let (tx, rx) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let heard = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<String>>();
        let (stop2, heard2) = (stop.clone(), heard.clone());
        std::thread::Builder::new().name("marsmelo-live-mic".into()).spawn(move || {
            match build_input(rate, tx, heard2) {
                Ok((stream, name)) => {
                    let _ = ready_tx.send(Ok(name));
                    while !stop2.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
        let name = ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("The microphone did not start."))??;
        Ok((Mic { stop, heard_anything: heard, device_name: name }, rx))
    }

    pub fn heard_anything(&self) -> bool {
        self.heard_anything.load(Ordering::SeqCst)
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn build_input(rate: u32, tx: mpsc::UnboundedSender<Vec<u8>>, heard: Arc<AtomicBool>) -> Result<(cpal::Stream, String)> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or_else(|| anyhow!("No microphone found."))?;
    let name = device.name().unwrap_or_else(|_| "microphone".into());
    let cfg = device.default_input_config().map_err(|e| anyhow!("Could not read the microphone settings: {e}"))?;
    let (channels, from) = (cfg.channels() as usize, cfg.sample_rate().0);
    let fmt = cfg.sample_format();
    let cfg: cpal::StreamConfig = cfg.into();
    let stream = match fmt {
        SampleFormat::F32 => input_stream::<f32>(&device, &cfg, channels, from, rate, tx, heard),
        SampleFormat::I16 => input_stream::<i16>(&device, &cfg, channels, from, rate, tx, heard),
        SampleFormat::U16 => input_stream::<u16>(&device, &cfg, channels, from, rate, tx, heard),
        other => Err(anyhow!("Unsupported microphone format {other:?}")),
    }?;
    stream.play().map_err(|e| anyhow!("Could not start the microphone: {e}"))?;
    Ok((stream, name))
}

fn input_stream<T>(device: &cpal::Device, cfg: &cpal::StreamConfig, channels: usize, from: u32, to: u32, tx: mpsc::UnboundedSender<Vec<u8>>, heard: Arc<AtomicBool>) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut rs = Resampler::new(from, to);
    let chunk = (to * CHUNK_MS / 1000) as usize;
    let mut pending: Vec<f32> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    let mut out: Vec<f32> = Vec::new();
    device
        .build_input_stream(
            cfg,
            move |data: &[T], _| {
                mono.clear();
                for frame in data.chunks(channels.max(1)) {
                    let sum: f32 = frame.iter().map(|s| s.to_sample::<f32>()).sum();
                    mono.push(sum / frame.len() as f32);
                }
                if !heard.load(Ordering::Relaxed) && mono.iter().any(|s| *s != 0.0) {
                    heard.store(true, Ordering::Relaxed);
                }
                out.clear();
                rs.process(&mono, &mut out);
                pending.extend_from_slice(&out);
                while pending.len() >= chunk {
                    let rest = pending.split_off(chunk);
                    let bytes = f32_to_i16_le(&pending);
                    pending = rest;
                    if tx.send(bytes).is_err() {
                        return;
                    }
                }
            },
            |e| eprintln!("marsmelo live mic: {e}"),
            None,
        )
        .map_err(|e| anyhow!("Could not open the microphone: {e}"))
}

// ------------------------------------------------------------------ speaker

struct Shared {
    queue: VecDeque<f32>,
    rs: Resampler,
    played: u64,
    device_rate: u32,
    idle_since: Option<Instant>,
    last_sound: Option<Instant>,
}

pub struct Speaker {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    tail: Duration,
    queued_total: AtomicU64,
}

impl Speaker {
    /// Open the default output for audio arriving at `rate`. `tail` is how long after the last
    /// sound the speaker still counts as playing (room echo).
    pub fn start(rate: u32, tail: Duration) -> Result<Speaker> {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<Arc<Mutex<Shared>>>>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::Builder::new().name("marsmelo-live-speaker".into()).spawn(move || match build_output(rate) {
            Ok((stream, shared)) => {
                let _ = ready_tx.send(Ok(shared));
                while !stop2.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        })?;
        let shared = ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("The speakers did not start."))??;
        Ok(Speaker { shared, stop, tail, queued_total: AtomicU64::new(0) })
    }

    pub fn queued_ms(&self) -> u64 {
        let s = self.shared.lock().unwrap();
        s.queue.len() as u64 * 1000 / s.device_rate.max(1) as u64
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl AudioSink for Speaker {
    fn play(&self, pcm: &[u8]) {
        let mut out = Vec::new();
        let mut s = self.shared.lock().unwrap();
        s.rs.process(&i16_le_to_f32(pcm), &mut out);
        s.queue.extend(out);
        self.queued_total.fetch_add(pcm.len() as u64, Ordering::Relaxed);
    }
    fn flush(&self) {
        let mut s = self.shared.lock().unwrap();
        s.queue.clear();
        s.played = 0;
        s.idle_since = None;
    }
    fn playing(&self) -> bool {
        let s = self.shared.lock().unwrap();
        !s.queue.is_empty() || s.last_sound.is_some_and(|t| t.elapsed() < self.tail)
    }
    fn played_ms(&self) -> u64 {
        let s = self.shared.lock().unwrap();
        s.played * 1000 / s.device_rate.max(1) as u64
    }
}

fn build_output(rate: u32) -> Result<(cpal::Stream, Arc<Mutex<Shared>>)> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| anyhow!("No speakers found."))?;
    let cfg = device.default_output_config().map_err(|e| anyhow!("Could not read the speaker settings: {e}"))?;
    let (channels, device_rate) = (cfg.channels() as usize, cfg.sample_rate().0);
    let fmt = cfg.sample_format();
    let cfg: cpal::StreamConfig = cfg.into();
    let shared = Arc::new(Mutex::new(Shared { queue: VecDeque::new(), rs: Resampler::new(rate, device_rate), played: 0, device_rate, idle_since: None, last_sound: None }));
    let stream = match fmt {
        SampleFormat::F32 => output_stream::<f32>(&device, &cfg, channels, shared.clone()),
        SampleFormat::I16 => output_stream::<i16>(&device, &cfg, channels, shared.clone()),
        SampleFormat::U16 => output_stream::<u16>(&device, &cfg, channels, shared.clone()),
        other => Err(anyhow!("Unsupported speaker format {other:?}")),
    }?;
    stream.play().map_err(|e| anyhow!("Could not start the speakers: {e}"))?;
    Ok((stream, shared))
}

fn output_stream<T>(device: &cpal::Device, cfg: &cpal::StreamConfig, channels: usize, shared: Arc<Mutex<Shared>>) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            cfg,
            move |data: &mut [T], _| {
                // Never wait on the lock inside the audio callback: a missed turn is a blip of silence.
                let Ok(mut s) = shared.try_lock() else {
                    data.fill(T::EQUILIBRIUM);
                    return;
                };
                let mut gave_sound = false;
                for frame in data.chunks_mut(channels.max(1)) {
                    let v = match s.queue.pop_front() {
                        Some(v) => {
                            s.played += 1;
                            gave_sound = true;
                            v
                        }
                        None => 0.0,
                    };
                    let t = T::from_sample(v);
                    frame.fill(t);
                }
                let now = Instant::now();
                if gave_sound {
                    s.last_sound = Some(now);
                    s.idle_since = None;
                } else {
                    // A reply that is over starts its clock again at the next one.
                    let since = *s.idle_since.get_or_insert(now);
                    if now.duration_since(since) > Duration::from_millis(300) {
                        s.played = 0;
                    }
                }
            },
            |e| eprintln!("marsmelo live speaker: {e}"),
            None,
        )
        .map_err(|e| anyhow!("Could not open the speakers: {e}"))
}
