//! mm-models: talking to models.
//!
//! * [`OpenAiCompat`]: any OpenAI-style chat endpoint (OpenRouter by default,
//!   also OpenAI, LM Studio, Ollama). Streams tool calls so the agent can start
//!   acting on the first step while the rest of the plan is still arriving.
//! * [`decide`]: OpenRouter's Decisions API, for cheap yes/no checks.
//! * [`MockBrain`]: an offline planner for demos and tests (no key needed).

pub mod connect;
pub mod fit;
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
                               // Arguments that did not parse are Null here; services refuse anything but an object.
                               "function": {"name": c.name, "arguments": if c.arguments.is_object() { c.arguments.to_string() } else { "{}".into() }}})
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
    #[cfg(test)]
    cloud_for_test: bool,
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
        OpenAiCompat { base_url: base_url.trim_end_matches('/').to_string(), api_key: api_key.into(), http, label: label.into(), #[cfg(test)] cloud_for_test: false }
    }

    /// The server is on this Mac (Ollama, LM Studio...).
    fn is_local(&self) -> bool {
        #[cfg(test)]
        if self.cloud_for_test {
            return false;
        }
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

    /// What went wrong at a cloud service, and what to do about it.
    fn plain_error(&self, status: u16, model: &str, detail: &str) -> String {
        let who = &self.label;
        let what = match status {
            401 => format!("{who} did not accept your key. Check it in Settings, or paste a new one"),
            402 => format!("{who} says you are out of credit. Add credit on its website, or pick a free model"),
            404 => format!("{who} does not have the model \"{model}\". Pick another one in Settings"),
            429 => format!("{who} is too busy, or you reached its limit. Wait a minute, or pick another model"),
            500..=599 => format!("{who} had a problem on its side. Try again in a moment"),
            _ => return format!("{who} error ({status}): {detail}"),
        };
        format!("{what}. ({status}: {detail})")
    }

    /// Send one chat request; a server that cannot be reached gets a plain message.
    async fn send_chat(&self, req: &ChatRequest) -> Result<reqwest::Response, Fail> {
        match self.post("/chat/completions").json(&self.body(req, true)).send().await {
            Ok(r) => Ok(r),
            Err(e) if self.is_local() && (e.is_connect() || e.is_timeout()) => {
                let m = if e.is_timeout() {
                    format!("{} did not answer in time. A big model can take a while to load: try again, or pick a smaller one.", self.label)
                } else {
                    local::explain_chat_error(&self.label, &self.base_url, &req.model, 0, "", false).unwrap_or_else(|| e.to_string())
                };
                Err(anyhow!(m).into())
            }
            // Asking again after a full timeout would double an already long wait.
            Err(e) if e.is_timeout() => Err(anyhow!("{} did not answer in time. Ask again, or pick a faster model in Settings.", self.label).into()),
            Err(e) if e.is_connect() => Err(Fail::for_now(anyhow!("could not reach {}. Check the internet connection, then ask again.", self.label), None)),
            Err(_) => Err(Fail::for_now(self.hung_up(), None)),
        }
    }

    fn hung_up(&self) -> anyhow::Error {
        anyhow!("{} closed the connection before it had answered. Ask again.", self.label)
    }

    /// Is this answer worth asking again for in a moment? A server on this Mac says 500 for lasting problems
    /// (a model that does not fit in memory), so there only "busy" counts.
    fn passes_soon(&self, status: u16) -> bool {
        matches!(status, 429 | 503) || !self.is_local() && matches!(status, 408 | 500 | 502 | 504 | 520..=524 | 529)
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
    /// The service's number for this call, when it gives one.
    index: Option<u64>,
    /// The service's id, or one of ours until it sends one.
    id: String,
    id_given: bool,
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

/// Why a request failed, and whether a second try in a moment may work.
struct Fail {
    error: anyhow::Error,
    again: bool,
    /// Seconds the server asked us to wait.
    after: Option<u64>,
}

impl Fail {
    fn for_now(error: anyhow::Error, after: Option<u64>) -> Self {
        Fail { error, again: true, after }
    }
}

impl From<anyhow::Error> for Fail {
    fn from(error: anyhow::Error) -> Self {
        Fail { error, again: false, after: None }
    }
}

/// Waits before the second and the third try, in milliseconds.
const TRY_AGAIN: [u64; 2] = if cfg!(test) { [5, 10] } else { [800, 2500] };
/// A server that wants a longer wait than this gets no second try: the person is watching.
const LONGEST_WAIT_SECS: u64 = 10;

#[async_trait]
impl Brain for OpenAiCompat {
    fn name(&self) -> String {
        self.label.clone()
    }

    /// One rate limit, server hiccup or dropped connection must not end a task that is half done: such a
    /// request is sent again, as long as nothing of the answer was used yet.
    async fn chat(&self, req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse> {
        let used = std::sync::atomic::AtomicBool::new(false);
        let watch = |e: StreamEvent| {
            used.store(true, std::sync::atomic::Ordering::SeqCst);
            on_event(e);
        };
        let mut waits = TRY_AGAIN.iter();
        loop {
            let f = match self.chat_once(req.clone(), &watch).await {
                Ok(r) => return Ok(r),
                Err(f) => f,
            };
            let too_long = f.after.is_some_and(|s| s > LONGEST_WAIT_SECS);
            match waits.next() {
                Some(ms) if f.again && !too_long && !used.load(std::sync::atomic::Ordering::SeqCst) => {
                    tokio::time::sleep(Duration::from_millis((*ms).max(f.after.unwrap_or(0) * 1000))).await;
                }
                _ => return Err(f.error),
            }
        }
    }
}

impl OpenAiCompat {
    async fn chat_once(&self, req: ChatRequest, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<ChatResponse, Fail> {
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
                    return Err(anyhow!(m).into());
                }
                return Err(anyhow!("{} error (400 Bad Request): {}", self.label, error_text(&v)).into());
            }
            req.no_reasoning = false;
            resp = self.send_chat(&req).await?;
        }
        let status = resp.status();
        if !status.is_success() {
            let after = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
            let raw = resp.text().await.unwrap_or_default();
            if let Some(m) = self.local_explain(&req, status.as_u16(), &raw) {
                return Err(anyhow!(m).into());
            }
            let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if self.is_local() {
                let e = anyhow!("{} error ({status}): {}", self.label, error_text(&v));
                return Err(if self.passes_soon(status.as_u16()) { Fail::for_now(e, after) } else { e.into() });
            }
            let detail = if v.is_null() { raw.chars().take(200).collect() } else { error_text(&v) };
            let e = anyhow!("{}", self.plain_error(status.as_u16(), &req.model, detail.trim()));
            return Err(if self.passes_soon(status.as_u16()) { Fail::for_now(e, after) } else { e.into() });
        }
        let mut out = ChatResponse { model: req.model.clone(), ..Default::default() };
        let mut calls: Vec<PartialCall> = Vec::new();
        let mut parser = sse::Parser::default();
        let mut stream = resp.bytes_stream();
        let mut open = true;
        while open {
            let events = match stream.next().await {
                Some(chunk) => parser.push(&chunk.map_err(|e| if e.is_timeout() { anyhow!("{} took too long to finish its answer.", self.label).into() } else { Fail::for_now(self.hung_up(), None) })?),
                None => {
                    open = false;
                    parser.finish()
                }
            };
            for data in events {
                if data == "[DONE]" {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
                if let Some(e) = v.get("error") {
                    // OpenRouter reports a provider's trouble inside the answer, with the status as the code.
                    let code = e["code"].as_u64().and_then(|c| u16::try_from(c).ok()).unwrap_or(0);
                    let t = anyhow!("{} error: {}", self.label, e["message"].as_str().unwrap_or("stream error"));
                    return Err(if self.passes_soon(code) { Fail::for_now(t, None) } else { t.into() });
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
                        let index = tc["index"].as_u64();
                        let (id, named) = (tc["id"].as_str().unwrap_or_default(), tc["function"]["name"].as_str().is_some_and(|n| !n.is_empty()));
                        // Some services give every parallel call the index 0: another id with a name
                        // of its own is another call, not more of the same one.
                        let known = calls.iter().rposition(|c| index.is_some() && c.index == index).filter(|&i| {
                            let c = &calls[i];
                            !(named && !c.name.is_empty() && !id.is_empty() && c.id_given && c.id != id)
                        });
                        // No number and no name: more of the call that is being written.
                        let known = known.or_else(|| if index.is_none() && !named { calls.len().checked_sub(1).filter(|&i| id.is_empty() || calls[i].id == id) } else { None });
                        let at = match known {
                            Some(i) => i,
                            None => {
                                // A new call means every earlier one is complete: run it now.
                                if let Some(prev) = calls.last_mut().and_then(finish_call) {
                                    on_event(StreamEvent::ToolCall(prev.clone()));
                                    out.tool_calls.push(prev);
                                }
                                calls.push(PartialCall { index, id: format!("call_{}", calls.len()), ..Default::default() });
                                calls.len() - 1
                            }
                        };
                        let p = &mut calls[at];
                        if !id.is_empty() {
                            p.id = id.to_string();
                            p.id_given = true;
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
        for p in calls.iter_mut() {
            if let Some(c) = finish_call(p) {
                on_event(StreamEvent::ToolCall(c.clone()));
                out.tool_calls.push(c);
            }
        }
        out.total_ms = started.elapsed().as_millis() as u64;
        if out.text.is_empty() && out.tool_calls.is_empty() {
            return Err(Fail::for_now(anyhow!("{} returned an empty answer", self.label), None));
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

    const DONE: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: [DONE]\n\n";

    #[tokio::test]
    async fn a_short_hiccup_does_not_end_the_task() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Busy twice, then fine.
        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let (base, hits) = testutil::spawn(move |_| if n2.fetch_add(1, Ordering::SeqCst) < 2 { (503, json!({"error": {"message": "busy"}}).to_string()) } else { (200, DONE.into()) }).await;
        let r = OpenAiCompat::new(&base, "", "X").chat(local_req("m", false), &|_| {}).await.unwrap();
        assert_eq!((r.text.as_str(), hits.lock().unwrap().len()), ("hi", 3));
        // Busy for good: three tries, then the reason.
        let (base, hits) = testutil::spawn(|_| (429, json!({"error": {"message": "slow down"}}).to_string())).await;
        let e = OpenAiCompat::new(&base, "", "X").chat(local_req("m", false), &|_| {}).await.unwrap_err().to_string();
        assert!(e.contains("slow down") && hits.lock().unwrap().len() == 3, "{e}");
        // A wrong key stays wrong: one try.
        let (base, hits) = testutil::spawn(|_| (401, json!({"error": {"message": "bad key"}}).to_string())).await;
        assert!(OpenAiCompat::new(&base, "", "X").chat(local_req("m", false), &|_| {}).await.is_err());
        assert_eq!(hits.lock().unwrap().len(), 1);
        // Trouble after the answer began: what was used is not asked for again.
        let half = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"error\":{\"message\":\"upstream\",\"code\":503}}\n\n";
        let (base, hits) = testutil::spawn(move |_| (200, half.into())).await;
        assert!(OpenAiCompat::new(&base, "", "X").chat(local_req("m", false), &|_| {}).await.is_err());
        assert_eq!(hits.lock().unwrap().len(), 1);
    }

    #[test]
    fn which_failures_are_tried_again() {
        let cloud = OpenAiCompat::new("https://openrouter.ai/api/v1", "k", "OpenRouter");
        let here = OpenAiCompat::new("http://127.0.0.1:11434/v1", "", "Ollama");
        for s in [429, 500, 502, 503, 504, 529] {
            assert!(cloud.passes_soon(s), "{s}");
        }
        for s in [0, 400, 401, 402, 403, 404, 501] {
            assert!(!cloud.passes_soon(s), "{s}");
        }
        assert!(here.passes_soon(503) && !here.passes_soon(500));
    }

    #[tokio::test]
    async fn a_dropped_connection_is_tried_again_and_said_plainly() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n2 = n.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                use tokio::io::AsyncReadExt;
                let _ = s.read(&mut [0u8; 4096]).await;
                n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let e = OpenAiCompat::new(&base, "", "Pretend").chat(local_req("m", false), &|_| {}).await.unwrap_err().to_string();
        assert!(e.contains("Pretend closed the connection") && !e.contains("http"), "{e}");
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn no_money_is_not_no_memory() {
        let say = |status, body| local::explain_chat_error("X", "http://127.0.0.1:1/v1", "m", status, body, false);
        assert_eq!(say(402, "Insufficient credits"), None);
        assert_eq!(say(429, "insufficient_quota"), None);
        assert!(say(500, "model loading failed due to insufficient system resources").unwrap().contains("memory"));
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

    fn event(tool_calls: Value) -> String {
        format!("data: {}\n\n", json!({"choices": [{"delta": {"tool_calls": tool_calls}}]}))
    }

    /// Stream these events as one answer; what the client made of them.
    async fn calls_from(events: Vec<String>) -> Vec<(String, String, Value)> {
        let body = events.concat();
        let (base, _) = testutil::spawn(move |_| (200, body.clone())).await;
        let c = OpenAiCompat::new(&base, "k", "Some service");
        let r = c.chat(req("m", false), &|_| {}).await.unwrap();
        r.tool_calls.into_iter().map(|c| (c.id, c.name, c.arguments)).collect()
    }

    #[tokio::test]
    async fn tool_calls_come_out_whole_however_a_service_numbers_them() {
        let f = |name: &str, args: &str| json!({"name": name, "arguments": args});
        let (press, key) = (("press".to_string(), json!({"id": 1})), ("key".to_string(), json!({"combo": "return"})));
        let ways = [
            // The usual way: numbered, arguments in pieces.
            vec![
                event(json!([{"index": 0, "id": "a", "function": f("press", "")}])),
                event(json!([{"index": 0, "function": {"arguments": "{\"id\""}}])),
                event(json!([{"index": 0, "function": {"arguments": ":1}"}}])),
                event(json!([{"index": 1, "id": "b", "function": f("key", "{\"combo\":\"return\"}")}])),
            ],
            // Every call has the number 0.
            vec![
                event(json!([{"index": 0, "id": "a", "function": f("press", "{\"id\":1}")}])),
                event(json!([{"index": 0, "id": "b", "function": f("key", "{\"combo\":\"return\"}")}])),
            ],
            // No numbers.
            vec![event(json!([{"id": "a", "function": f("press", "{\"id\":1}")}, {"id": "b", "function": f("key", "{\"combo\":\"return\"}")}]))],
            // No numbers, and the arguments in pieces.
            vec![
                event(json!([{"id": "a", "function": f("press", "{\"id\"")}])),
                event(json!([{"function": {"arguments": ":1}"}}])),
                event(json!([{"id": "b", "function": f("key", "{\"combo\":")}])),
                event(json!([{"id": "b", "function": {"arguments": "\"return\"}"}}])),
            ],
            // No ids, and no blank line at the end.
            vec![
                event(json!([{"index": 0, "function": f("press", "{\"id\":1}")}])),
                event(json!([{"index": 1, "function": f("key", "{\"combo\":\"return\"}")}])).trim_end().to_string(),
            ],
        ];
        for (i, w) in ways.into_iter().enumerate() {
            let got = calls_from(w).await;
            assert_eq!(got.iter().map(|(_, n, a)| (n.clone(), a.clone())).collect::<Vec<_>>(), vec![press.clone(), key.clone()], "way {i}");
            assert!(!got[0].0.is_empty() && !got[1].0.is_empty() && got[0].0 != got[1].0, "way {i} needs two ids: {got:?}");
        }
    }

    #[test]
    fn arguments_that_did_not_parse_go_back_as_an_empty_object() {
        let m = Message::assistant(None, vec![ToolCall { id: "a".into(), name: "press".into(), arguments: Value::Null }]);
        assert_eq!(m.to_wire()["tool_calls"][0]["function"]["arguments"], "{}");
    }

    #[tokio::test]
    async fn one_hiccup_is_retried_and_real_errors_say_what_to_do() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let n = std::sync::Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        let (base, hits) = testutil::spawn(move |_| match n2.fetch_add(1, Ordering::SeqCst) {
            0 => (502, "<html>bad gateway</html>".into()),
            _ => (200, "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]\n\n".to_string()),
        })
        .await;
        // The test server is on this machine: name it the way a cloud service would look.
        let mut c = OpenAiCompat::new(&base, "k", "OpenRouter");
        c.cloud_for_test = true;
        assert_eq!(c.chat(req("m", false), &|_| {}).await.unwrap().text, "hello");
        assert_eq!(hits.lock().unwrap().len(), 2);

        for (status, want) in [(401, "did not accept your key"), (402, "out of credit"), (404, "does not have the model \"m\""), (429, "Wait a minute"), (503, "problem on its side"), (418, "error (418)")] {
            let (base, hits) = testutil::spawn(move |_| (status, r#"{"error":{"message":"why"}}"#.into())).await;
            let mut c = OpenAiCompat::new(&base, "k", "OpenRouter");
            c.cloud_for_test = true;
            let e = c.chat(req("m", false), &|_| {}).await.unwrap_err().to_string();
            assert!(e.contains(want) && e.contains("why"), "{status}: {e}");
            assert_eq!(hits.lock().unwrap().len(), if matches!(status, 429 | 503) { 1 + TRY_AGAIN.len() } else { 1 }, "{status}");
        }
        let mut c = OpenAiCompat::new("http://127.0.0.1:1", "k", "OpenRouter");
        c.cloud_for_test = true;
        let e = c.chat(req("m", false), &|_| {}).await.unwrap_err();
        assert!(e.to_string().contains("Check the internet connection"), "{e:#}");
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
        let mut p = PartialCall { id: "x".into(), name: "type_text".into(), args: "{\"text\":\"hi\"}".into(), ..Default::default() };
        let c = finish_call(&mut p).unwrap();
        assert_eq!(c.arguments["text"], "hi");
        assert!(finish_call(&mut p).is_none());
    }
}
