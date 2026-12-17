//! Gemini Live (direct Google AI key): one BidiGenerateContent WebSocket.
//! Mic audio goes in as `realtimeInput.audio` (16 kHz PCM), screen frames as `realtimeInput.video`
//! (JPEG, 1 per second at most), and the model answers with 24 kHz PCM and `toolCall`s.
//! Message shapes follow Google's Live API reference (aistudio.google.com/api-reference/live).

use crate::adapter::*;
use crate::types::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "gemini-live-1";
const ENDPOINT: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

pub struct GeminiAdapter {
    key: String,
    base_url: String,
    /// The original (unsanitised) schema of each tool, to restore arguments.
    schemas: HashMap<String, Value>,
}

impl GeminiAdapter {
    pub fn new(key: impl Into<String>) -> Self {
        GeminiAdapter { key: key.into(), base_url: ENDPOINT.into(), schemas: HashMap::new() }
    }
    /// Point at another server (tests).
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }
}

fn model_name(cfg: &SessionConfig) -> String {
    let m = cfg.model.as_deref().filter(|m| !m.trim().is_empty()).unwrap_or(DEFAULT_MODEL);
    format!("models/{}", m.trim().trim_start_matches("models/"))
}

impl Adapter for GeminiAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }
    fn connect_info(&self) -> ConnectInfo {
        // The key travels in a header, not in the URL, so it never lands in a log line.
        ConnectInfo { url: self.base_url.clone(), headers: vec![("x-goog-api-key".into(), self.key.clone())] }
    }
    fn input_rate(&self) -> u32 {
        16_000
    }
    fn output_rate(&self) -> u32 {
        24_000
    }
    fn frame_every(&self) -> Duration {
        Duration::from_secs(1)
    }
    fn reset(&mut self) {}

    fn setup(&mut self, cfg: &SessionConfig, resume: Option<&str>) -> Vec<Value> {
        self.schemas = cfg.tools.iter().map(|t| (t.name.clone(), t.parameters.clone())).collect();
        let mut gen_cfg = json!({"responseModalities": ["AUDIO"]});
        if let Some(v) = cfg.voice.as_deref().filter(|v| !v.is_empty()) {
            gen_cfg["speechConfig"] = json!({"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": v}}});
        }
        let mut setup = json!({
            "model": model_name(cfg),
            "generationConfig": gen_cfg,
            "systemInstruction": {"parts": [{"text": cfg.system}]},
            "inputAudioTranscription": {},
            "outputAudioTranscription": {},
            // Audio plus screen frames ends a session after minutes; resumption and compression carry it on.
            "sessionResumption": match resume { Some(h) => json!({"handle": h}), None => json!({}) },
            "contextWindowCompression": {"slidingWindow": {}},
        });
        if !cfg.tools.is_empty() {
            let decls: Vec<Value> = cfg
                .tools
                .iter()
                .map(|t| json!({"name": t.name, "description": t.description, "parameters": gemini_schema(&t.parameters)}))
                .collect();
            setup["tools"] = json!([{"functionDeclarations": decls}]);
        }
        vec![json!({"setup": setup})]
    }

    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        vec![json!({"realtimeInput": {"audio": {"mimeType": "audio/pcm;rate=16000", "data": b64(pcm)}}})]
    }
    fn audio_end(&mut self) -> Vec<Value> {
        vec![json!({"realtimeInput": {"audioStreamEnd": true}})]
    }
    fn frame(&mut self, jpeg: &[u8]) -> Vec<Value> {
        vec![json!({"realtimeInput": {"video": {"mimeType": "image/jpeg", "data": b64(jpeg)}}})]
    }
    fn text(&mut self, text: &str) -> Vec<Value> {
        vec![json!({"realtimeInput": {"text": text}})]
    }
    fn tool_results(&mut self, results: &[ToolResult]) -> Vec<Value> {
        let rs: Vec<Value> = results
            .iter()
            .map(|r| json!({"id": r.id, "name": r.name, "response": if r.ok { json!({"output": r.text}) } else { json!({"error": r.text}) }}))
            .collect();
        vec![json!({"toolResponse": {"functionResponses": rs}})]
    }
    /// Gemini stops its own reply when the person talks (and says so with `interrupted`).
    fn barge_in(&mut self, _played_ms: u64) -> Vec<Value> {
        vec![]
    }

    fn decode(&mut self, msg: &Value) -> Vec<Incoming> {
        let mut out = vec![];
        if msg.get("setupComplete").is_some() {
            out.push(Incoming::Ready);
        }
        if let Some(sc) = msg.get("serverContent") {
            if let Some(parts) = sc["modelTurn"]["parts"].as_array() {
                for p in parts {
                    let id = &p["inlineData"];
                    if id["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/"))
                        && let Some(pcm) = id["data"].as_str().and_then(unb64)
                    {
                        out.push(Incoming::Audio(pcm));
                    }
                }
            }
            if let Some(t) = sc["inputTranscription"]["text"].as_str().filter(|t| !t.is_empty()) {
                out.push(Incoming::UserText(t.to_string()));
            }
            if let Some(t) = sc["outputTranscription"]["text"].as_str().filter(|t| !t.is_empty()) {
                out.push(Incoming::ModelText(t.to_string()));
            }
            if sc["interrupted"].as_bool() == Some(true) {
                out.push(Incoming::Interrupted);
            }
            if sc["turnComplete"].as_bool() == Some(true) {
                out.push(Incoming::TurnComplete);
            }
        }
        if let Some(calls) = msg["toolCall"]["functionCalls"].as_array() {
            let reqs: Vec<ToolCallReq> = calls
                .iter()
                .filter_map(|c| {
                    let name = c["name"].as_str()?.to_string();
                    let args = args_value(&c["args"]);
                    let args = match self.schemas.get(&name) {
                        Some(s) => restore_args(s, args),
                        None => args,
                    };
                    Some(ToolCallReq { id: c["id"].as_str().unwrap_or("").to_string(), name, args })
                })
                .collect();
            if !reqs.is_empty() {
                out.push(Incoming::ToolCalls(reqs));
            }
        }
        if let Some(ids) = msg["toolCallCancellation"]["ids"].as_array() {
            out.push(Incoming::ToolCancelled(ids.iter().filter_map(|i| i.as_str().map(String::from)).collect()));
        }
        if let Some(u) = msg.get("sessionResumptionUpdate")
            && u["resumable"].as_bool() == Some(true)
            && let Some(h) = u["newHandle"].as_str().filter(|h| !h.is_empty())
        {
            out.push(Incoming::Resume(h.to_string()));
        }
        if msg.get("goAway").is_some() {
            out.push(Incoming::GoAway);
        }
        if let Some(e) = msg.get("error") {
            let message = e["message"].as_str().or_else(|| e.as_str()).unwrap_or("The live service reported an error.").to_string();
            out.push(Incoming::Error { message, fatal: true });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SessionConfig {
        SessionConfig {
            system: "You are Marsmelo.".into(),
            tools: vec![ToolDecl {
                name: "bridge".into(),
                description: "d".into(),
                parameters: json!({"type": "object", "properties": {"app": {"type": "string"}, "args": {"type": "object"}}, "required": ["app"], "additionalProperties": false}),
            }],
            model: None,
            voice: Some("Kore".into()),
        }
    }

    #[test]
    fn setup_declares_model_tools_transcription_and_resumption() {
        let mut a = GeminiAdapter::new("k");
        let m = a.setup(&cfg(), None);
        assert_eq!(m.len(), 1);
        let s = &m[0]["setup"];
        assert_eq!(s["model"], "models/gemini-live-1");
        assert_eq!(s["generationConfig"]["responseModalities"][0], "AUDIO");
        assert_eq!(s["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"], "Kore");
        assert_eq!(s["systemInstruction"]["parts"][0]["text"], "You are Marsmelo.");
        assert!(s["inputAudioTranscription"].is_object() && s["outputAudioTranscription"].is_object());
        assert!(s["sessionResumption"].as_object().unwrap().is_empty());
        let decl = &s["tools"][0]["functionDeclarations"][0];
        assert_eq!(decl["name"], "bridge");
        assert!(decl["parameters"].get("additionalProperties").is_none());
        assert_eq!(decl["parameters"]["properties"]["args"]["type"], "string");
        let again = a.setup(&cfg(), Some("h-1"));
        assert_eq!(again[0]["setup"]["sessionResumption"]["handle"], "h-1");
    }

    #[test]
    fn a_custom_model_gets_the_models_prefix_once() {
        let mut c = cfg();
        c.model = Some("models/gemini-4-live".into());
        let m = GeminiAdapter::new("k").setup(&c, None);
        assert_eq!(m[0]["setup"]["model"], "models/gemini-4-live");
    }

    #[test]
    fn the_key_goes_in_a_header_never_the_url() {
        let c = GeminiAdapter::new("secret-key").connect_info();
        assert!(!c.url.contains("secret-key"));
        assert_eq!(c.headers, vec![("x-goog-api-key".to_string(), "secret-key".to_string())]);
    }

    #[test]
    fn client_messages_have_the_documented_shape() {
        let mut a = GeminiAdapter::new("k");
        let au = a.audio(&[1, 2, 3, 4]);
        assert_eq!(au[0]["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=16000");
        assert_eq!(au[0]["realtimeInput"]["audio"]["data"], "AQIDBA==");
        let fr = a.frame(&[0xff, 0xd8]);
        assert_eq!(fr[0]["realtimeInput"]["video"]["mimeType"], "image/jpeg");
        assert_eq!(a.audio_end()[0]["realtimeInput"]["audioStreamEnd"], true);
        assert_eq!(a.text("hi")[0]["realtimeInput"]["text"], "hi");
        let r = a.tool_results(&[
            ToolResult { id: "c1".into(), name: "press".into(), ok: true, text: "done".into() },
            ToolResult { id: "c2".into(), name: "key".into(), ok: false, text: "blocked".into() },
        ]);
        let f = &r[0]["toolResponse"]["functionResponses"];
        assert_eq!(f[0]["id"], "c1");
        assert_eq!(f[0]["response"]["output"], "done");
        assert_eq!(f[1]["response"]["error"], "blocked");
        assert!(a.barge_in(500).is_empty());
    }

    #[test]
    fn server_messages_decode() {
        let mut a = GeminiAdapter::new("k");
        a.setup(&cfg(), None);
        assert_eq!(a.decode(&json!({"setupComplete": {}})), vec![Incoming::Ready]);
        let m = json!({"serverContent": {"modelTurn": {"parts": [
            {"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": "AQID"}}, {"text": "thinking"}]},
            "outputTranscription": {"text": "Sure"}, "inputTranscription": {"text": "open mail"}}});
        assert_eq!(a.decode(&m), vec![Incoming::Audio(vec![1, 2, 3]), Incoming::UserText("open mail".into()), Incoming::ModelText("Sure".into())]);
        assert_eq!(a.decode(&json!({"serverContent": {"interrupted": true}})), vec![Incoming::Interrupted]);
        assert_eq!(a.decode(&json!({"serverContent": {"turnComplete": true}})), vec![Incoming::TurnComplete]);
        assert_eq!(a.decode(&json!({"goAway": {"timeLeft": "10s"}})), vec![Incoming::GoAway]);
        assert_eq!(a.decode(&json!({"sessionResumptionUpdate": {"newHandle": "h9", "resumable": true}})), vec![Incoming::Resume("h9".into())]);
        assert!(a.decode(&json!({"sessionResumptionUpdate": {"newHandle": "", "resumable": false}})).is_empty());
        assert_eq!(a.decode(&json!({"toolCallCancellation": {"ids": ["c1"]}})), vec![Incoming::ToolCancelled(vec!["c1".into()])]);
        assert!(matches!(a.decode(&json!({"error": {"message": "bad key"}}))[0], Incoming::Error { fatal: true, .. }));
        assert!(a.decode(&json!({"usageMetadata": {}})).is_empty());
    }

    #[test]
    fn tool_calls_decode_and_free_form_objects_are_restored() {
        let mut a = GeminiAdapter::new("k");
        a.setup(&cfg(), None);
        let m = json!({"toolCall": {"functionCalls": [{"id": "c1", "name": "bridge", "args": {"app": "mail", "args": "{\"to\":\"x@y.z\"}"}}]}});
        let Incoming::ToolCalls(calls) = &a.decode(&m)[0] else { panic!() };
        assert_eq!(calls[0].id, "c1");
        assert_eq!(calls[0].args["args"]["to"], "x@y.z");
    }
}
