//! OpenAI Realtime over WebSocket (`wss://api.openai.com/v1/realtime?model=...`, bearer key).
//! The same event vocabulary is spoken by OpenRouter's realtime alpha endpoint, so
//! [`OpenAiAdapter`] carries both; [`crate::openrouter::OpenRouterAdapter`] is the OpenRouter face of it.
//!
//! Audio is 24 kHz 16-bit PCM both ways. Screen frames are `input_image` items (the service has no
//! video stream): each new frame replaces the previous one so the conversation holds only one image.
//! Function calls are collected at `response.done` and run only if that response finished (an
//! interrupted response ends as `cancelled`, and its calls must not run).

use crate::adapter::*;
use crate::types::*;
use serde_json::{Value, json};
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "gpt-realtime-2.1";
const OPENAI_URL: &str = "wss://api.openai.com/v1/realtime";
const RATE: u32 = 24_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Direct,
    OpenRouter,
}

pub struct OpenAiAdapter {
    flavor: Flavor,
    key: String,
    base_url: String,
    model: String,
    // Per connection:
    item_id: Option<String>,
    received_ms: u64,
    frame_no: u64,
    frame_event: Option<String>,
    frames_off: bool,
}

impl OpenAiAdapter {
    pub fn new(key: impl Into<String>, model: Option<&str>) -> Self {
        Self::build(Flavor::Direct, key.into(), OPENAI_URL.into(), model.filter(|m| !m.trim().is_empty()).unwrap_or(DEFAULT_MODEL))
    }
    pub(crate) fn build(flavor: Flavor, key: String, base_url: String, model: &str) -> Self {
        OpenAiAdapter { flavor, key, base_url, model: model.trim().to_string(), item_id: None, received_ms: 0, frame_no: 0, frame_event: None, frames_off: false }
    }
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }
    pub fn flavor(&self) -> Flavor {
        self.flavor
    }
    /// Does this connection reach a real OpenAI model (not Gemini or another vendor behind OpenRouter)?
    fn openai_model(&self) -> bool {
        self.flavor == Flavor::Direct || self.model.starts_with("openai/")
    }
    /// Gemini behind OpenRouter answers tool results without `response.create`, and cannot cancel or truncate.
    fn gemini_behind(&self) -> bool {
        self.flavor == Flavor::OpenRouter && self.model.starts_with("google/")
    }
    pub fn frames_disabled(&self) -> bool {
        self.frames_off
    }

    pub(crate) fn url_with_model(&self) -> String {
        let sep = if self.base_url.contains('?') { '&' } else { '?' };
        format!("{}{sep}model={}", self.base_url, self.model)
    }
}

fn benign(code: &str) -> bool {
    matches!(code, "response_cancel_not_active" | "item_truncate_invalid_item_id" | "item_delete_invalid_item_id" | "session_option_ignored" | "conversation_already_has_active_response")
}

fn fatal_code(code: &str) -> bool {
    matches!(code, "invalid_api_key" | "client_frame_rejected" | "budget_exhausted" | "access_revoked" | "insufficient_quota" | "session_already_configured")
}

impl Adapter for OpenAiAdapter {
    fn kind(&self) -> ProviderKind {
        match self.flavor {
            Flavor::Direct => ProviderKind::OpenAi,
            Flavor::OpenRouter => ProviderKind::OpenRouter,
        }
    }
    fn connect_info(&self) -> ConnectInfo {
        ConnectInfo { url: self.url_with_model(), headers: vec![("Authorization".into(), format!("Bearer {}", self.key))] }
    }
    fn input_rate(&self) -> u32 {
        RATE
    }
    fn output_rate(&self) -> u32 {
        RATE
    }
    fn frame_every(&self) -> Duration {
        // Every frame is an image the model reads: slower than Gemini's stream.
        Duration::from_secs(3)
    }
    fn reset(&mut self) {
        self.item_id = None;
        self.received_ms = 0;
        self.frame_event = None;
        // `frame_no` keeps counting and `frames_off` stays: both are about the whole session.
    }

