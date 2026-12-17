//! The provider-neutral part: an [`Adapter`] only turns our needs into one service's JSON messages
//! and one service's JSON messages into [`Incoming`]. It does no I/O, so every adapter is tested
//! by feeding it messages. [`crate::session`] drives any adapter over a WebSocket.

use crate::types::*;
use base64::Engine;
use serde_json::{Value, json};
use std::time::Duration;

pub trait Adapter: Send + Sync {
    fn kind(&self) -> ProviderKind;
    /// URL and headers for one connection.
    fn connect_info(&self) -> ConnectInfo;
    /// Sample rate (Hz) of the mic audio this service wants.
    fn input_rate(&self) -> u32;
    /// Sample rate (Hz) of the audio it sends back.
    fn output_rate(&self) -> u32;
    /// How often a screen frame is worth sending.
    fn frame_every(&self) -> Duration;
    /// Forget everything about the last connection (call before each connect).
    fn reset(&mut self);
    /// Messages to send right after connecting. `resume` continues an earlier conversation.
    fn setup(&mut self, cfg: &SessionConfig, resume: Option<&str>) -> Vec<Value>;
    /// 16-bit little-endian mono PCM at `input_rate`.
    fn audio(&mut self, pcm: &[u8]) -> Vec<Value>;
    /// The mic stopped (mute): tell the service the audio stream paused.
    fn audio_end(&mut self) -> Vec<Value>;
    fn frame(&mut self, jpeg: &[u8]) -> Vec<Value>;
    fn text(&mut self, text: &str) -> Vec<Value>;
    /// All results of one batch of calls. Sent together so the model answers once.
    fn tool_results(&mut self, results: &[ToolResult]) -> Vec<Value>;
    /// The person talked over playback; `played_ms` of the current reply were heard.
    fn barge_in(&mut self, played_ms: u64) -> Vec<Value>;
    fn decode(&mut self, msg: &Value) -> Vec<Incoming>;
}

pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// Gemini accepts only a subset of JSON Schema in function declarations: no `additionalProperties`,
/// no empty `required`, and an object must name its properties. Returns the cleaned schema.
/// A free-form object (like `bridge.args`) becomes a string holding JSON; [`restore_args`] turns it back.
pub fn gemini_schema(schema: &Value) -> Value {
    match schema {
        Value::Object(m) => {
            let is_object = m.get("type").and_then(Value::as_str) == Some("object");
            let has_props = m.get("properties").and_then(Value::as_object).is_some_and(|p| !p.is_empty());
            if is_object && !has_props && !m.contains_key("anyOf") {
                let mut d = m.get("description").and_then(Value::as_str).unwrap_or("").to_string();
                if !d.is_empty() {
                    d.push(' ');
                }
                d.push_str("(A JSON object written as a string.)");
                return json!({"type": "string", "description": d});
            }
            let mut out = serde_json::Map::new();
            for (k, v) in m {
                match k.as_str() {
                    "additionalProperties" | "$schema" | "strict" => {}
                    "required" if v.as_array().is_some_and(|a| a.is_empty()) => {}
                    "properties" => {
                        let props = v.as_object().map(|p| p.iter().map(|(n, s)| (n.clone(), gemini_schema(s))).collect()).unwrap_or_default();
                        out.insert(k.clone(), Value::Object(props));
                    }
                    "items" => {
                        out.insert(k.clone(), gemini_schema(v));
                    }
                    _ => {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Undo [`gemini_schema`] on call arguments: a string where the original schema wanted a free-form
/// object is parsed as JSON (an unparseable one is left as it was).
pub fn restore_args(schema: &Value, args: Value) -> Value {
    let (Some(props), Value::Object(mut a)) = (schema.get("properties").and_then(Value::as_object), args.clone()) else { return args };
    for (name, s) in props {
        let wants_object = s.get("type").and_then(Value::as_str) == Some("object") && s.get("properties").and_then(Value::as_object).is_none_or(|p| p.is_empty());
        if wants_object
            && let Some(Value::String(t)) = a.get(name)
            && let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(t)
        {
            a.insert(name.clone(), v);
        } else if let Some(v) = a.remove(name) {
            a.insert(name.clone(), restore_args(s, v));
        }
    }
    Value::Object(a)
}

/// Calls arrive with arguments as an object (Gemini) or a JSON string (OpenAI).
pub fn args_value(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
        Value::Null => json!({}),
        other => other.clone(),
    }
}

/// RMS level (0..1) of 16-bit little-endian PCM.
pub fn rms_i16(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = pcm.as_chunks::<2>().0.iter().map(|c| (i16::from_le_bytes(*c) as f64 / 32768.0).powi(2)).sum();
    (sum / n as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_schema_drops_what_gemini_rejects() {
        let s = json!({"type": "object", "properties": {"id": {"type": "integer", "minimum": 1}, "args": {"type": "object"}, "app": {"type": "string", "enum": ["a"]}}, "required": [], "additionalProperties": false});
        let g = gemini_schema(&s);
        assert!(g.get("additionalProperties").is_none());
        assert!(g.get("required").is_none());
        assert_eq!(g["properties"]["args"]["type"], "string");
        assert_eq!(g["properties"]["id"]["minimum"], 1);
        assert_eq!(g["properties"]["app"]["enum"][0], "a");
    }

    #[test]
    fn free_form_objects_come_back_as_objects() {
        let s = json!({"type": "object", "properties": {"app": {"type": "string"}, "args": {"type": "object"}}});
        let back = restore_args(&s, json!({"app": "mail", "args": "{\"to\": \"a@b.c\"}"}));
        assert_eq!(back["args"]["to"], "a@b.c");
        let bad = restore_args(&s, json!({"args": "not json"}));
        assert_eq!(bad["args"], "not json");
    }

    #[test]
    fn rms_of_silence_and_noise() {
        assert_eq!(rms_i16(&[0u8; 640]), 0.0);
        let loud: Vec<u8> = (0..320).flat_map(|i| (if i % 2 == 0 { 16384i16 } else { -16384 }).to_le_bytes()).collect();
        assert!((rms_i16(&loud) - 0.5).abs() < 0.01);
        assert_eq!(rms_i16(&[]), 0.0);
    }
}
