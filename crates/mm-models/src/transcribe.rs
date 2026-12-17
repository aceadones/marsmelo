//! Speech to text through an OpenAI-compatible `/v1/audio/transcriptions` endpoint.
//!
//! This is the alternative to the Mac's own dictation: whisper.cpp's server, faster-whisper
//! (Speaches), LocalAI, LM Studio, or any other server that speaks the same request. Point it at a
//! server on this Mac and the audio never leaves it. The recording itself is made by the voice
//! helper; this module only sends the finished WAV and reads the text back.

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

/// What the server is asked to run when no model is named.
pub const DEFAULT_MODEL: &str = "whisper-1";

/// The address Marsmelo talks to, ending in `/v1`. Accepts `127.0.0.1:8080`, `http://localhost:8000/v1/`
/// and a pasted full `.../v1/audio/transcriptions`.
pub fn api_base(input: &str) -> String {
    let s = input.trim();
    let s = if s.contains("://") { s.to_string() } else { format!("http://{s}") };
    let s = s.trim_end_matches('/');
    let s = s.strip_suffix("/audio/transcriptions").unwrap_or(s).trim_end_matches('/');
    let (scheme, rest) = s.split_once("://").unwrap_or(("http", s));
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let path = path.trim_matches('/');
    if path.is_empty() { format!("{scheme}://{host}/v1") } else { format!("{scheme}://{host}/{path}") }
}

/// A 16-bit mono WAV file from raw samples.
pub fn wav_from_pcm16(samples: &[i16], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + samples.len() * 2);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

/// One second of silence, to check that a server answers at all.
pub fn silence_wav(seconds: u32) -> Vec<u8> {
    wav_from_pcm16(&vec![0i16; (16_000 * seconds) as usize], 16_000)
}

/// A language code for the server from a Mac locale: "en-US" is "en". Empty means "let the server decide".
pub fn language_from_locale(locale: &str) -> Option<String> {
    let l = locale.trim().split(['-', '_']).next().unwrap_or("").to_lowercase();
    (l.len() == 2 || l.len() == 3).then_some(l)
}

fn host_of(base: &str) -> &str {
    base.split("://").nth(1).unwrap_or(base).split('/').next().unwrap_or(base)
}

#[derive(Clone)]
pub struct Transcriber {
    base: String,
    api_key: String,
    model: String,
    language: Option<String>,
    http: reqwest::Client,
}

/// Never prints the key.
impl std::fmt::Debug for Transcriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transcriber").field("base", &self.base).field("model", &self.model).field("has_key", &!self.api_key.is_empty()).finish()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TestReport {
    pub ms: u64,
    /// What the server heard in one second of silence (usually nothing).
    pub text: String,
}

