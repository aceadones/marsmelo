//! Models that run on this Mac: Ollama, LM Studio, or any OpenAI-compatible server.
//!
//! Screen text and screenshots sent to these never leave the Mac, so this is the way to use
//! Marsmelo with "Local only" on. What lives here:
//!
//! * [`scan`] / [`inspect`]: find the running servers and list what they have installed. Each server
//!   is asked through its own model-info API (Ollama `/api/show`, LM Studio `/api/v1/models`) so a
//!   model is marked as accepting images or calling tools from what the server says, not from its
//!   name. Older servers that do not say fall back to a name guess, and the model is marked as guessed.
//! * [`recommend`]: the best installed model that can see pictures and call tools; plain advice
//!   (with a concrete model to pull) when there is none.
//! * [`profile_for`]: how much to trim for small models (shorter screen list, fewer tools).
//!
//! No API key is ever needed or sent.

use crate::recommend::{local_tools_likely, size_billions};
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

/// Where Ollama listens by default.
pub const OLLAMA_ROOT: &str = "http://127.0.0.1:11434";
/// Where LM Studio's server listens by default.
pub const LMSTUDIO_ROOT: &str = "http://127.0.0.1:1234";

/// A model needs at least this much context to hold Marsmelo's instructions, tools and a screen.
pub const MIN_CONTEXT: u64 = 8192;
/// At most this many models are asked for details (Ollama needs one request per model).
const MAX_DETAILED: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    Ollama,
    LmStudio,
    /// Any other OpenAI-compatible server (llama.cpp, LocalAI, vLLM...).
    Other,
}

impl ServerKind {
    pub fn label(self) -> &'static str {
        match self {
            ServerKind::Ollama => "Ollama",
            ServerKind::LmStudio => "LM Studio",
            ServerKind::Other => "Local server",
        }
    }
}

/// Where a model's "accepts images" and "calls tools" answers came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// The server said so.
    Server,
    /// The server could not say: guessed from the model's name.
    Guess,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LocalModel {
    /// What to send as `model`.
    pub id: String,
    pub name: String,
    /// Billions of parameters, when known.
    pub params_b: Option<f64>,
    pub size_bytes: Option<u64>,
    pub quant: Option<String>,
    /// The most the model supports.
    pub max_context: Option<u64>,
    /// The context it is loaded with right now (what actually limits a request).
    pub loaded_context: Option<u64>,
    pub vision: bool,
    pub tools: bool,
    pub embedding: bool,
    pub loaded: bool,
    pub basis: Basis,
}

impl LocalModel {
    fn bare(id: &str) -> Self {
        LocalModel {
            id: id.into(),
            name: id.into(),
            params_b: size_billions(id),
            size_bytes: None,
            quant: None,
            max_context: None,
            loaded_context: None,
            vision: false,
            tools: false,
            embedding: false,
            loaded: false,
            basis: Basis::Guess,
        }
    }

    /// Set when the model is loaded with less context than Marsmelo needs.
    pub fn context_warning(&self, kind: ServerKind) -> Option<String> {
        let c = self.loaded_context.filter(|c| *c < MIN_CONTEXT)?;
        let fix = match kind {
            ServerKind::Ollama => "In Ollama: Settings, Context length (or set OLLAMA_CONTEXT_LENGTH=16384), then reload the model.",
            ServerKind::LmStudio => "In LM Studio: reload the model with Context Length 16384 or more.",
            ServerKind::Other => "Start the server with a context of at least 16384 tokens.",
        };
        Some(format!("Loaded with a context of only {c} tokens: Marsmelo's instructions and the screen need at least {MIN_CONTEXT}. {fix}"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LocalServer {
    pub kind: ServerKind,
    pub label: String,
    /// Address without a path, e.g. `http://127.0.0.1:11434`.
    pub root_url: String,
    /// The OpenAI-compatible base to talk to: `root_url` + `/v1`.
    pub api_url: String,
    pub version: Option<String>,
    pub models: Vec<LocalModel>,
}

/// Why a server could not be read.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum LocalError {
    /// Nothing is listening there.
    NotRunning(String, String),
    TimedOut(String),
    /// Something answered, but not like a model server.
    NotAServer(String),
    Http(u16, String),
}

impl std::fmt::Display for LocalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LocalError::NotRunning(label, url) => write!(f, "{label} is not running at {}. Start it, then try again.", host_of(url)),
            LocalError::TimedOut(url) => write!(f, "{} did not answer in time. If it is still starting, wait a moment and try again.", host_of(url)),
            LocalError::NotAServer(url) => write!(f, "{} answered, but not like Ollama, LM Studio or another OpenAI-compatible server.", host_of(url)),
            LocalError::Http(code, msg) => write!(f, "The server answered {code}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }),
        }
    }
}

impl std::error::Error for LocalError {}

/// One address that was tried.
#[derive(Clone, Debug, Serialize)]
pub struct Probe {
    pub kind: ServerKind,
    pub label: String,
    pub root_url: String,
    pub running: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Scan {
    pub probes: Vec<Probe>,
    pub servers: Vec<LocalServer>,
    pub recommendation: Recommendation,
    /// Memory of this Mac in GB, when known.
    pub ram_gb: Option<f64>,
}

// ------------------------------------------------------------------ addresses

/// The part of an address Marsmelo talks to: scheme and host, no path. Accepts `localhost:11434`,
/// `http://127.0.0.1:1234/v1` and the like.
pub fn normalize_root(input: &str) -> String {
    let s = input.trim();
    let s = if s.contains("://") { s.to_string() } else { format!("http://{s}") };
    let (scheme, rest) = s.split_once("://").unwrap_or(("http", &s));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    format!("{}://{}", scheme.to_lowercase(), authority.to_lowercase())
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url).to_string()
}

/// Is this address on this Mac (localhost, 127.x, ::1)? Userinfo tricks like
/// `http://localhost@evil.example` and look-alike names do not pass.
pub fn is_local_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(h) = host_port.strip_prefix('[') {
        h.split(']').next().unwrap_or(h).to_string()
    } else {
        host_port.split(':').next().unwrap_or(host_port).to_string()
    }
    .to_lowercase();
    let parts: Vec<&str> = host.split('.').collect();
    host == "localhost" || host.ends_with(".localhost") || host == "::1" || (parts.len() == 4 && parts[0] == "127" && parts.iter().all(|p| p.parse::<u8>().is_ok()))
}

