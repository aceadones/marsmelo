//! Connect a model: paste any key and work out the rest.
//!
//! * [`detect_provider`]: from the key's shape (and an optional base URL) the list of
//!   endpoints worth trying. No network.
//! * [`probe`] / [`connect`]: `GET {base}/models` with a short timeout, first 200 wins,
//!   with precise errors (bad key, rate limit, no network, empty list).
//! * [`list_models`]: the models normalised (id, name, context, price per million tokens).
//! * [`speed_check`]: one tiny tool-calling request on the top candidates, run only on request.

use crate::recommend::{self, Estimate, Pick};
use crate::{Brain, ChatRequest, Message, OpenAiCompat, ToolSpec};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

pub const DEEPSEEK_BASE: &str = "https://api.deepseek.com";
pub const OPENAI_BASE: &str = "https://api.openai.com/v1";
pub const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
pub const ANTHROPIC_BASE: &str = "https://api.anthropic.com/v1";
pub const OLLAMA_BASE: &str = "http://localhost:11434/v1";
pub const LMSTUDIO_BASE: &str = "http://localhost:1234/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    OpenRouter,
    DeepSeek,
    OpenAi,
    Gemini,
    Anthropic,
    Ollama,
    LmStudio,
    Custom,
}

impl ProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::OpenRouter => "OpenRouter",
            ProviderKind::DeepSeek => "DeepSeek",
            ProviderKind::OpenAi => "OpenAI",
            ProviderKind::Gemini => "Google Gemini",
            ProviderKind::Anthropic => "Anthropic",
            ProviderKind::Ollama => "Ollama (this Mac)",
            ProviderKind::LmStudio => "LM Studio (this Mac)",
            ProviderKind::Custom => "Custom endpoint",
        }
    }
    pub fn is_local(self) -> bool {
        matches!(self, ProviderKind::Ollama | ProviderKind::LmStudio)
    }
}

/// An endpoint worth trying for a key.
#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub kind: ProviderKind,
    pub label: String,
    pub base_url: String,
    pub needs_key: bool,
    /// False when Marsmelo cannot use this provider's API as is; `note` says why.
    pub supported: bool,
    pub note: Option<String>,
}

fn cand(kind: ProviderKind, base: &str) -> Candidate {
    Candidate {
        kind,
        label: kind.label().into(),
        base_url: base.trim_end_matches('/').into(),
        needs_key: !kind.is_local(),
        supported: true,
        note: None,
    }
}

