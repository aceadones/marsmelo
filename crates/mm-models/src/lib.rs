//! mm-models: talking to models.
//!
//! * [`OpenAiCompat`]: any OpenAI-style chat endpoint (OpenRouter by default,
//!   also OpenAI, LM Studio, Ollama). Streams tool calls so the agent can start
//!   acting on the first step while the rest of the plan is still arriving.
//! * [`decide`]: OpenRouter's Decisions API, for cheap yes/no checks.
//! * [`MockBrain`]: an offline planner for demos and tests (no key needed).

pub mod connect;
pub mod local;
pub mod mock;
pub mod recommend;
pub mod transcribe;
mod sse;
#[cfg(test)]
mod testutil;

use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub use mock::MockBrain;

pub const OPENROUTER_BASE: &str = "https://openrouter.ai/api/v1";

/// Recommended defaults per role (from the build plan, Dec 2026).
pub mod picks {
    pub const BRAIN: &str = "deepseek/deepseek-v4.1-flash-1214";
    pub const BRAIN_ALT: &str = "z-ai/glm-5.3-flashx";
    pub const CHECKER: &str = "liquid/d1.3-ultra";
    pub const GROUNDER: &str = "bytedance/ui-tars-1.5-7b";
    pub const LOCATOR: &str = "typesafe/jev-1.14";
    /// Cheap model used while testing with a small balance.
    pub const CHEAP_TEST: &str = "google/gemma-4-26b-a4b-it";
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text { text: String },
    ImageUrl { image_url: ImageUrl },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageUrl {
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Content {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Parsed JSON arguments (Null when they did not parse).
    pub arguments: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Option<Content>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Message {
    pub fn system(t: impl Into<String>) -> Self {
        Message { role: Role::System, content: Some(Content::Text(t.into())), tool_calls: vec![], tool_call_id: None }
    }
    pub fn user(t: impl Into<String>) -> Self {
        Message { role: Role::User, content: Some(Content::Text(t.into())), tool_calls: vec![], tool_call_id: None }
    }
    pub fn user_with_image(t: impl Into<String>, data_url: String) -> Self {
        Message {
            role: Role::User,
            content: Some(Content::Parts(vec![
                Part::Text { text: t.into() },
                Part::ImageUrl { image_url: ImageUrl { url: data_url } },
            ])),
            tool_calls: vec![],
            tool_call_id: None,
        }
    }
    pub fn assistant(text: Option<String>, calls: Vec<ToolCall>) -> Self {
        Message { role: Role::Assistant, content: text.map(Content::Text), tool_calls: calls, tool_call_id: None }
    }
    pub fn tool(id: &str, t: impl Into<String>) -> Self {
        Message {
            role: Role::Tool,
            content: Some(Content::Text(t.into())),
            tool_calls: vec![],
            tool_call_id: Some(id.to_string()),
        }
    }
    pub fn text(&self) -> String {
        match &self.content {
            Some(Content::Text(t)) => t.clone(),
            Some(Content::Parts(p)) => p
                .iter()
                .filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None })
                .collect::<Vec<_>>()
                .join("\n"),
            None => String::new(),
        }
    }

    /// Wire format for OpenAI-style APIs.
    fn to_wire(&self) -> Value {
        let mut m = json!({ "role": self.role });
        m["content"] = match &self.content {
            Some(c) => serde_json::to_value(c).unwrap_or(Value::Null),
            None => Value::Null,
        };
        if !self.tool_calls.is_empty() {
            m["tool_calls"] = Value::Array(
                self.tool_calls
                    .iter()
                    .map(|c| {
                        json!({"id": c.id, "type": "function",
                               "function": {"name": c.name, "arguments": c.arguments.to_string()}})
                    })
                    .collect(),
            );
        }
        if let Some(id) = &self.tool_call_id {
            m["tool_call_id"] = json!(id);
        }
        m
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
}

impl Usage {
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cost_usd += o.cost_usd;
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChatResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub model: String,
    pub first_token_ms: Option<u64>,
    pub total_ms: u64,
}

#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// Ask for reasoning to be switched off (fast mode).
    pub no_reasoning: bool,
}

/// Events while a response streams in.
#[derive(Clone, Debug)]
pub enum StreamEvent {
    Text(String),
    /// A tool call whose arguments are complete.
    ToolCall(ToolCall),
}

#[async_trait]
pub trait Brain: Send + Sync {
    fn name(&self) -> String;
    async fn chat(
        &self,
        req: ChatRequest,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
    ) -> Result<ChatResponse>;
}

/// OpenAI-compatible chat client (OpenRouter by default).
#[derive(Clone)]
pub struct OpenAiCompat {
    pub base_url: String,
    api_key: String,
    http: reqwest::Client,
    pub label: String,
}

impl OpenAiCompat {
    pub fn openrouter(api_key: impl Into<String>) -> Self {
        Self::new(OPENROUTER_BASE, api_key, "OpenRouter")
    }