/// Memory of this Mac in GB.
pub fn mac_ram_gb() -> Option<f64> {
    let out = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    let bytes: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some((bytes / 1024.0 / 1024.0 / 1024.0 * 10.0).round() / 10.0)
}

// ------------------------------------------------------------------ http

fn client(total_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(1500))
        .timeout(Duration::from_secs(total_secs))
        .no_proxy()
        .build()
        .expect("http client")
}

fn net_error(label: &str, root: &str, e: &reqwest::Error) -> LocalError {
    if e.is_timeout() { LocalError::TimedOut(root.into()) } else if e.is_connect() { LocalError::NotRunning(label.into(), root.into()) } else { LocalError::Http(0, e.to_string().chars().take(120).collect()) }
}

async fn request(c: &reqwest::Client, label: &str, root: &str, path: &str, body: Option<Value>) -> Result<Value, LocalError> {
    let url = format!("{root}{path}");
    let rb = match &body {
        Some(b) => c.post(&url).json(b),
        None => c.get(&url),
    };
    let resp = rb.send().await.map_err(|e| net_error(label, root, &e))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status != 200 {
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().or_else(|| v["error"].as_str()).map(str::to_string)).unwrap_or_else(|| text.chars().take(120).collect());
        return Err(LocalError::Http(status, msg));
    }
    serde_json::from_str(&text).map_err(|_| LocalError::NotAServer(root.into()))
}

// ------------------------------------------------------------------ name guesses

const VISION_WORDS: &[&str] = &[
    "-vl", "vl:", "vl-", "llava", "vision", "minicpm-v", "moondream", "bakllava", "pixtral", "gemma3", "gemma-3", "gemma4", "gemma-4", "internvl", "smolvlm", "mistral-small3", "granite3.2-vision",
];
const EMBED_WORDS: &[&str] = &["embed", "rerank", "bge-", "minilm", "e5-"];

fn guess_vision(id: &str) -> bool {
    let id = id.to_lowercase();
    VISION_WORDS.iter().any(|w| id.contains(w))
}

fn guess_embedding(id: &str) -> bool {
    let id = id.to_lowercase();
    EMBED_WORDS.iter().any(|w| id.contains(w))
}

fn finish_guess(m: &mut LocalModel) {
    m.vision = guess_vision(&m.id);
    m.tools = local_tools_likely(&m.id);
    m.embedding = guess_embedding(&m.id);
    m.basis = Basis::Guess;
}

fn parse_params(s: &str) -> Option<f64> {
    // "8.2B", "30.5B", "751M", "26B-A4B"
    let t = s.trim().to_uppercase();
    let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let n: f64 = t[..end].parse().ok()?;
    match t[end..].chars().next() {
        Some('B') => Some(n),
        Some('M') => Some(n / 1000.0),
        Some('T') => Some(n * 1000.0),
        _ => None,
    }
}

// ------------------------------------------------------------------ Ollama

/// `/api/tags` entries into bare models (no capabilities yet).
pub fn parse_ollama_tags(v: &Value) -> Vec<LocalModel> {
    v["models"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["name"].as_str().or_else(|| m["model"].as_str())?;
                    let mut lm = LocalModel::bare(id);
                    lm.size_bytes = m["size"].as_u64();
                    lm.params_b = m["details"]["parameter_size"].as_str().and_then(parse_params).or(lm.params_b);
                    lm.quant = m["details"]["quantization_level"].as_str().map(str::to_string);
                    finish_guess(&mut lm);
                    if let Some(f) = m["details"]["families"].as_array() {
                        lm.vision |= f.iter().any(|x| matches!(x.as_str(), Some("clip") | Some("mllama")));
                    }
                    Some(lm)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Fold an `/api/show` reply into a model: Ollama's own list of what the model can do.
/// Replies from servers old enough to have no `capabilities` leave the name guess in place.
pub fn apply_ollama_show(m: &mut LocalModel, v: &Value) {
    if let Some(info) = v["model_info"].as_object() {
        if let Some(c) = info.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, x)| x.as_u64()) {
            m.max_context = Some(c);
        }
        if m.params_b.is_none() {
            m.params_b = info.get("general.parameter_count").and_then(Value::as_f64).map(|n| n / 1e9);
        }
    }
    if let Some(caps) = v["capabilities"].as_array() {
        let has = |w: &str| caps.iter().any(|c| c == w);
        m.vision = has("vision");
        m.tools = has("tools");
        m.embedding = has("embedding") && !has("completion");
        m.basis = Basis::Server;
    } else if let Some(t) = v["template"].as_str() {
        // Before capabilities existed, a tool template meant tool support.
        if t.contains(".Tools") {
            m.tools = true;
        }
    }
}

/// Mark what `/api/ps` says is loaded, and with how much context.
pub fn apply_ollama_ps(models: &mut [LocalModel], v: &Value) {
    for r in v["models"].as_array().into_iter().flatten() {
        let Some(name) = r["name"].as_str().or_else(|| r["model"].as_str()) else { continue };
        if let Some(m) = models.iter_mut().find(|m| m.id == name) {
            m.loaded = true;
            m.loaded_context = r["context_length"].as_u64();
        }
    }
}

async fn inspect_ollama(c: &reqwest::Client, root: &str) -> Result<LocalServer, LocalError> {
    let tags = request(c, "Ollama", root, "/api/tags", None).await?;
    if !tags["models"].is_array() {
        return Err(LocalError::NotAServer(root.into()));
    }
    let mut models = parse_ollama_tags(&tags);
    models.sort_by(|a, b| a.id.cmp(&b.id));
    // One /api/show per model, all at once.
    let shows = join_all(models.iter().take(MAX_DETAILED).map(|m| request(c, "Ollama", root, "/api/show", Some(json!({"model": m.id}))))).await;
    for (m, s) in models.iter_mut().zip(shows) {
        if let Ok(v) = s {
            apply_ollama_show(m, &v);
        }
    }
    if let Ok(ps) = request(c, "Ollama", root, "/api/ps", None).await {
        apply_ollama_ps(&mut models, &ps);
    }
    let version = request(c, "Ollama", root, "/api/version", None).await.ok().and_then(|v| v["version"].as_str().map(str::to_string));
    Ok(LocalServer { kind: ServerKind::Ollama, label: "Ollama".into(), root_url: root.into(), api_url: format!("{root}/v1"), version, models })
}

// ------------------------------------------------------------------ LM Studio