/// The host of a URL: lowercase, no scheme, userinfo, port or trailing dot. `None` when there is none.
/// Look-alike tricks (`localhost.evil.com`, `https://openrouter.ai@evil.com`) give the real host.
pub fn host_of_url(url: &str) -> Option<String> {
    let u = url.trim();
    let rest = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let host = if let Some(h) = host_port.strip_prefix('[') {
        h.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// `host` is `domain` itself or one of its subdomains (so `openrouter.ai.evil.com` is not `openrouter.ai`).
pub fn host_in_domain(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
}

/// Does the URL say `http://` (no encryption)? A URL with no scheme counts as https.
fn is_plain_http(url: &str) -> bool {
    url.trim().to_lowercase().starts_with("http://")
}

/// Which provider a base URL belongs to. Decided from the real host, never from a substring.
pub fn kind_for_url(url: &str) -> ProviderKind {
    let Some(host) = host_of_url(url) else { return ProviderKind::Custom };
    let port = url.trim().split_once("://").map(|(_, r)| r).unwrap_or(url.trim()).split(['/', '?', '#']).next().unwrap_or("").rsplit_once(':').map(|(_, p)| p.to_string());
    if host_in_domain(&host, "openrouter.ai") {
        ProviderKind::OpenRouter
    } else if host_in_domain(&host, "deepseek.com") {
        ProviderKind::DeepSeek
    } else if host == "api.openai.com" {
        ProviderKind::OpenAi
    } else if host == "generativelanguage.googleapis.com" {
        ProviderKind::Gemini
    } else if host == "api.anthropic.com" {
        ProviderKind::Anthropic
    } else if crate::local::is_local_url(url) && port.as_deref() == Some("11434") {
        ProviderKind::Ollama
    } else if crate::local::is_local_url(url) && port.as_deref() == Some("1234") {
        ProviderKind::LmStudio
    } else {
        ProviderKind::Custom
    }
}

fn anthropic_candidate() -> Candidate {
    let mut c = cand(ProviderKind::Anthropic, ANTHROPIC_BASE);
    c.supported = false;
    c.note = Some(
        "Anthropic's own API is not OpenAI-compatible enough for Marsmelo's step-by-step tool use (its OpenAI-compatibility layer is meant for testing only). \
         Use OpenRouter instead: one OpenRouter key gives you Claude Haiku and every other model."
            .into(),
    );
    c
}

/// Which endpoints to try for this key, best guess first. Pure: no network.
///
/// A base URL hint overrides the guess (the provider is still recognised from the URL).
/// No key and no hint means "something running on this Mac": Ollama, then LM Studio.
pub fn detect_provider(key: &str, hint_base_url: Option<&str>) -> Vec<Candidate> {
    let key = key.trim();
    if let Some(h) = hint_base_url.map(str::trim).filter(|h| !h.is_empty()) {
        let h = if h.contains("://") { h.to_string() } else { format!("https://{h}") };
        let kind = kind_for_url(&h);
        if kind == ProviderKind::Anthropic {
            return vec![anthropic_candidate()];
        }
        let mut c = cand(kind, &h);
        let local = crate::local::is_local_url(&h);
        c.needs_key = !(kind.is_local() || local);
        // A key must never travel in the clear: plain http is only for a server on this Mac.
        if is_plain_http(&h) && !local {
            c.supported = false;
            c.note = Some("That address starts with http://, so a key sent to it could be read on the way. Use an https:// address, or a server running on this Mac.".into());
        }
        return vec![c];
    }
    if key.is_empty() {
        return vec![cand(ProviderKind::Ollama, OLLAMA_BASE), cand(ProviderKind::LmStudio, LMSTUDIO_BASE)];
    }
    if key.starts_with("sk-or-v1-") || key.starts_with("sk-or-") {
        return vec![cand(ProviderKind::OpenRouter, crate::OPENROUTER_BASE)];
    }
    if key.starts_with("sk-ant-") {
        return vec![anthropic_candidate()];
    }
    if key.starts_with("AIza") {
        return vec![cand(ProviderKind::Gemini, GEMINI_BASE)];
    }
    if key.starts_with("sk-proj-") || key.starts_with("sk-svcacct-") || key.starts_with("sk-admin-") {
        return vec![cand(ProviderKind::OpenAi, OPENAI_BASE)];
    }
    if key.starts_with("sk-") {
        // Ambiguous: probe DeepSeek, then OpenAI, until one answers 200.
        return vec![cand(ProviderKind::DeepSeek, DEEPSEEK_BASE), cand(ProviderKind::OpenAi, OPENAI_BASE)];
    }
    Vec::new()
}

// ------------------------------------------------------------------ errors

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum ConnectError {
    /// 401 / 403
    BadKey(String),
    /// 429
    RateLimited(String),
    /// Could not reach the server at all.
    Network(String),
    /// Any other HTTP status.
    Http(u16, String),
    /// 200 but no usable models.
    Empty,
    /// The reply was not a model list.
    NotAModelList(String),
    /// Known, but Marsmelo cannot use it.
    Unsupported(String),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::BadKey(who) => write!(f, "{who} rejected the key (401). Check that you copied all of it, with no spaces."),
            ConnectError::RateLimited(who) => write!(f, "{who} says too many requests (429), or the key is out of credit. Wait a minute and try again."),
            ConnectError::Network(e) => write!(f, "Could not reach the server ({e}). Check your internet connection or the address."),
            ConnectError::Http(code, msg) => write!(f, "The server answered {code}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }),
            ConnectError::Empty => write!(f, "The key works but the server lists no models."),
            ConnectError::NotAModelList(m) => write!(f, "That address did not answer like an OpenAI-compatible server ({m})."),
            ConnectError::Unsupported(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ConnectError {}

/// Map an HTTP status to the error a person can act on.
pub fn map_status(status: u16, who: &str, body: &str) -> ConnectError {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.chars().take(160).collect());
    match status {
        401 | 403 => ConnectError::BadKey(who.into()),
        429 => ConnectError::RateLimited(who.into()),
        s => ConnectError::Http(s, msg),
    }
}

// ------------------------------------------------------------------ models

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    pub context: Option<u64>,
    /// USD per million tokens, when known.
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
    /// The price comes from Marsmelo's built-in table, not from the provider.
    pub price_approx: bool,
    /// `Some(false)` = the provider says no tool calling; `None` = not stated.
    pub tools: Option<bool>,
    pub free: bool,
}

/// A redirect may only stay on the same host: a key is never forwarded somewhere else.
pub fn same_host_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let from = attempt.previous().last().and_then(|u| u.host_str().map(str::to_lowercase));
        let to = attempt.url().host_str().map(str::to_lowercase);
        if attempt.previous().len() < 3 && from.is_some() && from == to { attempt.follow() } else { attempt.stop() }
    })
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(10))
        .redirect(same_host_redirects())
        .build()
        .expect("http client")
}