    pub fn new(base_url: &str, api_key: impl Into<String>, label: &str) -> Self {
        // A model on this Mac may need a minute to load and is slow to answer: wait much longer than for a cloud one.
        let secs = if local::is_local_url(base_url) { 900 } else { 120 };
        Self::with_timeout(base_url, api_key, label, secs)
    }

    /// Like [`new`](Self::new) with the longest one request may take, in seconds.
    pub fn with_timeout(base_url: &str, api_key: impl Into<String>, label: &str, request_secs: u64) -> Self {
        let connect = if local::is_local_url(base_url) { 3 } else { 8 };
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(connect))
            .timeout(Duration::from_secs(request_secs))
            .redirect(connect::same_host_redirects())
            .build()
            .expect("http client");
        OpenAiCompat { base_url: base_url.trim_end_matches('/').to_string(), api_key: api_key.into(), http, label: label.into() }
    }

    /// The server is on this Mac (Ollama, LM Studio...).
    fn is_local(&self) -> bool {
        local::is_local_url(&self.base_url)
    }

    /// A readable version of a failed request to a server on this Mac, if there is one.
    fn local_explain(&self, req: &ChatRequest, status: u16, body: &str) -> Option<String> {
        if !self.is_local() {
            return None;
        }
        let had_image = req.messages.iter().any(|m| matches!(&m.content, Some(Content::Parts(p)) if p.iter().any(|x| matches!(x, Part::ImageUrl { .. }))));
        local::explain_chat_error(&self.label, &self.base_url, &req.model, status, body, had_image)
    }

    /// Send one chat request; a server that is down on this Mac gets a plain message.
    async fn send_chat(&self, req: &ChatRequest) -> Result<reqwest::Response> {
        match self.post("/chat/completions").json(&self.body(req, true)).send().await {
            Ok(r) => Ok(r),
            Err(e) if self.is_local() && (e.is_connect() || e.is_timeout()) => {
                let m = if e.is_timeout() {
                    format!("{} did not answer in time. A big model can take a while to load: try again, or pick a smaller one.", self.label)
                } else {
                    local::explain_chat_error(&self.label, &self.base_url, &req.model, 0, "", false).unwrap_or_else(|| e.to_string())
                };
                Err(anyhow!(m))
            }
            Err(e) => Err(anyhow::Error::new(e).context("model request")),
        }
    }

    fn is_openrouter(&self) -> bool {
        self.base_url.contains("openrouter.ai")
    }

    /// Talking straight to OpenAI with the user's own key.
    fn is_openai(&self) -> bool {
        self.base_url.contains("api.openai.com")
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        let mut r = self.http.post(format!("{}{}", self.base_url, path));
        if !self.api_key.is_empty() {
            r = r.bearer_auth(&self.api_key);
        }
        if self.is_openrouter() {
            r = r.header("HTTP-Referer", "https://github.com/aceadones/marsmelo").header("X-Title", "Marsmelo");
        }
        r
    }