/// LM Studio's current `GET /api/v1/models`.
pub fn parse_lmstudio_v1(v: &Value) -> Option<Vec<LocalModel>> {
    let arr = v["models"].as_array()?;
    Some(
        arr.iter()
            .filter_map(|m| {
                let id = m["key"].as_str()?;
                let mut lm = LocalModel::bare(id);
                lm.name = m["display_name"].as_str().unwrap_or(id).to_string();
                lm.params_b = m["params_string"].as_str().and_then(parse_params).or(lm.params_b);
                lm.size_bytes = m["size_bytes"].as_u64();
                lm.quant = m["quantization"]["name"].as_str().map(str::to_string);
                lm.max_context = m["max_context_length"].as_u64();
                lm.embedding = m["type"] == "embedding";
                let inst = m["loaded_instances"].as_array();
                lm.loaded = inst.is_some_and(|a| !a.is_empty());
                lm.loaded_context = inst.and_then(|a| a.iter().filter_map(|i| i["config"]["context_length"].as_u64()).min());
                match m["capabilities"].as_object() {
                    Some(c) => {
                        lm.vision = c.get("vision").and_then(Value::as_bool).unwrap_or(false);
                        lm.tools = c.get("trained_for_tool_use").and_then(Value::as_bool).unwrap_or(false);
                        lm.basis = Basis::Server;
                    }
                    None if lm.embedding => lm.basis = Basis::Server,
                    None => {
                        lm.vision = guess_vision(id);
                        lm.tools = local_tools_likely(id);
                    }
                }
                Some(lm)
            })
            .filter(|m| m.embedding || !m.id.is_empty())
            .collect(),
    )
}

/// LM Studio's older `GET /api/v0/models` (`type` is llm, vlm or embeddings).
pub fn parse_lmstudio_v0(v: &Value) -> Option<Vec<LocalModel>> {
    let arr = v["data"].as_array()?;
    Some(
        arr.iter()
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                let mut lm = LocalModel::bare(id);
                lm.max_context = m["max_context_length"].as_u64();
                lm.loaded = m["state"] == "loaded";
                lm.loaded_context = if lm.loaded { m["loaded_context_length"].as_u64() } else { None };
                lm.quant = m["quantization"].as_str().map(str::to_string);
                let ty = m["type"].as_str().unwrap_or("");
                lm.embedding = ty == "embeddings" || ty == "embedding";
                lm.vision = ty == "vlm";
                lm.tools = match m["capabilities"].as_array() {
                    Some(c) => c.iter().any(|x| x == "tool_use"),
                    None => local_tools_likely(id),
                };
                lm.basis = if ty.is_empty() { Basis::Guess } else { Basis::Server };
                Some(lm)
            })
            .collect(),
    )
}

/// Plain OpenAI-style `GET /v1/models`: only ids, so everything else is a guess.
pub fn parse_openai_ids(v: &Value) -> Option<Vec<LocalModel>> {
    let arr = v["data"].as_array()?;
    Some(
        arr.iter()
            .filter_map(|m| m["id"].as_str())
            .map(|id| {
                let mut lm = LocalModel::bare(id);
                finish_guess(&mut lm);
                lm
            })
            .collect(),
    )
}

async fn inspect_lmstudio(c: &reqwest::Client, root: &str) -> Result<LocalServer, LocalError> {
    let mut models = None;
    let mut first_err = None;
    match request(c, "LM Studio", root, "/api/v1/models", None).await {
        Ok(v) => models = parse_lmstudio_v1(&v),
        Err(e @ (LocalError::NotRunning(..) | LocalError::TimedOut(_))) => return Err(e),
        Err(e) => first_err = Some(e),
    }
    if models.is_none() {
        match request(c, "LM Studio", root, "/api/v0/models", None).await {
            Ok(v) => models = parse_lmstudio_v0(&v),
            Err(e) => first_err = first_err.or(Some(e)),
        }
    }
    if models.is_none() {
        // A build with neither native API: the OpenAI list still names the models.
        match request(c, "LM Studio", root, "/v1/models", None).await {
            Ok(v) => models = parse_openai_ids(&v),
            Err(e) => first_err = first_err.or(Some(e)),
        }
    }
    let mut models = models.ok_or_else(|| first_err.unwrap_or(LocalError::NotAServer(root.into())))?;
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(LocalServer { kind: ServerKind::LmStudio, label: "LM Studio".into(), root_url: root.into(), api_url: format!("{root}/v1"), version: None, models })
}

async fn inspect_other(c: &reqwest::Client, root: &str) -> Result<LocalServer, LocalError> {
    let v = request(c, "Local server", root, "/v1/models", None).await?;
    let mut models = parse_openai_ids(&v).ok_or_else(|| LocalError::NotAServer(root.into()))?;
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(LocalServer { kind: ServerKind::Other, label: "Local server".into(), root_url: root.into(), api_url: format!("{root}/v1"), version: None, models })
}

/// Read one server. `kind` says which API to speak; `Other` tries each in turn (Ollama's, then LM Studio's,
/// then the plain OpenAI list), which is what a custom address needs.
pub async fn inspect(kind: ServerKind, root_or_url: &str) -> Result<LocalServer, LocalError> {
    let root = normalize_root(root_or_url);
    let c = client(6);
    match kind {
        ServerKind::Ollama => inspect_ollama(&c, &root).await,
        ServerKind::LmStudio => inspect_lmstudio(&c, &root).await,
        ServerKind::Other => {
            match inspect_ollama(&c, &root).await {
                Ok(s) => return Ok(s),
                Err(e @ (LocalError::NotRunning(..) | LocalError::TimedOut(_))) => return Err(e),
                Err(_) => {}
            }
            if let Ok(s) = inspect_lmstudio_strict(&c, &root).await {
                return Ok(s);
            }
            inspect_other(&c, &root).await
        }
    }
}

/// LM Studio's native API only (no OpenAI fallback), to tell it apart from other servers.
async fn inspect_lmstudio_strict(c: &reqwest::Client, root: &str) -> Result<LocalServer, LocalError> {
    let mut models = None;
    for path in ["/api/v1/models", "/api/v0/models"] {
        if let Ok(v) = request(c, "LM Studio", root, path, None).await {
            models = if path.ends_with("v1/models") { parse_lmstudio_v1(&v) } else { parse_lmstudio_v0(&v) };
            if models.is_some() {
                break;
            }
        }
    }
    let mut models = models.ok_or_else(|| LocalError::NotAServer(root.into()))?;
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(LocalServer { kind: ServerKind::LmStudio, label: "LM Studio".into(), root_url: root.into(), api_url: format!("{root}/v1"), version: None, models })
}