/// Normalise a `/models` reply. OpenAI-style `data: [...]`, Gemini's `models/` prefixes,
/// OpenRouter's pricing strings and `supported_parameters`, Ollama's bare ids.
pub fn parse_models(kind: ProviderKind, v: &Value) -> Vec<ModelEntry> {
    let arr = v["data"].as_array().or_else(|| v["models"].as_array()).cloned().unwrap_or_default();
    let mut out: Vec<ModelEntry> = arr
        .iter()
        .filter_map(|m| {
            let raw = m["id"].as_str().or_else(|| m["name"].as_str())?;
            let id = raw.strip_prefix("models/").unwrap_or(raw).to_string();
            let name = m["name"].as_str().or_else(|| m["display_name"].as_str()).or_else(|| m["displayName"].as_str()).unwrap_or(&id);
            let name = name.strip_prefix("models/").unwrap_or(name).to_string();
            let context = m["context_length"].as_u64().or_else(|| m["inputTokenLimit"].as_u64()).or_else(|| m["context_window"].as_u64());
            let per_m = |k: &str| m["pricing"][k].as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| m["pricing"][k].as_f64()).map(|x| x * 1e6);
            let (mut price_in, mut price_out, mut price_approx) = (per_m("prompt"), per_m("completion"), false);
            if price_in.is_none() || price_out.is_none() {
                price_in = None;
                price_out = None;
                if kind.is_local() {
                    price_in = Some(0.0);
                    price_out = Some(0.0);
                } else if let Some((i, o)) = recommend::approx_price(&id) {
                    price_in = Some(i);
                    price_out = Some(o);
                    price_approx = true;
                }
            }
            let tools = m["supported_parameters"].as_array().map(|a| a.iter().any(|x| x == "tools"));
            let free = kind.is_local() || (price_in == Some(0.0) && price_out == Some(0.0));
            Some(ModelEntry { id, name, context, price_in, price_out, price_approx, tools, free })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

fn auth(r: reqwest::RequestBuilder, key: &str) -> reqwest::RequestBuilder {
    if key.is_empty() { r } else { r.bearer_auth(key) }
}

async fn get(url: &str, key: &str) -> Result<(u16, String), ConnectError> {
    let resp = auth(http().get(url), key).send().await.map_err(|e| {
        let why = if e.is_timeout() {
            "timed out".to_string()
        } else if e.is_connect() {
            "connection refused".to_string()
        } else {
            e.to_string().chars().take(100).collect()
        };
        ConnectError::Network(why)
    })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    Ok((status, body))
}

/// List the models behind `base` with `key`, normalised. Provider is guessed from the URL.
pub async fn list_models(base: &str, key: &str) -> Result<Vec<ModelEntry>, ConnectError> {
    list_models_as(kind_for_url(base), base, key).await
}

pub async fn list_models_as(kind: ProviderKind, base: &str, key: &str) -> Result<Vec<ModelEntry>, ConnectError> {
    let base = base.trim_end_matches('/');
    let who = kind.label();
    let (status, body) = get(&format!("{base}/models"), key).await?;
    if status != 200 {
        return Err(map_status(status, who, &body));
    }
    let v: Value = serde_json::from_str(&body).map_err(|_| ConnectError::NotAModelList("not JSON".into()))?;
    if v["data"].as_array().or_else(|| v["models"].as_array()).is_none() {
        return Err(ConnectError::NotAModelList("no model list in the reply".into()));
    }
    // OpenRouter lists models without checking the key, so check it separately.
    if kind == ProviderKind::OpenRouter {
        let (s, b) = get(&format!("{base}/key"), key).await?;
        if s == 401 || s == 403 {
            return Err(map_status(s, who, &b));
        }
    }
    let models = parse_models(kind, &v);
    if models.is_empty() {
        return Err(ConnectError::Empty);
    }
    Ok(models)
}

// ------------------------------------------------------------------ connect

#[derive(Clone, Debug, Serialize)]
pub struct Attempt {
    pub label: String,
    pub base_url: String,
    pub error: Option<String>,
}

/// A model as the UI shows it.
#[derive(Clone, Debug, Serialize)]
pub struct ModelView {
    #[serde(flatten)]
    pub model: ModelEntry,
    pub estimate: Estimate,
    /// Position in the recommendation (1 = best); `None` when not recommended.
    pub rank: Option<usize>,
    pub why: Option<String>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConnectReport {
    pub provider: Candidate,
    /// Whether this is OpenRouter (Settings provider "openrouter") or another OpenAI-compatible endpoint.
    pub openrouter: bool,
    pub models: Vec<ModelView>,
    pub picks: Vec<Pick>,
    /// The model Marsmelo should use with this key.
    pub selected: Option<String>,
    pub notice: Option<String>,
    pub attempts: Vec<Attempt>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConnectFailure {
    pub message: String,
    pub attempts: Vec<Attempt>,
}

impl std::fmt::Display for ConnectFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ConnectFailure {}

/// Try the candidates in order; the first that lists models wins.
pub async fn connect_candidates(cands: &[Candidate], key: &str, configured: Option<&str>) -> Result<ConnectReport, ConnectFailure> {
    let mut attempts = Vec::new();
    for c in cands {
        if !c.supported {
            attempts.push(Attempt { label: c.label.clone(), base_url: c.base_url.clone(), error: c.note.clone() });
            continue;
        }
        match list_models_as(c.kind, &c.base_url, key).await {
            Ok(models) => {
                attempts.push(Attempt { label: c.label.clone(), base_url: c.base_url.clone(), error: None });
                return Ok(build_report(c.clone(), models, configured, attempts));
            }
            Err(e) => attempts.push(Attempt { label: c.label.clone(), base_url: c.base_url.clone(), error: Some(e.to_string()) }),
        }
    }
    let message = if cands.is_empty() {
        "I do not recognise this key. Paste a key from OpenRouter, DeepSeek, OpenAI or Google Gemini, or add the server's base URL.".to_string()
    } else if attempts.len() == 1 {
        attempts[0].error.clone().unwrap_or_default()
    } else {
        attempts.iter().map(|a| format!("{}: {}", a.label, a.error.as_deref().unwrap_or("failed"))).collect::<Vec<_>>().join(" ")
    };
    Err(ConnectFailure { message, attempts })
}

/// Detect the provider, list the models and recommend one.
pub async fn connect(key: &str, hint_base_url: Option<&str>, configured: Option<&str>) -> Result<ConnectReport, ConnectFailure> {
    connect_candidates(&detect_provider(key, hint_base_url), key.trim(), configured).await
}

pub fn build_report(provider: Candidate, models: Vec<ModelEntry>, configured: Option<&str>, attempts: Vec<Attempt>) -> ConnectReport {
    let rec = recommend::recommend(provider.kind, &models, configured);
    let mut views: Vec<ModelView> = models
        .into_iter()
        .map(|m| {
            let pick = rec.picks.iter().find(|p| p.id == m.id);
            ModelView {
                estimate: recommend::estimate_for(&m),
                rank: pick.map(|p| p.rank),
                why: pick.map(|p| p.why.clone()),
                warning: pick.and_then(|p| p.warning.clone()),
                model: m,
            }
        })
        .collect();
    // Recommended first, then cheapest first (unknown prices last).
    views.sort_by(|a, b| {
        let ka = a.rank.unwrap_or(usize::MAX);
        let kb = b.rank.unwrap_or(usize::MAX);
        ka.cmp(&kb)
            .then(a.model.price_in.unwrap_or(f64::MAX).total_cmp(&b.model.price_in.unwrap_or(f64::MAX)))
            .then(a.model.id.cmp(&b.model.id))
    });
    ConnectReport {
        openrouter: provider.kind == ProviderKind::OpenRouter,
        provider,
        models: views,
        picks: rec.picks,
        selected: rec.selected,
        notice: rec.notice,
        attempts,
    }
}

// ------------------------------------------------------------------ speed check

#[derive(Clone, Debug, Serialize)]
pub struct SpeedRow {
    pub model: String,
    pub ok: bool,
    /// The model answered with the tool call we asked for.
    pub tool_call: bool,
    pub first_token_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub cost_usd: f64,
    pub error: Option<String>,
    pub recommended: bool,
    pub fastest: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SpeedReport {
    /// Fastest first; failures last.
    pub rows: Vec<SpeedRow>,
    pub fastest: Option<String>,
    pub recommended: Option<String>,
}

fn press_tool() -> ToolSpec {
    ToolSpec {
        name: "press".into(),
        description: "Press a button on screen by its number.".into(),
        parameters: json!({"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}),
    }
}

async fn speed_one(base: &str, key: &str, kind: ProviderKind, model: &str, price: Option<(f64, f64)>) -> SpeedRow {
    let brain = OpenAiCompat::new(base, key, kind.label());
    let req = ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message::system("You operate a computer. Always answer by calling a tool."),
            Message::user("Screen: [1] Button \"Send\". Press the Send button."),
        ],
        tools: vec![press_tool()],
        max_tokens: 100,
        temperature: 0.0,
        no_reasoning: true,
    };
    let r = tokio::time::timeout(Duration::from_secs(45), brain.chat(req, &|_| {})).await;
    let mut row = SpeedRow {
        model: model.to_string(),
        ok: false,
        tool_call: false,
        first_token_ms: None,
        total_ms: None,
        cost_usd: 0.0,
        error: None,
        recommended: false,
        fastest: false,
    };
    match r {
        Ok(Ok(resp)) => {
            row.ok = true;
            row.tool_call = !resp.tool_calls.is_empty();
            row.first_token_ms = resp.first_token_ms;
            row.total_ms = Some(resp.total_ms);
            row.cost_usd = if resp.usage.cost_usd > 0.0 {
                resp.usage.cost_usd
            } else {
                price.map_or(0.0, |(i, o)| (resp.usage.input_tokens as f64 * i + resp.usage.output_tokens as f64 * o) / 1e6)
            };
            if !row.tool_call {
                row.error = Some("answered in words instead of calling the tool".into());
            }
        }
        Ok(Err(e)) => row.error = Some(e.to_string().chars().take(200).collect()),
        Err(_) => row.error = Some("no answer within 45 s".into()),
    }
    row
}

/// Run one tiny tool-calling request on each model at once. Costs about $0.001 in total.
/// Only call this after the user asked for it.
pub async fn speed_check(base: &str, key: &str, kind: ProviderKind, models: &[ModelEntry]) -> SpeedReport {
    let rows = futures_util::future::join_all(
        models.iter().map(|m| speed_one(base, key, kind, &m.id, m.price_in.zip(m.price_out))),
    )
    .await;
    rank_speed(rows)
}

/// Order the rows (fastest first, failures last) and badge the winner.
///
/// Fastest = lowest total time among models that called the tool. Recommended = the
/// best-ranked model (input order is the recommendation order) that is within 1.3x of
/// the fastest, so a slightly slower but preferred model still wins.
pub fn rank_speed(rows: Vec<SpeedRow>) -> SpeedReport {
    let good = |r: &SpeedRow| r.ok && r.tool_call && r.total_ms.is_some();
    let fastest_ms = rows.iter().filter(|r| good(r)).filter_map(|r| r.total_ms).min();
    let mut rows = rows;
    if let Some(best) = fastest_ms {
        let fastest_idx = rows.iter().position(|r| good(r) && r.total_ms == Some(best));
        let rec_idx = rows.iter().position(|r| good(r) && r.total_ms.is_some_and(|t| (t as f64) <= best as f64 * 1.3));
        if let Some(i) = fastest_idx {
            rows[i].fastest = true;
        }
        if let Some(i) = rec_idx {
            rows[i].recommended = true;
        }
    }
    rows.sort_by_key(|r| (!good(r), r.total_ms.unwrap_or(u64::MAX)));
    SpeedReport {
        fastest: rows.iter().find(|r| r.fastest).map(|r| r.model.clone()),
        recommended: rows.iter().find(|r| r.recommended).map(|r| r.model.clone()),
        rows,
    }
}

/// The top models worth timing: recommended picks that are not marked slow, at most three.
pub fn speed_candidates(report: &ConnectReport) -> Vec<ModelEntry> {
    report
        .picks
        .iter()
        .filter(|p| !p.slow)
        .take(3)
        .filter_map(|p| report.models.iter().find(|m| m.model.id == p.id).map(|m| m.model.clone()))
        .collect()
}

/// Env vars the CLI looks at, with the provider each implies.
pub const KEY_ENV_VARS: &[(&str, Option<&str>)] = &[
    ("MARSMELO_API_KEY", None),
    ("OPENROUTER_API_KEY", Some(crate::OPENROUTER_BASE)),
    ("DEEPSEEK_API_KEY", Some(DEEPSEEK_BASE)),
    ("OPENAI_API_KEY", Some(OPENAI_BASE)),
    ("GEMINI_API_KEY", Some(GEMINI_BASE)),
    ("GOOGLE_API_KEY", Some(GEMINI_BASE)),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Req {
        path: String,
        auth: String,
        body: String,
    }
    struct Resp {
        status: u16,
        body: String,
        delay_ms: u64,
    }
    fn ok(body: Value) -> Resp {
        Resp { status: 200, body: body.to_string(), delay_ms: 0 }
    }
    fn status(s: u16, body: &str) -> Resp {
        Resp { status: s, body: body.into(), delay_ms: 0 }
    }

    /// A tiny local HTTP server for tests: no real network is ever touched.
    struct Mock {
        base: String,
        hits: Arc<Mutex<Vec<String>>>,
    }

    async fn spawn(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Mock {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let h2 = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let handler = handler.clone();
                let hits = h2.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let (head_end, len) = loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let len = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                                .unwrap_or(0);
                            break (p + 4, len);
                        }
                    };
                    while buf.len() < head_end + len {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let first = head.lines().next().unwrap_or_default().to_string();
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let auth = head
                        .lines()
                        .find_map(|l| l.to_lowercase().starts_with("authorization:").then(|| l[14..].trim().to_string()))
                        .unwrap_or_default();
                    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                    hits.lock().unwrap().push(path.clone());
                    let r = handler(&Req { path, auth, body });
                    if r.delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(r.delay_ms)).await;
                    }
                    let ct = if r.body.starts_with("data:") { "text/event-stream" } else { "application/json" };
                    let out = format!("HTTP/1.1 {} X\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", r.status, r.body.len(), r.body);
                    let _ = sock.write_all(out.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        Mock { base, hits }
    }

    fn openrouter_list() -> Value {
        json!({"data":[
            {"id":"deepseek/deepseek-v4.1-flash-1214","name":"DeepSeek V4.1 Flash","context_length":131072,
             "pricing":{"prompt":"0.00000014","completion":"0.00000028"},"supported_parameters":["tools","temperature"]},
            {"id":"google/gemma-4-26b-a4b-it","name":"Gemma 4","context_length":65536,
             "pricing":{"prompt":"0.00000006","completion":"0.00000020"},"supported_parameters":["tools"]},
            {"id":"some/no-tools","name":"No tools","context_length":8000,
             "pricing":{"prompt":"0.00000001","completion":"0.00000001"},"supported_parameters":["temperature"]}
        ]})
    }

    fn deepseek_list() -> Value {
        json!({"object":"list","data":[{"id":"deepseek-chat","object":"model"},{"id":"deepseek-reasoner","object":"model"}]})
    }

    fn c(kind: ProviderKind, base: &str) -> Candidate {
        cand(kind, base)
    }

    #[test]
    fn detects_by_prefix() {
        let k = |key: &str| detect_provider(key, None).into_iter().map(|c| (c.kind, c.base_url)).collect::<Vec<_>>();
        assert_eq!(k("sk-or-v1-abc"), vec![(ProviderKind::OpenRouter, crate::OPENROUTER_BASE.into())]);
        assert_eq!(k("AIzaSyXYZ"), vec![(ProviderKind::Gemini, GEMINI_BASE.into())]);
        assert_eq!(
            k("sk-0123456789abcdef0123456789abcdef"),
            vec![(ProviderKind::DeepSeek, DEEPSEEK_BASE.into()), (ProviderKind::OpenAi, OPENAI_BASE.into())]
        );
        assert_eq!(k("sk-proj-abc"), vec![(ProviderKind::OpenAi, OPENAI_BASE.into())]);
        assert_eq!(k(""), vec![(ProviderKind::Ollama, OLLAMA_BASE.into()), (ProviderKind::LmStudio, LMSTUDIO_BASE.into())]);
        assert!(k("weird-key").is_empty());
        let ant = detect_provider("sk-ant-api03-x", None);
        assert!(!ant[0].supported && ant[0].note.as_deref().unwrap().contains("OpenRouter"));
        // A base URL hint wins, and the provider is read from the URL.
        let h = detect_provider("sk-whatever", Some("https://api.deepseek.com/"));
        assert_eq!((h.len(), h[0].kind, h[0].base_url.as_str()), (1, ProviderKind::DeepSeek, "https://api.deepseek.com"));
        let custom = detect_provider("tok", Some("my.host/v1"));
        assert_eq!((custom[0].kind, custom[0].base_url.as_str()), (ProviderKind::Custom, "https://my.host/v1"));
        let local = detect_provider("", Some("http://localhost:9999/v1"));
        assert!(!local[0].needs_key);
    }

    #[test]
    fn look_alike_hosts_are_not_the_real_thing() {
        assert_eq!(host_of_url("https://openrouter.ai@evil.com/api/v1").as_deref(), Some("evil.com"));
        assert_eq!(host_of_url("HTTPS://API.Example.COM.:8443/v1?x=1").as_deref(), Some("api.example.com"));
        assert_eq!(host_of_url("[::1]:11434").as_deref(), Some("::1"));
        assert_eq!(host_of_url("   "), None);
        assert!(host_in_domain("openrouter.ai", "openrouter.ai") && host_in_domain("api.openrouter.ai", "openrouter.ai"));
        assert!(!host_in_domain("openrouter.ai.evil.com", "openrouter.ai") && !host_in_domain("notopenrouter.ai", "openrouter.ai"));
        for bad in ["https://openrouter.ai.evil.com/api/v1", "https://evil.com/openrouter.ai", "https://api.deepseek.com.evil.io", "https://evil.com/?u=api.openai.com", "https://api.openai.com.evil.com/v1"] {
            assert_eq!(kind_for_url(bad), ProviderKind::Custom, "{bad}");
        }
        assert_eq!(kind_for_url("https://openrouter.ai/api/v1"), ProviderKind::OpenRouter);
        assert_eq!(kind_for_url("https://api.deepseek.com"), ProviderKind::DeepSeek);
        assert_eq!(kind_for_url("http://localhost:11434/v1"), ProviderKind::Ollama);
        assert_eq!(kind_for_url("http://127.0.0.1:1234/v1"), ProviderKind::LmStudio);
        // The Ollama port on someone else's machine is not Ollama on this Mac.
        assert_eq!(kind_for_url("http://evil.com:11434/v1"), ProviderKind::Custom);
        assert_eq!(kind_for_url("http://localhost.evil.com:11434/v1"), ProviderKind::Custom);
    }

    #[test]
    fn a_look_alike_of_localhost_still_needs_a_key() {
        for url in ["https://localhost.evil.com/v1", "https://evil.com/localhost", "https://127.0.0.1.evil.com/v1"] {
            assert!(detect_provider("tok", Some(url))[0].needs_key, "{url}");
        }
        assert!(!detect_provider("", Some("http://localhost:8080/v1"))[0].needs_key);
        assert!(!detect_provider("", Some("http://127.0.0.1:8080/v1"))[0].needs_key);
        assert!(!detect_provider("", Some("http://[::1]:8080/v1"))[0].needs_key);
    }

    #[test]
    fn a_key_is_not_offered_to_plain_http_off_this_mac() {
        let c = &detect_provider("tok", Some("http://api.example.com/v1"))[0];
        assert!(!c.supported && c.note.as_deref().unwrap().contains("https://"));
        // http on this Mac is fine, and so is https anywhere.
        assert!(detect_provider("", Some("http://localhost:8080/v1"))[0].supported);
        assert!(detect_provider("tok", Some("https://api.example.com/v1"))[0].supported);
        assert!(detect_provider("tok", Some("api.example.com/v1"))[0].supported);
    }

    #[tokio::test]
    async fn openrouter_models_with_pricing_and_tools() {
        let m = spawn(|r| match r.path.as_str() {
            "/models" => ok(openrouter_list()),
            "/key" if r.auth == "Bearer sk-or-v1-good" => ok(json!({"data":{"label":"x"}})),
            "/key" => status(401, r#"{"error":{"message":"No auth"}}"#),
            _ => status(404, ""),
        })
        .await;
        let list = list_models_as(ProviderKind::OpenRouter, &m.base, "sk-or-v1-good").await.unwrap();
        assert_eq!(list.len(), 3);
        let ds = list.iter().find(|x| x.id.starts_with("deepseek")).unwrap();
        assert!((ds.price_in.unwrap() - 0.14).abs() < 1e-9 && (ds.price_out.unwrap() - 0.28).abs() < 1e-9);
        assert!(!ds.price_approx && ds.tools == Some(true) && ds.context == Some(131072));
        assert_eq!(list.iter().find(|x| x.id == "some/no-tools").unwrap().tools, Some(false));
        // OpenRouter lists models for any key, so a bad key must still be caught.
        let bad = list_models_as(ProviderKind::OpenRouter, &m.base, "sk-or-v1-bad").await.unwrap_err();
        assert!(matches!(bad, ConnectError::BadKey(_)), "{bad}");
    }

    #[tokio::test]
    async fn deepseek_models_get_approx_prices() {
        let m = spawn(|_| ok(deepseek_list())).await;
        let list = list_models_as(ProviderKind::DeepSeek, &m.base, "sk-x").await.unwrap();
        let chat = list.iter().find(|x| x.id == "deepseek-chat").unwrap();
        assert_eq!((chat.price_in, chat.price_approx), (Some(0.28), true));
        let est = recommend::estimate_for(chat);
        assert!(est.approx && est.label.contains("approx"));
    }

    #[tokio::test]
    async fn errors_are_mapped() {
        let m401 = spawn(|_| status(401, r#"{"error":{"message":"Invalid API key"}}"#)).await;
        assert!(matches!(list_models_as(ProviderKind::OpenAi, &m401.base, "k").await, Err(ConnectError::BadKey(_))));
        let m429 = spawn(|_| status(429, "slow down")).await;
        assert!(matches!(list_models_as(ProviderKind::OpenAi, &m429.base, "k").await, Err(ConnectError::RateLimited(_))));
        let m500 = spawn(|_| status(500, r#"{"error":{"message":"boom"}}"#)).await;
        assert_eq!(list_models_as(ProviderKind::Custom, &m500.base, "k").await, Err(ConnectError::Http(500, "boom".into())));
        let empty = spawn(|_| ok(json!({"data":[]}))).await;
        assert_eq!(list_models_as(ProviderKind::Custom, &empty.base, "k").await, Err(ConnectError::Empty));
        let html = spawn(|_| status(200, "<html>hi</html>")).await;
        assert!(matches!(list_models_as(ProviderKind::Custom, &html.base, "k").await, Err(ConnectError::NotAModelList(_))));
        // Nothing listening: a network error, not a panic.
        let dead = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        assert!(matches!(list_models_as(ProviderKind::Custom, &dead, "k").await, Err(ConnectError::Network(_))));
        assert!(ConnectError::BadKey("DeepSeek".into()).to_string().contains("401"));
    }

    #[tokio::test]
    async fn probing_takes_the_first_200() {
        let bad = spawn(|_| status(401, "")).await;
        let good = spawn(|_| ok(deepseek_list())).await;
        let cands = [c(ProviderKind::DeepSeek, &bad.base), c(ProviderKind::OpenAi, &good.base)];
        let r = connect_candidates(&cands, "sk-x", None).await.unwrap();
        assert_eq!(r.provider.kind, ProviderKind::OpenAi);
        assert_eq!(r.attempts.len(), 2);
        assert!(r.attempts[0].error.as_deref().unwrap().contains("rejected"));
        assert!(r.attempts[1].error.is_none());
        // Both bad: one message naming each provider.
        let f = connect_candidates(&[c(ProviderKind::DeepSeek, &bad.base), c(ProviderKind::OpenAi, &bad.base)], "sk-x", None).await.unwrap_err();
        assert!(f.message.contains("DeepSeek") && f.message.contains("OpenAI"), "{}", f.message);
        // Unsupported provider is reported, never probed.
        let ant = connect_candidates(&detect_provider("sk-ant-x", None), "sk-ant-x", None).await.unwrap_err();
        assert!(ant.message.contains("OpenRouter"));
        let none = connect_candidates(&[], "zzz", None).await.unwrap_err();
        assert!(none.message.contains("do not recognise"));
    }

    #[tokio::test]
    async fn report_recommends_and_swaps_a_missing_configured_model() {
        let m = spawn(|_| ok(deepseek_list())).await;
        let cands = [c(ProviderKind::DeepSeek, &m.base)];
        let r = connect_candidates(&cands, "sk-x", Some("deepseek/deepseek-v4.1-flash-1214")).await.unwrap();
        assert_eq!(r.selected.as_deref(), Some("deepseek-chat"));
        assert!(r.notice.as_deref().unwrap().contains("not available with this key"));
        assert_eq!(r.models[0].model.id, "deepseek-chat");
        assert_eq!(r.models[0].rank, Some(1));
        assert!(r.models[1].warning.as_deref().unwrap().to_lowercase().contains("too slow"));
        // Speed candidates leave the slow reasoner out.
        let sc = speed_candidates(&r);
        assert_eq!(sc.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["deepseek-chat"]);
        // Keeping a model the key can use.
        let keep = connect_candidates(&cands, "sk-x", Some("deepseek-reasoner")).await.unwrap();
        assert_eq!((keep.selected.as_deref(), keep.notice), (Some("deepseek-reasoner"), None));
    }

    #[tokio::test]
    async fn speed_check_orders_by_total_time_and_badges_the_winner() {
        fn sse(tool: bool) -> String {
            let first = if tool {
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"press","arguments":"{\"id\":1}"}}]}}]}"#
            } else {
                r#"{"choices":[{"delta":{"content":"I pressed it."}}]}"#
            };
            format!("data: {first}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":120,\"completion_tokens\":10}}}}\n\ndata: [DONE]\n\n")
        }
        let m = spawn(|r| {
            if r.path != "/chat/completions" {
                return status(404, "");
            }
            let model = serde_json::from_str::<Value>(&r.body).map(|v| v["model"].as_str().unwrap_or("").to_string()).unwrap_or_default();
            match model.as_str() {
                "slow" => Resp { status: 200, body: sse(true), delay_ms: 400 },
                "fast" => Resp { status: 200, body: sse(true), delay_ms: 20 },
                "chatty" => Resp { status: 200, body: sse(false), delay_ms: 5 },
                "broken" => status(500, r#"{"error":{"message":"down"}}"#),
                _ => status(404, ""),
            }
        })
        .await;
        let mk = |id: &str| ModelEntry { id: id.into(), name: id.into(), context: None, price_in: Some(1.0), price_out: Some(2.0), price_approx: false, tools: None, free: false };
        let models: Vec<ModelEntry> = ["slow", "chatty", "fast", "broken"].iter().map(|i| mk(i)).collect();
        let rep = speed_check(&m.base, "k", ProviderKind::Custom, &models).await;
        let order: Vec<&str> = rep.rows.iter().map(|r| r.model.as_str()).collect();
        assert_eq!(order[0], "fast");
        assert_eq!(order[1], "slow");
        assert_eq!(rep.fastest.as_deref(), Some("fast"));
        // "slow" is first in preference order but over 1.3x slower, so the fast one is recommended too.
        assert_eq!(rep.recommended.as_deref(), Some("fast"));
        let chatty = rep.rows.iter().find(|r| r.model == "chatty").unwrap();
        assert!(chatty.ok && !chatty.tool_call && chatty.error.is_some());
        let broken = rep.rows.iter().find(|r| r.model == "broken").unwrap();
        assert!(!broken.ok && broken.error.as_deref().unwrap().contains("500"));
        // Cost computed from token usage and price when the provider sends none: (120*1 + 10*2)/1e6
        let fast = &rep.rows[0];
        assert!((fast.cost_usd - 0.00014).abs() < 1e-9, "{}", fast.cost_usd);
        assert!(m.hits.lock().unwrap().iter().filter(|p| *p == "/chat/completions").count() == 4);
    }

    #[test]
    fn preferred_model_wins_when_close_to_fastest() {
        let row = |m: &str, ms: u64| SpeedRow {
            model: m.into(),
            ok: true,
            tool_call: true,
            first_token_ms: Some(ms / 2),
            total_ms: Some(ms),
            cost_usd: 0.0,
            error: None,
            recommended: false,
            fastest: false,
        };
        // Input order = recommendation order. "a" is preferred and within 1.3x of "b".
        let r = rank_speed(vec![row("a", 1200), row("b", 1000), row("c", 3000)]);
        assert_eq!(r.fastest.as_deref(), Some("b"));
        assert_eq!(r.recommended.as_deref(), Some("a"));
        assert_eq!(r.rows.iter().map(|x| x.model.as_str()).collect::<Vec<_>>(), vec!["b", "a", "c"]);
        // Nothing worked: no badges.
        let none = rank_speed(vec![SpeedRow { ok: false, tool_call: false, total_ms: None, ..row("x", 1) }]);
        assert!(none.fastest.is_none() && none.recommended.is_none());
    }
}