    fn body(&self, req: &ChatRequest, stream: bool) -> Value {
        let mut b = json!({
            "model": req.model,
            "messages": req.messages.iter().map(Message::to_wire).collect::<Vec<_>>(),
            "max_tokens": req.max_tokens,
            "temperature": req.temperature,
            "stream": stream,
        });
        if !req.tools.is_empty() {
            b["tools"] = Value::Array(
                req.tools
                    .iter()
                    .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
                    .collect(),
            );
            b["tool_choice"] = json!("auto");
            b["parallel_tool_calls"] = json!(true);
        }
        if self.is_openai() {
            // OpenAI's newer models take max_completion_tokens and only the default temperature.
            let id = req.model.to_lowercase();
            if let Some(v) = b.as_object_mut().and_then(|o| o.remove("max_tokens")) {
                b["max_completion_tokens"] = v;
            }
            if let Some(o) = b.as_object_mut().filter(|_| id.starts_with("gpt-5") || id.starts_with("gpt-6") || id.starts_with('o')) {
                o.remove("temperature");
            }
            // The same long prompt prefix is sent on every step: keep it in one cache bucket.
            b["prompt_cache_key"] = json!("marsmelo-agent");
            // Terra and friends can run with no thinking, which is what a click loop wants.
            if req.no_reasoning && id.starts_with("gpt-6") {
                b["reasoning_effort"] = json!("none");
            }
        }
        if self.is_openrouter() {
            b["usage"] = json!({"include": true});
            if req.no_reasoning {
                b["reasoning"] = json!({"enabled": false});
            }
            // Prefer the fastest host for the model.
            b["provider"] = json!({"sort": "throughput", "allow_fallbacks": true});
        }
        if stream {
            b["stream_options"] = json!({"include_usage": true});
        }
        b
    }

    /// List models (OpenRouter: only those with tool calling).
    pub async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        let url = if self.is_openrouter() {
            format!("{}/models?supported_parameters=tools", self.base_url)
        } else {
            format!("{}/models", self.base_url)
        };
        let mut r = self.http.get(url);
        if !self.api_key.is_empty() {
            r = r.bearer_auth(&self.api_key);
        }
        let v: Value = r.send().await?.error_for_status()?.json().await?;
        let arr = v["data"].as_array().cloned().unwrap_or_default();
        Ok(arr.iter().map(ModelInfo::from_json).collect())
    }

    /// OpenRouter key details (balance, limit).
    pub async fn key_info(&self) -> Result<Value> {
        let v: Value = self
            .http
            .get(format!("{}/key", self.base_url))
            .bearer_auth(&self.api_key)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(v["data"].clone())
    }

    /// OpenRouter Decisions API: typed yes/no and choice answers.
    pub async fn decide(&self, model: &str, state: Value, questions: Value) -> Result<(Value, Usage)> {
        let started = Instant::now();
        let resp = self
            .post("/decisions")
            .json(&json!({"model": model, "state": state, "questions": questions}))
            .send()
            .await
            .context("decisions request")?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            bail!("decisions failed ({status}): {}", error_text(&v));
        }
        let usage = Usage {
            input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
            output_tokens: v["usage"]["output_tokens"].as_u64().unwrap_or(0),
            cost_usd: v["usage"]["cost"].as_f64().unwrap_or(0.0),
        };
        let _ = started;
        Ok((v["answers"].clone(), usage))
    }
}

fn error_text(v: &Value) -> String {
    v["error"]["message"].as_str().map(str::to_string).unwrap_or_else(|| v.to_string().chars().take(300).collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context: u64,
    pub prompt_per_m: f64,
    pub completion_per_m: f64,
    pub image_input: bool,
    pub tools: bool,
    pub free: bool,
}

impl ModelInfo {
    fn from_json(m: &Value) -> Self {
        let price = |k: &str| m["pricing"][k].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) * 1e6;
        ModelInfo {
            id: m["id"].as_str().unwrap_or_default().to_string(),
            name: m["name"].as_str().unwrap_or_default().to_string(),
            context: m["context_length"].as_u64().unwrap_or(0),
            prompt_per_m: price("prompt"),
            completion_per_m: price("completion"),
            image_input: m["architecture"]["input_modalities"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == "image")),
            tools: m["supported_parameters"].as_array().is_some_and(|a| a.iter().any(|x| x == "tools")),
            free: price("prompt") == 0.0 && price("completion") == 0.0,
        }
    }
}

/// Tool call being assembled from stream deltas.
#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
    emitted: bool,
}

fn finish_call(p: &mut PartialCall) -> Option<ToolCall> {
    if p.emitted || p.name.is_empty() {
        return None;
    }
    p.emitted = true;
    let arguments = if p.args.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&p.args).unwrap_or(Value::Null)
    };
    Some(ToolCall { id: p.id.clone(), name: p.name.clone(), arguments })
}