/// Look for Ollama and LM Studio on their usual ports, plus any `extra` addresses, all at once.
/// `ram_gb` (see [`mac_ram_gb`]) lets the recommendation skip models too big for this Mac.
pub async fn scan(extra: &[String], ram_gb: Option<f64>) -> Scan {
    let mut targets: Vec<(ServerKind, String)> = vec![(ServerKind::Ollama, OLLAMA_ROOT.into()), (ServerKind::LmStudio, LMSTUDIO_ROOT.into())];
    for e in extra.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        let root = normalize_root(e);
        let same = |r: &str| r.replace("localhost", "127.0.0.1") == root.replace("localhost", "127.0.0.1");
        if !targets.iter().any(|(_, r)| same(r)) {
            targets.push((ServerKind::Other, root));
        }
    }
    scan_targets(targets, ram_gb).await
}

/// [`scan`] on exactly these addresses.
pub async fn scan_targets(targets: Vec<(ServerKind, String)>, ram_gb: Option<f64>) -> Scan {
    let results = join_all(targets.iter().map(|(k, r)| inspect(*k, r))).await;
    let mut probes = vec![];
    let mut servers = vec![];
    for ((kind, root), res) in targets.into_iter().zip(results) {
        match res {
            Ok(s) => {
                probes.push(Probe { kind: s.kind, label: s.label.clone(), root_url: root, running: true, error: None });
                servers.push(s);
            }
            Err(e) => probes.push(Probe { kind, label: kind.label().into(), root_url: root, running: false, error: Some(e.to_string()) }),
        }
    }
    let recommendation = recommend(&servers, ram_gb);
    Scan { probes, servers, recommendation, ram_gb }
}

/// Download a model into Ollama. `on` gets each line's status with the bytes done and in all.
/// Only ever called from a click on the button that names the model and its size.
pub async fn pull(root: &str, model: &str, on: impl Fn(&str, u64, u64)) -> Result<(), String> {
    use futures_util::StreamExt;
    if !is_local_url(root) {
        return Err("That address is not on this Mac".into());
    }
    let http = reqwest::Client::builder().connect_timeout(Duration::from_millis(1500)).read_timeout(Duration::from_secs(120)).no_proxy().build().map_err(|e| e.to_string())?;
    let res = http.post(format!("{}/api/pull", root.trim_end_matches('/'))).json(&json!({"model": model, "stream": true})).send().await.map_err(|_| "Ollama is not running. Open it, then try again.".to_string())?;
    if !res.status().is_success() {
        return Err(format!("Ollama refused the download ({})", res.status()));
    }
    let (mut body, mut buf, mut done) = (res.bytes_stream(), Vec::new(), false);
    while let Some(part) = body.next().await {
        buf.extend_from_slice(&part.map_err(|_| "The download was interrupted. Try again: it goes on where it stopped.".to_string())?);
        while let Some(end) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=end).collect();
            let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
            if let Some(e) = v["error"].as_str() {
                return Err(e.to_string());
            }
            let status = v["status"].as_str().unwrap_or("");
            done |= status == "success";
            on(status, v["completed"].as_u64().unwrap_or(0), v["total"].as_u64().unwrap_or(0));
        }
    }
    if done { Ok(()) } else { Err("The download stopped before the end. Try again: it goes on where it stopped.".into()) }
}

// ------------------------------------------------------------------ recommendation

/// A model Marsmelo could use, with where it lives.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub server: ServerKind,
    pub server_label: String,
    pub api_url: String,
    pub model: String,
    pub vision: bool,
    pub tools: bool,
    pub guessed: bool,
    pub why: String,
    pub warnings: Vec<String>,
}

