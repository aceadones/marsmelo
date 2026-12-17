//! Speech to text through an OpenAI-compatible server instead of the Mac's own dictation.
//!
//! The voice helper records a WAV file; [`Runtime::transcribe_wav`] sends it to the server named in
//! Settings. The request goes through the same privacy check as model requests: it is logged (kind
//! "audio", never the content) and, with Local only on, refused unless the server is on this Mac.

use crate::{Runtime, Settings, privacy};
use anyhow::{Result, bail};
use mm_models::transcribe::{Transcriber, api_base, language_from_locale};

/// Words for the person when a speech server address is missing.
pub const NO_ADDRESS: &str = "No speech server address is set. Add one in Settings, Voice, or switch back to the Mac's own dictation.";

impl Settings {
    /// Dictation goes to a speech server instead of the Mac.
    pub fn stt_uses_server(&self) -> bool {
        self.stt_provider == "server"
    }

    /// The speech client for these settings, with `locale` (like "en-US") as the language hint.
    pub fn transcriber(&self, locale: &str) -> Result<Transcriber> {
        if self.stt_base_url.trim().is_empty() {
            bail!("{NO_ADDRESS}");
        }
        let lang = language_from_locale(if locale.trim().is_empty() { &self.voice_locale } else { locale });
        Ok(Transcriber::new(&self.stt_base_url, &self.stt_model, "", lang))
    }
}

impl Runtime {
    /// Turn a recording into text with the speech server from Settings. `locale` (like "en-US", or empty)
    /// is the language hint.
    pub async fn transcribe_wav(&self, wav: &[u8], locale: &str) -> Result<String> {
        let s = self.settings();
        let t = s.transcriber(locale)?;
        self.guard_speech(&s, wav.len())?;
        t.transcribe(wav).await
    }

    /// Log (and, with Local only on, possibly refuse) one upload of audio to the speech server.
    pub fn guard_speech(&self, s: &Settings, bytes: usize) -> Result<()> {
        let host = crate::rules::host_of(&api_base(&s.stt_base_url)).unwrap_or_default();
        self.guard_request("Speech server", &host, &s.stt_model, bytes, &["audio"])
    }
}

/// Where dictation goes, for the privacy page: `{provider, host, local}`.
pub fn endpoint_json(s: &Settings) -> serde_json::Value {
    if s.stt_uses_server() {
        let host = crate::rules::host_of(&api_base(&s.stt_base_url)).unwrap_or_default();
        serde_json::json!({"provider": "Speech server", "host": host, "local": privacy::is_local_host(&host), "on_mac": false})
    } else {
        serde_json::json!({"provider": "Mac dictation", "host": "", "local": true, "on_mac": true})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Fake speech server: answers every request with `{"text": ...}` and counts them.
    fn fake_server(text: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n2 = n.clone();
        std::thread::spawn(move || {
            for mut sock in l.incoming().flatten() {
                let mut buf = vec![0u8; 1 << 16];
                let mut got = 0;
                // Read until the whole request (headers + declared body) has arrived.
                loop {
                    let k = sock.read(&mut buf[got..]).unwrap_or(0);
                    if k == 0 {
                        break;
                    }
                    got += k;
                    let head = String::from_utf8_lossy(&buf[..got]).to_lowercase();
                    if let Some(p) = head.find("\r\n\r\n") {
                        let len = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                        if got >= p + 4 + len {
                            break;
                        }
                    }
                }
                n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let body = format!("{{\"text\":\"{text}\"}}");
                let _ = write!(sock, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (format!("http://{addr}/v1"), n)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn transcribes_through_the_server_and_logs_audio() {
        let rt = Runtime::open_in_memory().unwrap();
        let (url, hits) = fake_server("open safari");
        let mut s = rt.settings();
        s.stt_provider = "server".into();
        s.stt_base_url = url;
        rt.save_settings(&s).unwrap();
        let wav = mm_models::transcribe::silence_wav(1);
        assert_eq!(rt.transcribe_wav(&wav, "").await.unwrap(), "open safari");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let log = rt.store.list_model_requests(10).unwrap();
        assert_eq!((log.len(), log[0].kinds.as_str(), log[0].provider.as_str(), log[0].local, log[0].blocked), (1, "audio", "Speech server", true, false));
        assert_eq!(log[0].host, "127.0.0.1");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn local_only_refuses_a_speech_server_off_this_mac() {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        s.stt_provider = "server".into();
        s.stt_base_url = "https://stt.example.com/v1".into();
        s.local_only = true;
        rt.save_settings(&s).unwrap();
        let e = rt.transcribe_wav(&mm_models::transcribe::silence_wav(1), "").await.unwrap_err().to_string();
        assert!(e.contains("Local only is on") && e.contains("stt.example.com"), "{e}");
        let log = rt.store.list_model_requests(10).unwrap();
        assert!(log[0].blocked && !log[0].local);
        // The same server on this Mac is fine with Local only on.
        let (url, _) = fake_server("hi");
        s.stt_base_url = url;
        rt.save_settings(&s).unwrap();
        assert_eq!(rt.transcribe_wav(&mm_models::transcribe::silence_wav(1), "").await.unwrap(), "hi");
    }

    #[test]
    fn settings_and_the_privacy_line() {
        let mut s = Settings::default();
        assert!(!s.stt_uses_server() && endpoint_json(&s)["on_mac"] == true);
        assert!(s.transcriber("").unwrap_err().to_string().contains("No speech server address"));
        s.stt_provider = "server".into();
        s.stt_base_url = "localhost:8000".into();
        s.voice_locale = "de-DE".into();
        let t = s.transcriber("").unwrap();
        assert_eq!(t.base_url(), "http://localhost:8000/v1");
        let e = endpoint_json(&s);
        assert_eq!((e["host"].as_str(), e["local"].as_bool()), (Some("localhost"), Some(true)));
    }
}