#[async_trait]
impl Brain for OpenAiCompat {
    fn name(&self) -> String {
        self.label.clone()
    }

    async fn chat(&self, req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
        let started = Instant::now();
        let mut req = req;
        let mut resp = self.send_chat(&req).await?;
        if resp.status() == reqwest::StatusCode::BAD_REQUEST && req.no_reasoning {
            // Some models refuse to run with thinking off: retry once with it on.
            let raw = resp.text().await.unwrap_or_default();
            let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let msg = error_text(&v).to_lowercase();
            if !msg.contains("reasoning") {
                if let Some(m) = self.local_explain(&req, 400, &raw) {
                    bail!("{m}");
                }
                bail!("{} error (400 Bad Request): {}", self.label, error_text(&v));
            }
            req.no_reasoning = false;
            resp = self.send_chat(&req).await?;
        }
        let status = resp.status();
        if !status.is_success() {
            let raw = resp.text().await.unwrap_or_default();
            if let Some(m) = self.local_explain(&req, status.as_u16(), &raw) {
                bail!("{m}");
            }
            let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            bail!("{} error ({status}): {}", self.label, error_text(&v));
        }
        let mut out = ChatResponse { model: req.model.clone(), ..Default::default() };
        let mut calls: Vec<PartialCall> = Vec::new();
        let mut parser = sse::Parser::default();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("stream")?;
            for data in parser.push(&chunk) {
                if data == "[DONE]" {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
                if let Some(e) = v.get("error") {
                    bail!("{} error: {}", self.label, e["message"].as_str().unwrap_or("stream error"));
                }
                if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
                    out.usage = Usage {
                        input_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
                        output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
                        cost_usd: u["cost"].as_f64().unwrap_or(0.0),
                    };
                }
                if let Some(m) = v["model"].as_str() {
                    out.model = m.to_string();
                }
                let Some(delta) = v["choices"].get(0).map(|c| &c["delta"]) else { continue };
                if out.first_token_ms.is_none() && (delta.get("content").is_some() || delta.get("tool_calls").is_some()) {
                    out.first_token_ms = Some(started.elapsed().as_millis() as u64);
                }
                if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                    out.text.push_str(t);
                    on_event(StreamEvent::Text(t.to_string()));
                }
                if let Some(tcs) = delta["tool_calls"].as_array() {
                    for tc in tcs {
                        let idx = tc["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
                        while calls.len() <= idx {
                            // A new index means every earlier call is complete: run it now.
                            if let Some(prev) = calls.last_mut().and_then(finish_call) {
                                on_event(StreamEvent::ToolCall(prev.clone()));
                                out.tool_calls.push(prev);
                            }
                            calls.push(PartialCall::default());
                        }
                        let p = &mut calls[idx];
                        if let Some(id) = tc["id"].as_str() {
                            p.id = id.to_string();
                        }
                        if let Some(n) = tc["function"]["name"].as_str() {
                            p.name.push_str(n);
                        }
                        if let Some(a) = tc["function"]["arguments"].as_str() {
                            p.args.push_str(a);
                        }
                    }
                }
            }
        }
        for (i, p) in calls.iter_mut().enumerate() {
            if p.id.is_empty() {
                p.id = format!("call_{i}");
            }
            if let Some(c) = finish_call(p) {
                on_event(StreamEvent::ToolCall(c.clone()));
                out.tool_calls.push(c);
            }
        }
        out.total_ms = started.elapsed().as_millis() as u64;
        if out.text.is_empty() && out.tool_calls.is_empty() {
            return Err(anyhow!("{} returned an empty answer", self.label));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format() {
        let m = Message::assistant(None, vec![ToolCall { id: "a".into(), name: "press".into(), arguments: json!({"id": 3}) }]);
        let w = m.to_wire();
        assert_eq!(w["tool_calls"][0]["function"]["arguments"], "{\"id\":3}");
        let t = Message::tool("a", "ok").to_wire();
        assert_eq!(t["tool_call_id"], "a");
        let img = Message::user_with_image("hi", "data:x".into()).to_wire();
        assert_eq!(img["content"][1]["type"], "image_url");
    }

    fn req(model: &str, no_reasoning: bool) -> ChatRequest {
        ChatRequest { model: model.into(), messages: vec![Message::user("hi")], tools: vec![], max_tokens: 300, temperature: 0.2, no_reasoning }
    }

    #[test]
    fn direct_openai_body_uses_new_params() {
        let c = OpenAiCompat::new("https://api.openai.com/v1", "k", "OpenAI");
        let b = c.body(&req("gpt-6.1-terra", true), true);
        assert!(b.get("max_tokens").is_none());
        assert_eq!(b["max_completion_tokens"], 300);
        assert!(b.get("temperature").is_none());
        assert_eq!(b["reasoning_effort"], "none");
        assert_eq!(b["prompt_cache_key"], "marsmelo-agent");
        // Thinking left on: no effort override.
        assert!(c.body(&req("gpt-6.1-terra", false), true).get("reasoning_effort").is_none());
        // Older chat models keep their temperature.
        assert!(c.body(&req("gpt-4.1-mini", true), true).get("temperature").is_some());
    }

    #[test]
    fn other_providers_keep_the_plain_body() {
        let c = OpenAiCompat::new("https://api.deepseek.com", "k", "DeepSeek");
        let b = c.body(&req("deepseek-chat", true), true);
        assert_eq!(b["max_tokens"], 300);
        assert!(b.get("prompt_cache_key").is_none() && b.get("reasoning_effort").is_none());
    }

    // ---- servers on this Mac

    fn local_req(model: &str, image: bool) -> ChatRequest {
        let m = if image { Message::user_with_image("look", "data:image/png;base64,AA".into()) } else { Message::user("hi") };
        ChatRequest { model: model.into(), messages: vec![m], tools: vec![], max_tokens: 50, temperature: 0.0, no_reasoning: true }
    }

    #[tokio::test]
    async fn a_local_server_that_is_down_gets_a_plain_message() {
        let dead = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}/v1", l.local_addr().unwrap())
        };
        let e = OpenAiCompat::new(&dead, "", "Ollama").chat(local_req("qwen3-vl:8b", false), &|_| {}).await.unwrap_err();
        assert!(e.to_string().contains("Ollama is not answering at 127.0.0.1"), "{e}");
    }

    #[tokio::test]
    async fn local_server_errors_say_what_to_do() {
        let (base, _) = testutil::spawn(|r| {
            let model = serde_json::from_str::<Value>(&r.body).map(|v| v["model"].as_str().unwrap_or("").to_string()).unwrap_or_default();
            match model.as_str() {
                "missing" => (404, json!({"error": {"message": "model \"missing\" not found, try pulling it first"}}).to_string()),
                "no-tools" => (400, json!({"error": {"message": "registry.ollama.ai/library/no-tools:latest does not support tools"}}).to_string()),
                "no-vision" => (400, json!({"error": {"message": "this model does not support image input"}}).to_string()),
                _ => (500, "boom".into()),
            }
        })
        .await;
        let c = OpenAiCompat::new(&format!("{base}/v1"), "", "Ollama");
        let err = |m: &str, img: bool| {
            let c = c.clone();
            let req = local_req(m, img);
            async move { c.chat(req, &|_| {}).await.unwrap_err().to_string() }
        };
        assert!(err("missing", false).await.contains("ollama pull missing"));
        assert!(err("no-tools", false).await.contains("cannot call tools"));
        assert!(err("no-vision", true).await.contains("cannot look at pictures"));
        // Anything else keeps the generic text.
        assert!(err("other", false).await.contains("Ollama error (500"));
    }

    #[tokio::test]
    async fn a_local_server_needs_no_key_and_streams() {
        let (base, _) = testutil::spawn(|r| {
            assert!(!r.head.contains("authorization"), "no key must be sent: {}", r.head);
            (200, "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]\n\n".to_string())
        })
        .await;
        let r = OpenAiCompat::new(&format!("{base}/v1"), "", "LM Studio").chat(local_req("m", false), &|_| {}).await.unwrap();
        assert_eq!(r.text, "hello");
    }

    #[test]
    fn partial_calls() {
        let mut p = PartialCall { id: "x".into(), name: "type_text".into(), args: "{\"text\":\"hi\"}".into(), emitted: false };
        let c = finish_call(&mut p).unwrap();
        assert_eq!(c.arguments["text"], "hi");
        assert!(finish_call(&mut p).is_none());
    }
}