/// Something to download, with the exact command.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pull {
    pub model: String,
    pub server: ServerKind,
    /// "ollama pull qwen3-vl:8b" or "lms get qwen/qwen3-vl-8b".
    pub command: String,
    pub size: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Advice {
    pub headline: String,
    pub detail: String,
    pub pulls: Vec<Pull>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recommendation {
    /// The model to use, if one installed model is good enough.
    pub best: Option<Choice>,
    /// Other usable models, best first.
    pub others: Vec<Choice>,
    /// Set when there is nothing suitable, or the best one cannot see pictures.
    pub advice: Option<Advice>,
}

/// Vision models that call tools, by memory of the Mac. Edit here when better ones come out.
/// (Ollama name, size, LM Studio name).
const PULLS: &[(f64, &str, &str, &str)] = &[
    (32.0, "qwen3-vl:30b", "20 GB", "qwen/qwen3-vl-30b"),
    (15.5, "qwen3-vl:8b", "6 GB", "qwen/qwen3-vl-8b"),
    (0.0, "qwen3-vl:4b", "3 GB", "qwen/qwen3-vl-4b"),
];

/// What to download for a Mac with `ram_gb` of memory (16 GB when unknown).
pub fn pull_for(kind: ServerKind, ram_gb: Option<f64>) -> Pull {
    let ram = ram_gb.unwrap_or(16.0);
    let (_, ollama, size, lms) = PULLS.iter().find(|(min, ..)| ram >= *min).unwrap_or(&PULLS[PULLS.len() - 1]);
    if kind == ServerKind::LmStudio {
        Pull { model: lms.to_string(), server: kind, command: format!("lms get {lms}"), size: size.to_string() }
    } else {
        Pull { model: ollama.to_string(), server: ServerKind::Ollama, command: format!("ollama pull {ollama}"), size: size.to_string() }
    }
}

fn fits(m: &LocalModel, ram_gb: Option<f64>) -> bool {
    match (m.size_bytes, ram_gb) {
        (Some(b), Some(r)) => (b as f64) <= r * 1024.0 * 1024.0 * 1024.0 * 0.65,
        _ => true,
    }
}

/// Bigger helps up to about 32B, then the wait per step costs more than the gain.
fn size_score(m: &LocalModel) -> f64 {
    let p = m.params_b.unwrap_or(8.0);
    if p > 34.0 { 34.0 - (p - 34.0) * 0.25 } else { p }
}

fn choice(kind: ServerKind, label: &str, api: &str, m: &LocalModel, ram_gb: Option<f64>) -> Choice {
    let mut warnings = vec![];
    if !m.vision {
        warnings.push("Cannot look at pictures, so \"find on screen\" will not work. Everything that has a name in the app still does.".to_string());
    }
    if let Some(w) = m.context_warning(kind) {
        warnings.push(w);
    }
    if !fits(m, ram_gb) {
        warnings.push("Probably too big for this Mac's memory: expect it to be very slow.".into());
    }
    if m.params_b.is_some_and(|p| p > 34.0) {
        warnings.push("A big model: expect many seconds per step.".into());
    }
    if m.basis == Basis::Guess {
        warnings.push(format!("{label} did not say what this model can do, so this is a guess from its name."));
    }
    let why = match (m.vision, m.tools) {
        (true, true) => "Installed, looks at pictures and calls tools",
        (false, true) => "Installed and calls tools",
        _ => "Installed",
    };
    Choice {
        server: kind,
        server_label: label.into(),
        api_url: api.into(),
        model: m.id.clone(),
        vision: m.vision,
        tools: m.tools,
        guessed: m.basis == Basis::Guess,
        why: why.into(),
        warnings,
    }
}

/// Pick the best installed model across the servers that are running.
///
/// A model needs tool calling to work with Marsmelo at all. Among those, ones that fit in this Mac's memory
/// come first, then ones that also accept images, then ones with enough context loaded, then ones already
/// loaded, then the biggest up to about 32B.
pub fn recommend(servers: &[LocalServer], ram_gb: Option<f64>) -> Recommendation {
    let mut cands: Vec<(&LocalServer, &LocalModel)> = servers.iter().flat_map(|s| s.models.iter().map(move |m| (s, m))).filter(|(_, m)| !m.embedding && m.tools).collect();
    cands.sort_by(|(_, a), (_, b)| {
        let key = |m: &LocalModel| (fits(m, ram_gb), m.vision, m.loaded_context.is_none_or(|c| c >= MIN_CONTEXT), m.loaded);
        key(b).cmp(&key(a)).then(size_score(b).total_cmp(&size_score(a))).then(a.id.cmp(&b.id))
    });
    let mut seen = HashSet::new();
    let mut all: Vec<Choice> = cands
        .iter()
        .filter(|(s, m)| seen.insert((s.root_url.clone(), m.id.clone())))
        .map(|(s, m)| choice(s.kind, &s.label, &s.api_url, m, ram_gb))
        .collect();
    let best = if all.is_empty() { None } else { Some(all.remove(0)) };
    let advice = advice_for(servers, best.as_ref(), ram_gb);
    Recommendation { best, others: all.into_iter().take(4).collect(), advice }
}

fn advice_for(servers: &[LocalServer], best: Option<&Choice>, ram_gb: Option<f64>) -> Option<Advice> {
    let prefer = servers.iter().find(|s| s.kind == ServerKind::LmStudio && !servers.iter().any(|o| o.kind == ServerKind::Ollama)).map(|_| ServerKind::LmStudio).unwrap_or(ServerKind::Ollama);
    let pull = pull_for(prefer, ram_gb);
    let mem = ram_gb.map(|r| format!(" for a Mac with {r:.0} GB of memory")).unwrap_or_default();
    if servers.is_empty() {
        return Some(Advice {
            headline: "No local model server is running".into(),
            detail: format!(
                "Install Ollama (ollama.com) or LM Studio (lmstudio.ai), start it, then download a model. Suggested{mem}: {} ({}). Press Scan again afterwards.",
                pull.model, pull.size
            ),
            pulls: vec![pull],
        });
    }
    match best {
        None => {
            let any_models = servers.iter().any(|s| s.models.iter().any(|m| !m.embedding));
            let detail = if any_models {
                format!("None of the installed models can call tools, which Marsmelo needs to click and type. Suggested{mem}: {} ({}), a model that sees pictures and calls tools.", pull.model, pull.size)
            } else {
                format!("Nothing is installed yet. Suggested{mem}: {} ({}), a model that sees pictures and calls tools.", pull.model, pull.size)
            };
            Some(Advice { headline: "No installed model is suitable".into(), detail, pulls: vec![pull] })
        }
        Some(b) if !b.vision => Some(Advice {
            headline: "The best installed model cannot look at pictures".into(),
            detail: format!("It works for anything the app names. To let Marsmelo also find things it cannot read from the screen list, download {} ({}).", pull.model, pull.size),
            pulls: vec![pull],
        }),
        Some(_) => None,
    }
}

// ------------------------------------------------------------------ model profile

/// How hard a model should be asked to work. Local and small models are slower and lose track of long
/// prompts, so they get a shorter screen list, fewer tools and more patience.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Profile {
    pub local: bool,
    pub small: bool,
    /// Most elements of the screen list sent.
    pub max_nodes: usize,
    /// Most characters of the screen list sent.
    pub max_screen_chars: usize,
    pub max_tokens: u32,
    /// Send only the core tools and a shorter prompt.
    pub slim: bool,
    /// How long one request may run.
    pub request_secs: u64,
}

/// Models up to this size are "small".
pub const SMALL_B: f64 = 14.0;

pub fn profile_for(base_url: &str, model: &str) -> Profile {
    let local = is_local_url(base_url);
    if !local {
        return Profile { local: false, small: false, max_nodes: 400, max_screen_chars: usize::MAX, max_tokens: 1200, slim: false, request_secs: 120 };
    }
    // An unnamed size on this Mac is treated as small: slower to be careful than to lose the thread.
    let small = size_billions(model).is_none_or(|b| b <= SMALL_B);
    if small {
        Profile { local, small, max_nodes: 70, max_screen_chars: 6_000, max_tokens: 700, slim: true, request_secs: 900 }
    } else {
        Profile { local, small, max_nodes: 150, max_screen_chars: 14_000, max_tokens: 1000, slim: false, request_secs: 900 }
    }
}

// ------------------------------------------------------------------ chat errors

