//! OpenRouter's realtime alpha endpoint: `wss://openrouter.ai/api/alpha/realtime?model=<vendor>/<model>`
//! with a bearer key. The events are OpenAI Realtime's, so the codec is shared with
//! [`crate::openai::OpenAiAdapter`]; what differs is the address, the model names
//! (`openai/gpt-realtime-2.1`, `google/gemini-live-1`, ...), input transcription (refused on most
//! models) and a few extra events (`openrouter.keepalive`, `openrouter.tool_call.cancelled`).
//! Alpha: access is limited to accounts OpenRouter enabled, so a 403 at connect is explained.

use crate::adapter::Adapter;
use crate::openai::{Flavor, OpenAiAdapter};
use crate::types::*;
use serde_json::Value;
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "openai/gpt-realtime-2.1";
const URL: &str = "wss://openrouter.ai/api/alpha/realtime";

pub struct OpenRouterAdapter {
    inner: OpenAiAdapter,
}

impl OpenRouterAdapter {
    pub fn new(key: impl Into<String>, model: Option<&str>) -> Self {
        let model = model.map(str::trim).filter(|m| !m.is_empty()).unwrap_or(DEFAULT_MODEL);
        OpenRouterAdapter { inner: OpenAiAdapter::build(Flavor::OpenRouter, key.into(), URL.into(), model) }
    }
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.inner = self.inner.with_url(url);
        self
    }
}

impl Adapter for OpenRouterAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenRouter
    }
    fn connect_info(&self) -> ConnectInfo {
        self.inner.connect_info()
    }
    fn input_rate(&self) -> u32 {
        self.inner.input_rate()
    }
    fn output_rate(&self) -> u32 {
        self.inner.output_rate()
    }
    fn frame_every(&self) -> Duration {
        self.inner.frame_every()
    }
    fn reset(&mut self) {
        self.inner.reset()
    }
    fn setup(&mut self, cfg: &SessionConfig, resume: Option<&str>) -> Vec<Value> {
        self.inner.setup(cfg, resume)
    }
    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        self.inner.audio(pcm)
    }
    fn audio_end(&mut self) -> Vec<Value> {
        self.inner.audio_end()
    }
    fn frame(&mut self, jpeg: &[u8]) -> Vec<Value> {
        self.inner.frame(jpeg)
    }
    fn text(&mut self, text: &str) -> Vec<Value> {
        self.inner.text(text)
    }
    fn tool_results(&mut self, results: &[ToolResult]) -> Vec<Value> {
        self.inner.tool_results(results)
    }
    fn barge_in(&mut self, played_ms: u64) -> Vec<Value> {
        self.inner.barge_in(played_ms)
    }
    fn decode(&mut self, msg: &Value) -> Vec<Incoming> {
        if msg["type"].as_str() == Some("openrouter.keepalive") {
            return vec![];
        }
        // A connect that OpenRouter refuses reports its reason as an error event.
        let mut out = self.inner.decode(msg);
        for i in &mut out {
            if let Incoming::Error { message, .. } = i
                && message.to_lowercase().contains("alpha")
            {
                message.push_str(" (OpenRouter realtime is an alpha: your account may need access.)");
            }
        }
        out
    }
}

/// A plain-words reason for an HTTP status at connect time.
pub fn connect_failure(status: u16) -> String {
    match status {
        401 => "OpenRouter did not accept this key.".into(),
        402 => "Your OpenRouter balance is too low for a live session (it holds about $0.50 per session).".into(),
        403 => "OpenRouter realtime is an alpha and this key has no access to it yet.".into(),
        429 => "OpenRouter says too many sessions or connections. Wait a minute and try again.".into(),
        s => format!("OpenRouter refused the connection (HTTP {s})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> SessionConfig {
        SessionConfig { system: "s".into(), tools: vec![], model: None, voice: None }
    }

    #[test]
    fn connects_to_the_alpha_endpoint_with_a_vendor_prefixed_model() {
        let c = OpenRouterAdapter::new("or-key", None).connect_info();
        assert_eq!(c.url, "wss://openrouter.ai/api/alpha/realtime?model=openai/gpt-realtime-2.1");
        assert_eq!(c.headers[0].1, "Bearer or-key");
        assert!(OpenRouterAdapter::new("k", Some("google/gemini-live-1")).connect_info().url.ends_with("model=google/gemini-live-1"));
    }

    #[test]
    fn it_asks_for_no_input_transcription() {
        let m = OpenRouterAdapter::new("k", None).setup(&cfg(), None);
        assert!(m[0]["session"]["audio"]["input"].get("transcription").is_none());
        assert_eq!(m[0]["session"]["audio"]["output"]["voice"], "marin");
        // A Gemini model behind OpenRouter must not be given an OpenAI voice.
        let g = OpenRouterAdapter::new("k", Some("google/gemini-live-1")).setup(&cfg(), None);
        assert!(g[0]["session"]["audio"]["output"].get("voice").is_none());
    }

    #[test]
    fn gemini_behind_it_gets_no_response_create_and_no_truncate() {
        let mut a = OpenRouterAdapter::new("k", Some("google/gemini-live-1"));
        let r = a.tool_results(&[ToolResult { id: "c".into(), name: "n".into(), ok: true, text: "t".into() }]);
        assert_eq!(r.len(), 1);
        a.decode(&json!({"type": "response.output_audio.delta", "item_id": "i", "delta": "AAAA"}));
        assert!(a.barge_in(100).is_empty());
        let mut o = OpenRouterAdapter::new("k", None);
        assert_eq!(o.tool_results(&[ToolResult { id: "c".into(), name: "n".into(), ok: true, text: "t".into() }]).len(), 2);
    }

    #[test]
    fn keepalives_and_cancellations() {
        let mut a = OpenRouterAdapter::new("k", None);
        assert!(a.decode(&json!({"type": "openrouter.keepalive"})).is_empty());
        assert_eq!(a.decode(&json!({"type": "openrouter.tool_call.cancelled", "call_ids": ["c1", "c2"]})), vec![Incoming::ToolCancelled(vec!["c1".into(), "c2".into()])]);
        assert_eq!(a.kind(), ProviderKind::OpenRouter);
    }

    #[test]
    fn connect_refusals_are_explained() {
        assert!(connect_failure(403).contains("alpha"));
        assert!(connect_failure(402).contains("balance"));
    }
}