impl Transcriber {
    /// `key` may be empty (local servers need none).
    pub fn new(base_url: &str, model: &str, key: &str, language: Option<String>) -> Self {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(180)).redirect(crate::connect::same_host_redirects()).build().expect("http client");
        Transcriber {
            base: api_base(base_url),
            api_key: key.trim().into(),
            model: if model.trim().is_empty() { DEFAULT_MODEL.into() } else { model.trim().into() },
            language,
            http,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn host(&self) -> &str {
        host_of(&self.base)
    }

    fn body(&self, wav: &[u8], boundary: &str) -> Vec<u8> {
        let mut b: Vec<u8> = Vec::with_capacity(wav.len() + 600);
        let mut field = |name: &str, value: &str| {
            b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        };
        field("model", &self.model);
        field("response_format", "json");
        field("temperature", "0");
        if let Some(l) = &self.language {
            field("language", l);
        }
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
        b.extend_from_slice(wav);
        b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        b
    }

    /// Send a WAV recording and return the text.
    pub async fn transcribe(&self, wav: &[u8]) -> Result<String> {
        let boundary = format!("marsmelo-{:016x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
        let mut rb = self.http.post(format!("{}/audio/transcriptions", self.base)).header("Content-Type", format!("multipart/form-data; boundary={boundary}")).body(self.body(wav, &boundary));
        if !self.api_key.is_empty() {
            rb = rb.bearer_auth(&self.api_key);
        }
        let resp = rb.send().await.map_err(|e| {
            if e.is_timeout() {
                anyhow!("The speech server at {} took too long. A long recording or a big model can need a while: try again, or use a smaller model.", self.host())
            } else if e.is_connect() {
                anyhow!("The speech server at {} is not answering. Start it, or switch back to the Mac's own dictation in Settings.", self.host())
            } else {
                anyhow!("Could not reach the speech server at {}: {e}", self.host())
            }
        })?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if status != 200 {
            bail!("{}", self.explain(status, &text));
        }
        match serde_json::from_str::<Value>(&text) {
            Ok(v) => v["text"].as_str().map(|t| t.trim().to_string()).ok_or_else(|| anyhow!("The speech server at {} answered, but not with text. Is {}/audio/transcriptions the right address?", self.host(), self.base)),
            // Some servers answer plain text whatever was asked.
            Err(_) if !text.trim().is_empty() && !text.trim_start().starts_with('<') => Ok(text.trim().to_string()),
            Err(_) => bail!("The speech server at {} answered with a web page, not text. Check the address.", self.host()),
        }
    }

    fn explain(&self, status: u16, body: &str) -> String {
        let msg: String = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().or_else(|| v["error"].as_str()).or_else(|| v["detail"].as_str()).map(str::to_string))
            .unwrap_or_else(|| body.chars().take(140).collect());
        let host = self.host();
        match status {
            401 | 403 => format!("The speech server at {host} wants a key and rejected the request."),
            404 if msg.to_lowercase().contains("model") => format!("The speech server at {host} has no model called \"{}\". Check the model name in Settings.", self.model),
            404 | 405 => format!("The server at {host} has no speech endpoint at {}/audio/transcriptions. For whisper.cpp, start its server with --inference-path /v1/audio/transcriptions.", self.base),
            413 => format!("The recording is too big for the speech server at {host}."),
            s => format!("The speech server at {host} answered {s}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }),
        }
    }

    /// Send one second of silence: proves the address, the model name and the key work, and times it.
    pub async fn test(&self) -> Result<TestReport> {
        let t = Instant::now();
        let text = self.transcribe(&silence_wav(1)).await?;
        Ok(TestReport { ms: t.elapsed().as_millis() as u64, text })
    }
}

/// A well-known local speech server and how to start it.
#[derive(Clone, Debug, Serialize)]
pub struct Preset {
    pub name: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub how: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "LM Studio", base_url: "http://127.0.0.1:1234/v1", model: "whisper-1", how: "Start LM Studio's server and load a speech model." },
    Preset { name: "whisper.cpp", base_url: "http://127.0.0.1:8080/v1", model: "whisper-1", how: "whisper-server -m ggml-base.en.bin --inference-path /v1/audio/transcriptions" },
    Preset { name: "faster-whisper (Speaches)", base_url: "http://127.0.0.1:8000/v1", model: "Systran/faster-whisper-small", how: "docker run -p 8000:8000 ghcr.io/speaches-ai/speaches:latest-cpu" },
    Preset { name: "LocalAI", base_url: "http://127.0.0.1:8080/v1", model: "whisper-1", how: "local-ai run whisper-base" },
];

#[derive(Clone, Debug, Serialize)]
pub struct PresetStatus {
    #[serde(flatten)]
    pub preset: Preset,
    /// Something answers at this address (it may not be a speech server: press Test to find out).
    pub listening: bool,
}

/// Which of the usual addresses have something listening. Quick; sends nothing but a model-list request.
pub async fn find_presets() -> Vec<PresetStatus> {
    let http = reqwest::Client::builder().connect_timeout(Duration::from_millis(800)).timeout(Duration::from_secs(2)).no_proxy().build().expect("http client");
    let checks = PRESETS.iter().map(|p| {
        let http = http.clone();
        async move { http.get(format!("{}/models", p.base_url)).send().await.is_ok() }
    });
    let found = futures_util::future::join_all(checks).await;
    PRESETS.iter().zip(found).map(|(p, listening)| PresetStatus { preset: p.clone(), listening }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::spawn;
    use serde_json::json;

    #[test]
    fn addresses() {
        assert_eq!(api_base("127.0.0.1:8080"), "http://127.0.0.1:8080/v1");
        assert_eq!(api_base("http://localhost:8000/v1/"), "http://localhost:8000/v1");
        assert_eq!(api_base("http://localhost:8080/v1/audio/transcriptions"), "http://localhost:8080/v1");
        assert_eq!(api_base("https://box.local/whisper"), "https://box.local/whisper");
        assert_eq!(language_from_locale("en-US"), Some("en".into()));
        assert_eq!(language_from_locale("de_DE"), Some("de".into()));
        assert_eq!(language_from_locale(""), None);
    }

    #[test]
    fn wav_header_is_valid() {
        let w = wav_from_pcm16(&[0, 1, -1, 2], 16_000);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 8);
        assert_eq!(w.len(), 44 + 8);
        assert_eq!(silence_wav(1).len(), 44 + 32_000);
    }

    #[tokio::test]
    async fn sends_the_recording_and_reads_the_text() {
        let (base, hits) = spawn(|r| {
            assert_eq!(r.path, "/v1/audio/transcriptions");
            assert!(r.head.contains("multipart/form-data; boundary="), "{}", r.head);
            assert!(!r.head.contains("authorization"));
            for needle in ["name=\"model\"\r\n\r\nwhisper-small", "name=\"language\"\r\n\r\nde", "name=\"file\"; filename=\"speech.wav\"", "RIFF"] {
                assert!(r.body.contains(needle), "missing {needle:?} in {}", r.body.chars().take(300).collect::<String>());
            }
            (200, json!({"text": " Hallo Welt. "}).to_string())
        })
        .await;
        let t = Transcriber::new(&base, "whisper-small", "", Some("de".into()));
        assert_eq!(t.transcribe(&wav_from_pcm16(&[1, 2, 3], 16_000)).await.unwrap(), "Hallo Welt.");
        assert_eq!(hits.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_key_is_sent_only_when_given() {
        let (base, _) = spawn(|r| {
            assert!(r.head.contains("authorization: bearer sk-test"));
            (200, json!({"text": "ok"}).to_string())
        })
        .await;
        assert_eq!(Transcriber::new(&base, "", "sk-test", None).transcribe(&silence_wav(1)).await.unwrap(), "ok");
    }

    #[tokio::test]
    async fn plain_text_replies_are_accepted() {
        let (base, _) = spawn(|_| (200, "hello there\n".into())).await;
        assert_eq!(Transcriber::new(&base, "", "", None).transcribe(&silence_wav(1)).await.unwrap(), "hello there");
    }

    #[tokio::test]
    async fn errors_say_what_to_do() {
        let (base, _) = spawn(|r| match r.body.contains("name=\"model\"\r\n\r\nghost") {
            true => (404, json!({"error": {"message": "model ghost not found"}}).to_string()),
            false => (404, "not found".into()),
        })
        .await;
        let e = Transcriber::new(&base, "", "", None).test().await.unwrap_err().to_string();
        assert!(e.contains("no speech endpoint") && e.contains("--inference-path"), "{e}");
        let e = Transcriber::new(&base, "ghost", "", None).test().await.unwrap_err().to_string();
        assert!(e.contains("no model called \"ghost\""), "{e}");
        let (html, _) = spawn(|_| (200, "<html>hi</html>".into())).await;
        assert!(Transcriber::new(&html, "", "", None).test().await.unwrap_err().to_string().contains("web page"));
        let (nokey, _) = spawn(|_| (401, "{}".into())).await;
        assert!(Transcriber::new(&nokey, "", "", None).test().await.unwrap_err().to_string().contains("wants a key"));
        let dead = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        let e = Transcriber::new(&dead, "", "", None).test().await.unwrap_err().to_string();
        assert!(e.contains("is not answering") && e.contains("dictation"), "{e}");
    }

    #[tokio::test]
    async fn the_test_reports_time_and_text() {
        let (base, _) = spawn(|_| (200, json!({"text": ""}).to_string())).await;
        let r = Transcriber::new(&base, "", "", None).test().await.unwrap();
        assert!(r.text.is_empty() && r.ms < 5000);
    }
}