/// Turn a failed chat request to a local server into something a person can act on.
/// `status` is 0 when the server could not be reached at all.
pub fn explain_chat_error(label: &str, base_url: &str, model: &str, status: u16, body: &str, had_image: bool) -> Option<String> {
    let host = host_of(base_url);
    let low = body.to_lowercase();
    let pull = if label.to_lowercase().contains("lm studio") { format!("lms get {model}") } else { format!("ollama pull {model}") };
    if status == 0 {
        return Some(format!("{label} is not answering at {host}. Start it (open the app), make sure the server is on, then try again."));
    }
    if status == 404 || low.contains("not found") && low.contains("model") {
        return Some(format!("{label} does not have the model \"{model}\". Download it with: {pull}. Or pick another model in Settings."));
    }
    if low.contains("does not support tools") || low.contains("tool use is not supported") || low.contains("doesn't support tools") {
        return Some(format!("The model \"{model}\" cannot call tools, which Marsmelo needs to click and type. Pick another model in Settings, for example {}.", pull_for(ServerKind::Ollama, None).model));
    }
    if had_image && (low.contains("image") || low.contains("vision") || low.contains("multimodal")) && status >= 400 {
        return Some(format!("The model \"{model}\" cannot look at pictures. Pick a vision model in Settings, for example {}.", pull_for(ServerKind::Ollama, None).model));
    }
    if low.contains("context") && (low.contains("exceed") || low.contains("too long") || low.contains("overflow")) {
        return Some(format!("The screen and instructions are longer than {label} lets \"{model}\" read. Raise its context length to 16384 or more, then try again."));
    }
    // "Insufficient credits" (or balance, or quota) is about money, not memory.
    let money = status == 402 || ["credit", "balance", "quota", "fund"].iter().any(|w| low.contains(w));
    if low.contains("failed to load") || low.contains("out of memory") || low.contains("insufficient") && !money {
        return Some(format!("{label} could not load \"{model}\", probably not enough memory. Close other apps or pick a smaller model."));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Req, spawn};

    fn ollama_handler(r: &Req) -> (u16, String) {
        let ok = |v: Value| (200, v.to_string());
        match r.path.as_str() {
            "/api/version" => ok(json!({"version": "0.13.0"})),
            "/api/tags" => ok(json!({"models": [
                {"name": "qwen3-vl:8b", "size": 6_100_000_000u64, "details": {"parameter_size": "8.8B", "quantization_level": "Q4_K_M", "families": ["qwen3vl"]}},
                {"name": "llama3.2:3b", "size": 2_000_000_000u64, "details": {"parameter_size": "3.2B", "quantization_level": "Q4_K_M"}},
                {"name": "gemma3:27b", "size": 17_000_000_000u64, "details": {"parameter_size": "27B"}},
                {"name": "nomic-embed-text:latest", "size": 274_000_000u64, "details": {"parameter_size": "137M"}},
            ]})),
            "/api/ps" => ok(json!({"models": [{"name": "llama3.2:3b", "context_length": 4096}]})),
            "/api/show" => {
                let name = serde_json::from_str::<Value>(&r.body).ok().and_then(|v| v["model"].as_str().map(str::to_string)).unwrap_or_default();
                match name.as_str() {
                    "qwen3-vl:8b" => ok(json!({"capabilities": ["completion", "vision", "tools", "thinking"], "model_info": {"general.architecture": "qwen3vl", "qwen3vl.context_length": 262144}})),
                    "llama3.2:3b" => ok(json!({"capabilities": ["completion", "tools"], "model_info": {"llama.context_length": 131072}})),
                    "gemma3:27b" => ok(json!({"capabilities": ["completion", "vision"], "model_info": {"gemma3.context_length": 131072}})),
                    "nomic-embed-text:latest" => ok(json!({"capabilities": ["embedding"], "model_info": {"nomic-bert.context_length": 2048}})),
                    _ => (404, json!({"error": "model not found"}).to_string()),
                }
            }
            _ => (404, "{}".into()),
        }
    }

    fn lmstudio_handler(r: &Req) -> (u16, String) {
        match r.path.as_str() {
            "/api/v1/models" => (
                200,
                json!({"models": [
                    {"type": "llm", "key": "google/gemma-4-26b-a4b", "display_name": "Gemma 4 26B A4B", "params_string": "26B-A4B", "size_bytes": 17_990_911_801u64,
                     "quantization": {"name": "Q4_K_M"}, "loaded_instances": [{"id": "x", "config": {"context_length": 4096}}], "max_context_length": 262144,
                     "capabilities": {"vision": true, "trained_for_tool_use": true}},
                    {"type": "llm", "key": "deepseek-r1", "display_name": "DeepSeek R1", "params_string": "7B", "loaded_instances": [], "capabilities": {"vision": false, "trained_for_tool_use": false}},
                    {"type": "embedding", "key": "text-embedding-nomic-embed-text-v1.5", "display_name": "Nomic", "loaded_instances": []},
                ]})
                .to_string(),
            ),
            _ => (404, "{}".into()),
        }
    }

    #[test]
    fn addresses_are_normalised_and_checked() {
        assert_eq!(normalize_root("localhost:11434"), "http://localhost:11434");
        assert_eq!(normalize_root("http://127.0.0.1:1234/v1/"), "http://127.0.0.1:1234");
        assert_eq!(normalize_root("HTTPS://Box.local/v1/models"), "https://box.local");
        assert!(is_local_url("http://localhost:11434/v1"));
        assert!(is_local_url("http://127.0.0.1:1234"));
        assert!(is_local_url("http://[::1]:8080/v1"));
        assert!(!is_local_url("http://localhost@evil.example/v1"));
        assert!(!is_local_url("http://localhost.evil.example"));
        assert!(!is_local_url("https://api.openai.com/v1"));
        assert!(!is_local_url("http://192.168.1.20:11434"));
    }

    #[test]
    fn parameter_counts() {
        assert_eq!(parse_params("8.8B"), Some(8.8));
        assert_eq!(parse_params("26B-A4B"), Some(26.0));
        assert_eq!(parse_params("137M"), Some(0.137));
        assert_eq!(parse_params("big"), None);
    }

    #[tokio::test]
    async fn ollama_models_get_flags_from_show() {
        let (base, hits) = spawn(ollama_handler).await;
        let s = inspect(ServerKind::Ollama, &base).await.unwrap();
        assert_eq!((s.kind, s.version.as_deref()), (ServerKind::Ollama, Some("0.13.0")));
        assert!(s.api_url.ends_with("/v1"));
        let m = |id: &str| s.models.iter().find(|m| m.id == id).unwrap();
        let q = m("qwen3-vl:8b");
        assert!(q.vision && q.tools && q.basis == Basis::Server);
        assert_eq!((q.params_b, q.max_context, q.quant.as_deref()), (Some(8.8), Some(262144), Some("Q4_K_M")));
        assert!(!m("llama3.2:3b").vision && m("llama3.2:3b").tools);
        assert!(m("llama3.2:3b").loaded && m("llama3.2:3b").loaded_context == Some(4096));
        assert!(m("gemma3:27b").vision && !m("gemma3:27b").tools);
        assert!(m("nomic-embed-text:latest").embedding);
        assert_eq!(hits.lock().unwrap().iter().filter(|p| *p == "/api/show").count(), 4);
    }

    #[tokio::test]
    async fn old_ollama_without_capabilities_falls_back_to_names() {
        let (base, _) = spawn(|r| match r.path.as_str() {
            "/api/tags" => (200, json!({"models": [{"name": "llava:7b", "size": 4_000_000_000u64, "details": {"families": ["llama", "clip"]}}, {"name": "qwen2.5:7b", "size": 4_000_000_000u64, "details": {}}]}).to_string()),
            "/api/show" => (200, json!({"template": "{{ if .Tools }}", "model_info": {}}).to_string()),
            _ => (404, "{}".into()),
        })
        .await;
        let s = inspect(ServerKind::Ollama, &base).await.unwrap();
        let llava = s.models.iter().find(|m| m.id == "llava:7b").unwrap();
        assert!(llava.vision && llava.basis == Basis::Guess);
        assert!(s.models.iter().find(|m| m.id == "qwen2.5:7b").unwrap().tools);
        let c = choice(ServerKind::Ollama, "Ollama", &s.api_url, llava, None);
        assert!(c.guessed && c.warnings.iter().any(|w| w.contains("guess")));
    }

    #[tokio::test]
    async fn lmstudio_flags_and_loaded_context() {
        let (base, _) = spawn(lmstudio_handler).await;
        let s = inspect(ServerKind::LmStudio, &base).await.unwrap();
        let g = s.models.iter().find(|m| m.id == "google/gemma-4-26b-a4b").unwrap();
        assert!(g.vision && g.tools && g.loaded && g.basis == Basis::Server);
        assert_eq!((g.params_b, g.loaded_context, g.max_context), (Some(26.0), Some(4096), Some(262144)));
        assert!(g.context_warning(ServerKind::LmStudio).unwrap().contains("4096"));
        let r1 = s.models.iter().find(|m| m.id == "deepseek-r1").unwrap();
        assert!(!r1.tools && !r1.vision);
        assert!(s.models.iter().find(|m| m.embedding).is_some());
    }

    #[tokio::test]
    async fn lmstudio_older_v0_api() {
        let (base, _) = spawn(|r| match r.path.as_str() {
            "/api/v0/models" => (
                200,
                json!({"data": [
                    {"id": "qwen2-vl-7b-instruct", "type": "vlm", "state": "loaded", "max_context_length": 32768, "loaded_context_length": 16384, "capabilities": ["tool_use"]},
                    {"id": "llama-3.2-3b", "type": "llm", "state": "not-loaded", "capabilities": []},
                    {"id": "nomic-embed", "type": "embeddings", "state": "not-loaded"},
                ]})
                .to_string(),
            ),
            _ => (404, "{}".into()),
        })
        .await;
        let s = inspect(ServerKind::LmStudio, &base).await.unwrap();
        let v = s.models.iter().find(|m| m.id == "qwen2-vl-7b-instruct").unwrap();
        assert!(v.vision && v.tools && v.loaded && v.loaded_context == Some(16384));
        assert!(!s.models.iter().find(|m| m.id == "llama-3.2-3b").unwrap().tools);
        assert!(s.models.iter().find(|m| m.id == "nomic-embed").unwrap().embedding);
    }

    #[tokio::test]
    async fn custom_address_is_recognised_whatever_it_is() {
        // An Ollama behind a custom port.
        let (ol, _) = spawn(ollama_handler).await;
        assert_eq!(inspect(ServerKind::Other, &format!("{ol}/v1")).await.unwrap().kind, ServerKind::Ollama);
        // LM Studio.
        let (lm, _) = spawn(lmstudio_handler).await;
        assert_eq!(inspect(ServerKind::Other, &lm).await.unwrap().kind, ServerKind::LmStudio);
        // Plain OpenAI list (llama.cpp, LocalAI): ids only, flags are guesses.
        let (oa, _) = spawn(|r| if r.path == "/v1/models" { (200, json!({"data": [{"id": "qwen2.5-7b-instruct"}, {"id": "mystery"}]}).to_string()) } else { (404, "{}".into()) }).await;
        let s = inspect(ServerKind::Other, &oa).await.unwrap();
        assert_eq!(s.kind, ServerKind::Other);
        assert!(s.models.iter().all(|m| m.basis == Basis::Guess));
        assert!(s.models.iter().find(|m| m.id == "qwen2.5-7b-instruct").unwrap().tools);
        assert!(!s.models.iter().find(|m| m.id == "mystery").unwrap().tools);
    }

    #[tokio::test]
    async fn errors_say_what_is_wrong() {
        let dead = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        let e = inspect(ServerKind::Ollama, &dead).await.unwrap_err();
        assert!(matches!(e, LocalError::NotRunning(..)), "{e:?}");
        assert!(e.to_string().contains("Ollama is not running at 127.0.0.1"), "{e}");
        let (html, _) = spawn(|_| (200, "<html>hello</html>".into())).await;
        assert!(matches!(inspect(ServerKind::Other, &html).await.unwrap_err(), LocalError::NotAServer(_)));
        let (boom, _) = spawn(|_| (500, json!({"error": {"message": "boom"}}).to_string())).await;
        assert_eq!(inspect(ServerKind::LmStudio, &boom).await.unwrap_err(), LocalError::Http(500, "boom".into()));
    }

    #[tokio::test]
    async fn scan_reports_each_address_and_recommends() {
        // The real default ports are never touched in tests.
        let (ol, _) = spawn(ollama_handler).await;
        let (lm, _) = spawn(lmstudio_handler).await;
        let dead = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        let sc = scan_targets(vec![(ServerKind::Ollama, ol.clone()), (ServerKind::LmStudio, lm), (ServerKind::Other, dead.clone())], Some(16.0)).await;
        assert_eq!((sc.probes.len(), sc.servers.len()), (3, 2));
        assert!(sc.probes.iter().any(|p| p.root_url == ol && p.running));
        let down = sc.probes.iter().find(|p| p.root_url == dead).unwrap();
        assert!(!down.running && down.error.as_deref().unwrap().contains("not running"));
        let best = sc.recommendation.best.as_ref().unwrap();
        assert!(best.vision && best.tools);
    }

    fn lm(id: &str, params: f64, gb: f64, vision: bool, tools: bool) -> LocalModel {
        LocalModel { params_b: Some(params), size_bytes: Some((gb * 1024.0 * 1024.0 * 1024.0) as u64), vision, tools, basis: Basis::Server, ..LocalModel::bare(id) }
    }
    fn server(kind: ServerKind, models: Vec<LocalModel>) -> LocalServer {
        LocalServer { kind, label: kind.label().into(), root_url: "http://127.0.0.1:1".into(), api_url: "http://127.0.0.1:1/v1".into(), version: None, models }
    }

    #[test]
    fn best_is_vision_plus_tools_that_fits() {
        let s = server(ServerKind::Ollama, vec![lm("llama3.1:70b", 70.0, 40.0, false, true), lm("qwen3-vl:8b", 8.0, 6.0, true, true), lm("qwen3-vl:30b", 30.0, 20.0, true, true), lm("llama3.2:3b", 3.0, 2.0, false, true)]);
        // 16 GB Mac: the 30B (20 GB) does not fit, so the 8B wins.
        let r = recommend(std::slice::from_ref(&s), Some(16.0));
        assert_eq!(r.best.as_ref().unwrap().model, "qwen3-vl:8b");
        assert!(r.advice.is_none());
        assert!(r.best.unwrap().warnings.is_empty());
        // 64 GB Mac: the 30B wins.
        assert_eq!(recommend(std::slice::from_ref(&s), Some(64.0)).best.unwrap().model, "qwen3-vl:30b");
        // Memory unknown: still the best vision model, no crash.
        assert!(recommend(&[s], None).best.is_some());
    }

    #[test]
    fn tools_only_model_is_used_but_a_vision_model_is_suggested() {
        let s = server(ServerKind::Ollama, vec![lm("llama3.1:8b", 8.0, 5.0, false, true), lm("gemma3:27b", 27.0, 17.0, true, false)]);
        let r = recommend(&[s], Some(16.0));
        let b = r.best.unwrap();
        assert_eq!(b.model, "llama3.1:8b");
        assert!(b.warnings.iter().any(|w| w.contains("pictures")));
        let a = r.advice.unwrap();
        assert!(a.headline.contains("cannot look at pictures"));
        assert_eq!(a.pulls[0].command, "ollama pull qwen3-vl:8b");
    }

    #[test]
    fn nothing_suitable_names_a_model_to_download() {
        // Installed, but no tool calling.
        let s = server(ServerKind::Ollama, vec![lm("gemma3:27b", 27.0, 17.0, true, false), lm("nomic-embed-text", 0.1, 0.3, false, false)]);
        let r = recommend(&[s], Some(16.0));
        assert!(r.best.is_none());
        let a = r.advice.unwrap();
        assert!(a.headline.contains("No installed model is suitable"));
        assert!(a.detail.contains("None of the installed models can call tools") && a.detail.contains("qwen3-vl:8b"), "{}", a.detail);
        // Nothing at all installed.
        let empty = recommend(&[server(ServerKind::LmStudio, vec![])], Some(8.0));
        let a = empty.advice.unwrap();
        assert!(a.detail.contains("Nothing is installed yet") && a.detail.contains("qwen/qwen3-vl-4b"), "{}", a.detail);
        assert_eq!(a.pulls[0].command, "lms get qwen/qwen3-vl-4b");
        // No server running.
        let none = recommend(&[], Some(32.0));
        assert!(none.best.is_none() && none.advice.unwrap().detail.contains("Install Ollama"));
    }

    #[test]
    fn pulls_follow_memory() {
        assert_eq!(pull_for(ServerKind::Ollama, Some(8.0)).model, "qwen3-vl:4b");
        assert_eq!(pull_for(ServerKind::Ollama, Some(16.0)).model, "qwen3-vl:8b");
        assert_eq!(pull_for(ServerKind::Ollama, Some(64.0)).model, "qwen3-vl:30b");
        assert_eq!(pull_for(ServerKind::Ollama, None).model, "qwen3-vl:8b");
    }

    #[test]
    fn a_loaded_model_with_small_context_is_warned_and_ranked_lower() {
        let mut small_ctx = lm("a-vl:8b", 8.0, 5.0, true, true);
        small_ctx.loaded = true;
        small_ctx.loaded_context = Some(4096);
        let big_ctx = lm("b-vl:7b", 7.0, 4.5, true, true);
        let r = recommend(&[server(ServerKind::Ollama, vec![small_ctx, big_ctx])], Some(16.0));
        assert_eq!(r.best.as_ref().unwrap().model, "b-vl:7b");
        let other = &r.others[0];
        assert!(other.warnings.iter().any(|w| w.contains("4096") && w.contains("Ollama")));
    }

    #[test]
    fn profiles_trim_small_local_models_only() {
        let cloud = profile_for("https://openrouter.ai/api/v1", "deepseek/x");
        assert!(!cloud.local && !cloud.small && !cloud.slim && cloud.max_nodes == 400 && cloud.request_secs == 120);
        let small = profile_for("http://localhost:11434/v1", "qwen3-vl:8b");
        assert!(small.local && small.small && small.slim && small.max_nodes < 100 && small.request_secs >= 600);
        let unknown = profile_for("http://127.0.0.1:1234/v1", "my-model");
        assert!(unknown.small);
        let big = profile_for("http://127.0.0.1:1234/v1", "qwen3-coder-30b");
        assert!(big.local && !big.small && !big.slim && big.max_nodes > small.max_nodes);
    }

    #[test]
    fn chat_errors_are_explained() {
        let e = |status, body: &str, img| explain_chat_error("Ollama", "http://localhost:11434/v1", "qwen3-vl:8b", status, body, img);
        assert!(e(0, "", false).unwrap().contains("not answering at localhost:11434"));
        assert!(e(404, r#"{"error":{"message":"model \"x\" not found, try pulling it first"}}"#, false).unwrap().contains("ollama pull qwen3-vl:8b"));
        assert!(e(400, "registry.ollama.ai/library/gemma3:27b does not support tools", false).unwrap().contains("cannot call tools"));
        assert!(e(400, "this model does not accept image input", true).unwrap().contains("cannot look at pictures"));
        assert!(e(400, "input exceeds the context length", false).unwrap().contains("16384"));
        assert!(e(500, "weird", false).is_none());
        assert!(explain_chat_error("LM Studio", "http://localhost:1234/v1", "x/y", 404, "", false).unwrap().contains("lms get x/y"));
    }
}