    fn setup(&mut self, cfg: &SessionConfig, _resume: Option<&str>) -> Vec<Value> {
        let mut input = json!({
            "format": {"type": "audio/pcm", "rate": RATE},
            "turn_detection": {"type": "server_vad", "create_response": true, "interrupt_response": true},
        });
        // OpenRouter refuses input transcription on most models; OpenAI direct supports it.
        if self.flavor == Flavor::Direct {
            input["transcription"] = json!({"model": "gpt-4o-mini-transcribe"});
        }
        let mut output = json!({"format": {"type": "audio/pcm", "rate": RATE}});
        match cfg.voice.as_deref().filter(|v| !v.is_empty()) {
            Some(v) => output["voice"] = json!(v),
            None if self.openai_model() => output["voice"] = json!("marin"),
            None => {}
        }
        let mut session = json!({
            "type": "realtime",
            "instructions": cfg.system,
            "output_modalities": ["audio"],
            "audio": {"input": input, "output": output},
        });
        if !cfg.tools.is_empty() {
            session["tools"] = Value::Array(
                cfg.tools.iter().map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.parameters})).collect(),
            );
            session["tool_choice"] = json!("auto");
        }
        vec![json!({"type": "session.update", "session": session})]
    }

    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        vec![json!({"type": "input_audio_buffer.append", "audio": b64(pcm)})]
    }
    fn audio_end(&mut self) -> Vec<Value> {
        // Server VAD ends turns by itself; a pause needs no message.
        vec![]
    }
    fn frame(&mut self, jpeg: &[u8]) -> Vec<Value> {
        if self.frames_off {
            return vec![];
        }
        self.frame_no += 1;
        let id = format!("frame_{}", self.frame_no);
        self.frame_event = Some(id.clone());
        let mut out = vec![json!({
            "type": "conversation.item.create",
            "event_id": id,
            "item": {"id": id, "type": "message", "role": "user",
                     "content": [{"type": "input_image", "image_url": format!("data:image/jpeg;base64,{}", b64(jpeg)), "detail": "auto"}]},
        })];
        if self.frame_no > 1 {
            out.push(json!({"type": "conversation.item.delete", "item_id": format!("frame_{}", self.frame_no - 1)}));
        }
        out
    }
    fn text(&mut self, text: &str) -> Vec<Value> {
        vec![
            json!({"type": "conversation.item.create", "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}}),
            json!({"type": "response.create"}),
        ]
    }
    fn tool_results(&mut self, results: &[ToolResult]) -> Vec<Value> {
        let mut out: Vec<Value> = results
            .iter()
            .map(|r| {
                let output = if r.ok { json!({"output": r.text}) } else { json!({"error": r.text}) };
                json!({"type": "conversation.item.create", "item": {"type": "function_call_output", "call_id": r.id, "output": output.to_string()}})
            })
            .collect();
        if !self.gemini_behind() {
            out.push(json!({"type": "response.create"}));
        }
        out
    }
    fn barge_in(&mut self, played_ms: u64) -> Vec<Value> {
        let Some(item) = self.item_id.take() else { return vec![] };
        let heard = played_ms.min(self.received_ms);
        self.received_ms = 0;
        if !self.openai_model() {
            return vec![];
        }
        // Keep in the conversation only the part of the reply the person actually heard.
        vec![json!({"type": "conversation.item.truncate", "item_id": item, "content_index": 0, "audio_end_ms": heard})]
    }

    fn decode(&mut self, msg: &Value) -> Vec<Incoming> {
        let kind = msg["type"].as_str().unwrap_or("");
        match kind {
            "session.updated" => vec![Incoming::Ready],
            "response.created" => {
                self.received_ms = 0;
                vec![]
            }
            "response.output_audio.delta" | "response.audio.delta" => {
                let Some(pcm) = msg["delta"].as_str().and_then(unb64) else { return vec![] };
                if let Some(id) = msg["item_id"].as_str() {
                    if self.item_id.as_deref() != Some(id) {
                        self.received_ms = 0;
                    }
                    self.item_id = Some(id.to_string());
                }
                self.received_ms += pcm.len() as u64 / 2 * 1000 / RATE as u64;
                vec![Incoming::Audio(pcm)]
            }
            "response.output_audio_transcript.delta" | "response.audio_transcript.delta" => {
                msg["delta"].as_str().filter(|t| !t.is_empty()).map(|t| vec![Incoming::ModelText(t.to_string())]).unwrap_or_default()
            }
            "conversation.item.input_audio_transcription.completed" => {
                msg["transcript"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| vec![Incoming::UserText(t.to_string())]).unwrap_or_default()
            }
            "input_audio_buffer.speech_started" => vec![Incoming::Interrupted],
            "response.done" => {
                let r = &msg["response"];
                let completed = r["status"].as_str().is_none_or(|s| s == "completed");
                let calls: Vec<ToolCallReq> = r["output"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter(|i| i["type"] == "function_call")
                            .filter_map(|i| {
                                Some(ToolCallReq {
                                    id: i["call_id"].as_str()?.to_string(),
                                    name: i["name"].as_str()?.to_string(),
                                    args: args_value(&i["arguments"]),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if completed && !calls.is_empty() {
                    vec![Incoming::ToolCalls(calls)]
                } else {
                    vec![Incoming::TurnComplete]
                }
            }
            "openrouter.tool_call.cancelled" => {
                let ids = msg["call_ids"].as_array().map(|a| a.iter().filter_map(|i| i.as_str().map(String::from)).collect()).unwrap_or_default();
                vec![Incoming::ToolCancelled(ids)]
            }
            "error" => {
                let e = &msg["error"];
                let code = e["code"].as_str().unwrap_or("");
                if benign(code) {
                    return vec![];
                }
                // The service refused the screen frame (the model takes no images): stop sending them.
                let for_frame = e["event_id"].as_str().is_some_and(|id| Some(id) == self.frame_event.as_deref());
                if for_frame {
                    self.frames_off = true;
                    return vec![];
                }
                let message = e["message"].as_str().unwrap_or("The live service reported an error.").to_string();
                vec![Incoming::Error { message, fatal: fatal_code(code) }]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SessionConfig {
        SessionConfig {
            system: "Be brief.".into(),
            tools: vec![ToolDecl { name: "press".into(), description: "Press".into(), parameters: json!({"type": "object", "properties": {"id": {"type": "integer"}}, "required": ["id"]}) }],
            model: None,
            voice: None,
        }
    }

    #[test]
    fn connects_with_a_bearer_header_and_the_model_in_the_url() {
        let c = OpenAiAdapter::new("sk-test", None).connect_info();
        assert_eq!(c.url, "wss://api.openai.com/v1/realtime?model=gpt-realtime-2.1");
        assert_eq!(c.headers, vec![("Authorization".to_string(), "Bearer sk-test".to_string())]);
        assert!(OpenAiAdapter::new("k", Some("gpt-realtime-2.1-mini")).connect_info().url.ends_with("model=gpt-realtime-2.1-mini"));
    }

    #[test]
    fn setup_is_one_session_update_with_audio_vad_tools_and_transcription() {
        let m = OpenAiAdapter::new("k", None).setup(&cfg(), None);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0]["type"], "session.update");
        let s = &m[0]["session"];
        assert_eq!(s["type"], "realtime");
        assert_eq!(s["output_modalities"][0], "audio");
        assert_eq!(s["audio"]["input"]["format"], json!({"type": "audio/pcm", "rate": 24000}));
        assert_eq!(s["audio"]["input"]["turn_detection"]["type"], "server_vad");
        assert_eq!(s["audio"]["input"]["turn_detection"]["interrupt_response"], true);
        assert_eq!(s["audio"]["input"]["transcription"]["model"], "gpt-4o-mini-transcribe");
        assert_eq!(s["audio"]["output"]["voice"], "marin");
        assert_eq!(s["tools"][0]["type"], "function");
        assert_eq!(s["tools"][0]["name"], "press");
        assert_eq!(s["tool_choice"], "auto");
        assert_eq!(s["instructions"], "Be brief.");
    }

    #[test]
    fn audio_and_text_messages() {
        let mut a = OpenAiAdapter::new("k", None);
        let m = a.audio(&[1, 2, 3, 4]);
        assert_eq!(m[0]["type"], "input_audio_buffer.append");
        assert_eq!(m[0]["audio"], "AQIDBA==");
        assert!(a.audio_end().is_empty());
        let t = a.text("hello");
        assert_eq!(t[0]["item"]["content"][0]["text"], "hello");
        assert_eq!(t[1]["type"], "response.create");
    }

    #[test]
    fn a_frame_replaces_the_one_before_it() {
        let mut a = OpenAiAdapter::new("k", None);
        let f1 = a.frame(&[1, 2, 3]);
        assert_eq!(f1.len(), 1);
        assert_eq!(f1[0]["item"]["id"], "frame_1");
        assert!(f1[0]["item"]["content"][0]["image_url"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
        let f2 = a.frame(&[4, 5, 6]);
        assert_eq!(f2[0]["item"]["id"], "frame_2");
        assert_eq!(f2[1], json!({"type": "conversation.item.delete", "item_id": "frame_1"}));
    }

    #[test]
    fn a_refused_frame_turns_frames_off_quietly() {
        let mut a = OpenAiAdapter::new("k", None);
        a.frame(&[1]);
        let out = a.decode(&json!({"type": "error", "error": {"type": "invalid_request_error", "code": "unsupported_option", "message": "no images", "event_id": "frame_1"}}));
        assert!(out.is_empty());
        assert!(a.frames_disabled());
        assert!(a.frame(&[2]).is_empty());
        // Other errors still come through.
        let other = a.decode(&json!({"type": "error", "error": {"code": "x", "message": "boom"}}));
        assert_eq!(other, vec![Incoming::Error { message: "boom".into(), fatal: false }]);
    }

    #[test]
    fn audio_deltas_decode_and_track_the_playing_item() {
        let mut a = OpenAiAdapter::new("k", None);
        assert_eq!(a.decode(&json!({"type": "session.updated"})), vec![Incoming::Ready]);
        // 4800 samples = 200 ms at 24 kHz.
        let pcm = vec![0u8; 9600];
        let d = json!({"type": "response.output_audio.delta", "item_id": "item_7", "content_index": 0, "delta": b64(&pcm)});
        assert_eq!(a.decode(&d), vec![Incoming::Audio(pcm.clone())]);
        a.decode(&d);
        // The person heard 300 ms of the 400 ms that arrived.
        let t = a.barge_in(300);
        assert_eq!(t, vec![json!({"type": "conversation.item.truncate", "item_id": "item_7", "content_index": 0, "audio_end_ms": 300})]);
        // Nothing to cut twice.
        assert!(a.barge_in(300).is_empty());
        // Cannot claim more than arrived.
        a.decode(&d);
        assert_eq!(a.barge_in(9_999)[0]["audio_end_ms"], 200);
    }

    #[test]
    fn transcripts_and_speech_started_decode() {
        let mut a = OpenAiAdapter::new("k", None);
        assert_eq!(a.decode(&json!({"type": "response.output_audio_transcript.delta", "delta": "Sure"})), vec![Incoming::ModelText("Sure".into())]);
        assert_eq!(
            a.decode(&json!({"type": "conversation.item.input_audio_transcription.completed", "transcript": " open mail \n"})),
            vec![Incoming::UserText("open mail".into())]
        );
        assert_eq!(a.decode(&json!({"type": "input_audio_buffer.speech_started", "audio_start_ms": 10})), vec![Incoming::Interrupted]);
        assert!(a.decode(&json!({"type": "rate_limits.updated"})).is_empty());
    }

    #[test]
    fn function_calls_run_only_when_the_response_completed() {
        let mut a = OpenAiAdapter::new("k", None);
        let item = json!({"type": "function_call", "call_id": "call_1", "name": "press", "arguments": "{\"id\": 4}"});
        let done = json!({"type": "response.done", "response": {"status": "completed", "output": [item.clone()]}});
        let Incoming::ToolCalls(c) = &a.decode(&done)[0] else { panic!() };
        assert_eq!((c[0].id.as_str(), c[0].name.as_str(), c[0].args["id"].as_i64()), ("call_1", "press", Some(4)));
        let cancelled = json!({"type": "response.done", "response": {"status": "cancelled", "output": [item]}});
        assert_eq!(a.decode(&cancelled), vec![Incoming::TurnComplete]);
        assert_eq!(a.decode(&json!({"type": "response.done", "response": {"status": "completed", "output": []}})), vec![Incoming::TurnComplete]);
    }

    #[test]
    fn results_are_returned_then_the_model_is_asked_to_continue() {
        let mut a = OpenAiAdapter::new("k", None);
        let m = a.tool_results(&[
            ToolResult { id: "call_1".into(), name: "press".into(), ok: true, text: "pressed".into() },
            ToolResult { id: "call_2".into(), name: "key".into(), ok: false, text: "blocked".into() },
        ]);
        assert_eq!(m.len(), 3);
        assert_eq!(m[0]["item"]["type"], "function_call_output");
        assert_eq!(m[0]["item"]["call_id"], "call_1");
        assert_eq!(serde_json::from_str::<Value>(m[0]["item"]["output"].as_str().unwrap()).unwrap()["output"], "pressed");
        assert_eq!(serde_json::from_str::<Value>(m[1]["item"]["output"].as_str().unwrap()).unwrap()["error"], "blocked");
        assert_eq!(m[2]["type"], "response.create");
    }

    #[test]
    fn serious_errors_end_the_session() {
        let mut a = OpenAiAdapter::new("k", None);
        let e = a.decode(&json!({"type": "error", "error": {"code": "invalid_api_key", "message": "Incorrect API key"}}));
        assert_eq!(e, vec![Incoming::Error { message: "Incorrect API key".into(), fatal: true }]);
        assert!(a.decode(&json!({"type": "error", "error": {"code": "response_cancel_not_active", "message": "x"}})).is_empty());
    }
}
