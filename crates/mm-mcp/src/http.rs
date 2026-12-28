//! MCP over "Streamable HTTP": a server somewhere else, spoken to with JSON-RPC in POST requests.
//!
//! A server answers with plain JSON or with a short stream of events. It may hand out a session id
//! that every later request carries; when it forgets the session we start a new one. Everything a
//! server sends is untrusted: answers are size-limited, redirects may not leave the host, and our
//! own key or token never appears in an error.

use crate::oauth::{self, NeedsSignIn, Tokens};
use crate::{PROTOCOL_VERSION, ToolInfo, ToolResult, clean, lines_only};
use anyhow::{Result, anyhow, bail};
use reqwest::{Method, StatusCode, Url, header};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex;

pub(crate) const MAX_ANSWER: usize = 5 * 1024 * 1024;
const CALL_LIMIT: Duration = Duration::from_secs(60);
const SESSION: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";

/// Called with new tokens (as JSON) after a refresh, so they are saved where the old ones were.
pub type TokenSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Where a server wants the person's key.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyPlace {
    Header { name: String, prefix: String },
    Query { name: String },
}

impl KeyPlace {
    /// How a saved connector notes it in its arguments: `header NAME PREFIX` or `query NAME`.
    pub fn from_args(args: &[String]) -> Result<Option<KeyPlace>, String> {
        let plain = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let parts: Vec<&str> = args.iter().map(String::as_str).collect();
        match parts.as_slice() {
            [] => Ok(None),
            ["header", name, prefix] if plain(name) && prefix.len() <= 32 && !prefix.chars().any(char::is_control) => {
                let low = name.to_ascii_lowercase();
                if ["host", "content-length", "content-type", "accept", "cookie", SESSION, VERSION].contains(&low.as_str()) {
                    return Err(format!("A key cannot be sent as the {name} header."));
                }
                Ok(Some(KeyPlace::Header { name: name.to_string(), prefix: prefix.to_string() }))
            }
            ["query", name] if plain(name) => Ok(Some(KeyPlace::Query { name: name.to_string() })),
            _ => Err("That connector's key settings are not understood.".into()),
        }
    }
}

fn loopback(u: &Url) -> bool {
    matches!(u.host_str(), Some("127.0.0.1" | "localhost"))
}

/// Ok for an address MarsMelo may talk to: https, or plain http on this computer only.
pub fn check_url(address: &str) -> Result<Url, String> {
    if address.len() > 2048 || address.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("That address has spaces or odd characters in it.".into());
    }
    let u = Url::parse(address).map_err(|_| "That is not a web address.".to_string())?;
    if !(u.scheme() == "https" || (u.scheme() == "http" && loopback(&u))) || u.host_str().is_none() {
        return Err("Use an address that starts with https://.".into());
    }
    if !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() {
        return Err("Leave names, passwords and # parts out of the address.".into());
    }
    Ok(u)
}

/// A web client that follows a redirect only when it stays on the same host, scheme and port.
pub(crate) fn web() -> Result<reqwest::Client> {
    let stay = reqwest::redirect::Policy::custom(|a| {
        let same = a.previous().first().is_some_and(|from| from.origin() == a.url().origin());
        if !same {
            a.error("redirect to another host")
        } else if a.previous().len() > 5 {
            a.error("too many redirects")
        } else {
            a.follow()
        }
    });
    Ok(reqwest::Client::builder()
        .redirect(stay)
        .connect_timeout(Duration::from_secs(15))
        .timeout(CALL_LIMIT)
        .user_agent(concat!("MarsMelo/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// What went wrong reaching a server, without its address (which may carry a key).
pub(crate) fn unreachable(host: &str, e: reqwest::Error) -> anyhow::Error {
    if e.is_redirect() {
        anyhow!("{host} tried to send MarsMelo to another site, so it was stopped.")
    } else if e.is_timeout() {
        anyhow!("{host} took too long to answer.")
    } else {
        anyhow!("Could not reach {host}. Check the address and your internet connection.")
    }
}

/// The body, refused if it is larger than [`MAX_ANSWER`].
pub(crate) async fn read_limited(host: &str, mut r: reqwest::Response) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|e| unreachable(host, e))? {
        if out.len() + chunk.len() > MAX_ANSWER {
            bail!("{host} sent too much at once.");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

enum Failed {
    /// The server no longer knows our session.
    SessionGone,
    /// 401, with the `WWW-Authenticate` text.
    Unauthorized(Option<String>),
    Other(anyhow::Error),
}

impl From<anyhow::Error> for Failed {
    fn from(e: anyhow::Error) -> Self {
        Failed::Other(e)
    }
}

pub struct HttpClient {
    name: String,
    url: Url,
    host: String,
    web: reqwest::Client,
    key: Option<(KeyPlace, String)>,
    tokens: Mutex<Option<Tokens>>,
    sink: Option<TokenSink>,
    session: StdMutex<Option<String>>,
    version: StdMutex<Option<String>>,
    next_id: AtomicU64,
    server_info: StdMutex<Option<Value>>,
    /// Signed out: nothing more will be answered until the person signs in again.
    dead: AtomicBool,
    /// Every key and token value this client has held, hidden from anything shown.
    secrets: StdMutex<Vec<String>>,
    renewing_session: Mutex<()>,
}

/// What a remote connector needs to start.
#[derive(Default)]
pub struct HttpConfig {
    pub url: String,
    /// The key and where it goes.
    pub key: Option<(KeyPlace, String)>,
    pub tokens: Option<Tokens>,
    pub sink: Option<TokenSink>,
}

impl HttpClient {
    pub async fn connect(name: &str, cfg: HttpConfig) -> Result<HttpClient> {
        let url = check_url(&cfg.url).map_err(|e| anyhow!(e))?;
        // Tokens are only ever sent to the host they were issued for.
        let tokens = cfg.tokens.filter(|t| t.is_for(&url));
        let mut secrets = Vec::new();
        if let Some((_, k)) = &cfg.key {
            secrets.push(k.clone());
        }
        if let Some(t) = &tokens {
            secrets.extend(t.secrets());
        }
        let client = HttpClient {
            name: name.to_string(),
            host: url.host_str().unwrap_or_default().to_string(),
            url,
            web: web()?,
            key: cfg.key.filter(|(_, k)| !k.is_empty()),
            tokens: Mutex::new(tokens),
            sink: cfg.sink,
            session: Default::default(),
            version: Default::default(),
            next_id: AtomicU64::new(1),
            server_info: Default::default(),
            dead: AtomicBool::new(false),
            secrets: StdMutex::new(secrets),
            renewing_session: Mutex::new(()),
        };
        tokio::time::timeout(CALL_LIMIT, client.initialize_signed_in()).await.map_err(|_| anyhow!("{} took too long to answer.", client.host))??;
        Ok(client)
    }

    pub fn alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn server_name(&self) -> Option<String> {
        self.server_info.lock().unwrap().as_ref().and_then(|v| v.get("name")).and_then(Value::as_str).map(|s| clean(s, 80))
    }

    fn hide(&self, s: &str) -> String {
        let mut s = s.to_string();
        for secret in self.secrets.lock().unwrap().iter().filter(|x| x.len() >= 6) {
            s = s.replace(secret.as_str(), "[hidden]");
        }
        mm_sys::redact::redact(&s)
    }

    /// `initialize`, refreshing an old token first if the server says so.
    async fn initialize_signed_in(&self) -> Result<()> {
        for attempt in 0..2 {
            let used = self.access_token().await?;
            match self.initialize().await {
                Ok(()) => return Ok(()),
                Err(Failed::Unauthorized(h)) if attempt == 0 && self.refresh_after(used.as_deref()).await? => drop(h),
                Err(Failed::Unauthorized(h)) => return Err(self.signed_out(h)),
                Err(Failed::SessionGone) => bail!("{} did not answer as an MCP server.", self.host),
                Err(Failed::Other(e)) => return Err(e),
            }
        }
        bail!("{} did not let MarsMelo in.", self.host)
    }

    async fn initialize(&self) -> Result<(), Failed> {
        *self.session.lock().unwrap() = None;
        *self.version.lock().unwrap() = None;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let init = self
            .post(
                &json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "marsmelo", "version": env!("CARGO_PKG_VERSION")}
                }}),
                Some(id),
            )
            .await?;
        let version = init.get("protocolVersion").and_then(Value::as_str).filter(|v| v.len() <= 20 && v.chars().all(|c| c.is_ascii_digit() || c == '-'));
        *self.version.lock().unwrap() = Some(version.unwrap_or(PROTOCOL_VERSION).to_string());
        *self.server_info.lock().unwrap() = init.get("serverInfo").cloned();
        self.post(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}), None).await?;
        Ok(())
    }

    fn signed_out(&self, challenge: Option<String>) -> anyhow::Error {
        if self.key.is_some() {
            return anyhow!("{} did not accept the key. Check it and try again.", self.name);
        }
        self.dead.store(true, Ordering::SeqCst);
        anyhow::Error::new(NeedsSignIn { server: self.name.clone(), challenge })
    }

    /// The token to send, refreshed first when it is about to run out.
    async fn access_token(&self) -> Result<Option<String>> {
        let current = self.tokens.lock().await.as_ref().map(|t| (t.access_token.clone(), t.expired()));
        match current {
            None => Ok(None),
            Some((old, true)) => {
                self.refresh_after(Some(&old)).await?;
                Ok(self.tokens.lock().await.as_ref().map(|t| t.access_token.clone()))
            }
            Some((t, false)) => Ok(Some(t)),
        }
    }

    /// Get a new token unless someone already did since `used` was sent. False when there is no way to.
    async fn refresh_after(&self, used: Option<&str>) -> Result<bool> {
        let mut held = self.tokens.lock().await;
        let Some(t) = held.as_ref() else { return Ok(false) };
        if Some(t.access_token.as_str()) != used {
            return Ok(true);
        }
        if t.refresh_token.is_none() {
            return Ok(false);
        }
        let Ok(new) = oauth::refresh(&self.web, t).await else { return Ok(false) };
        self.secrets.lock().unwrap().extend(new.secrets());
        if let Some(sink) = &self.sink {
            sink(&new.to_json());
        }
        *held = Some(new);
        Ok(true)
    }

    fn request_builder(&self, method: Method, token: Option<&str>) -> reqwest::RequestBuilder {
        let mut url = self.url.clone();
        if let Some((KeyPlace::Query { name }, k)) = &self.key {
            url.query_pairs_mut().append_pair(name, k);
        }
        let mut r = self.web.request(method, url);
        if let Some((KeyPlace::Header { name, prefix }, k)) = &self.key {
            r = r.header(name.as_str(), format!("{prefix}{k}"));
        } else if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        if let Some(s) = self.session.lock().unwrap().as_deref() {
            r = r.header(SESSION, s);
        }
        if let Some(v) = self.version.lock().unwrap().as_deref() {
            r = r.header(VERSION, v);
        }
        r
    }

    /// Send one message. With `want`, wait for the answer to that id and return its result.
    async fn post(&self, msg: &Value, want: Option<u64>) -> Result<Value, Failed> {
        let token = self.tokens.lock().await.as_ref().map(|t| t.access_token.clone());
        let had_session = self.session.lock().unwrap().is_some();
        let mut r = self
            .request_builder(Method::POST, token.as_deref())
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::CONTENT_TYPE, "application/json")
            .body(msg.to_string())
            .send()
            .await
            .map_err(|e| unreachable(&self.host, e))?;
        let status = r.status();
        if status == StatusCode::UNAUTHORIZED {
            let h = r.headers().get(header::WWW_AUTHENTICATE).and_then(|h| h.to_str().ok()).map(str::to_string);
            return Err(Failed::Unauthorized(h));
        }
        if status == StatusCode::NOT_FOUND && had_session {
            return Err(Failed::SessionGone);
        }
        if status == StatusCode::FORBIDDEN {
            return Err(anyhow!("{} refused this: your account or key is not allowed to do it.", self.name).into());
        }
        if !status.is_success() {
            return Err(anyhow!("{} answered with an error (HTTP {}).", self.host, status.as_u16()).into());
        }
        if let Some(s) = r.headers().get(SESSION).and_then(|h| h.to_str().ok())
            && s.len() <= 512
        {
            *self.session.lock().unwrap() = Some(s.to_string());
        }
        let Some(want) = want else { return Ok(Value::Null) };
        let stream = r.headers().get(header::CONTENT_TYPE).and_then(|h| h.to_str().ok()).is_some_and(|t| t.starts_with("text/event-stream"));
        if !stream {
            let body = read_limited(&self.host, r).await?;
            let v: Value = serde_json::from_slice(&body).map_err(|_| anyhow!("{} did not answer as an MCP server.", self.host))?;
            let messages = match v {
                Value::Array(a) => a,
                one => vec![one],
            };
            let answer = messages.iter().find(|m| is_answer(m, want)).ok_or_else(|| anyhow!("{} did not answer the request.", self.host))?;
            return Ok(self.result_of(answer)?);
        }
        // Events: `data:` lines, ended by an empty line. Stop as soon as our answer is in.
        let (mut buf, mut data, mut seen) = (Vec::new(), String::new(), 0usize);
        loop {
            let chunk = r.chunk().await.map_err(|e| unreachable(&self.host, e))?;
            let ended = chunk.is_none();
            if let Some(c) = chunk {
                seen += c.len();
                if seen > MAX_ANSWER {
                    return Err(anyhow!("{} sent too much at once.", self.host).into());
                }
                buf.extend_from_slice(&c);
            } else {
                buf.extend_from_slice(b"\n\n");
            }
            let mut start = 0;
            while let Some(n) = buf[start..].iter().position(|b| *b == b'\n') {
                let line = String::from_utf8_lossy(&buf[start..start + n]);
                let line = line.trim_end_matches('\r');
                start += n + 1;
                if let Some(d) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(d.strip_prefix(' ').unwrap_or(d));
                } else if line.is_empty() && !data.is_empty() {
                    let m = serde_json::from_str::<Value>(&std::mem::take(&mut data)).unwrap_or(Value::Null);
                    if is_answer(&m, want) {
                        return Ok(self.result_of(&m)?);
                    }
                    self.answer_server(&m).await;
                }
            }
            buf.drain(..start);
            if ended {
                return Err(anyhow!("{} closed the connection before answering.", self.host).into());
            }
        }
    }

    /// A request from the server inside a stream: we answer pings and refuse the rest.
    async fn answer_server(&self, m: &Value) {
        let (Some(id), Some(method)) = (m.get("id"), m.get("method").and_then(Value::as_str)) else { return };
        let reply = if method == "ping" {
            json!({"jsonrpc":"2.0","id":id,"result":{}})
        } else {
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
        };
        let _ = Box::pin(self.post(&reply, None)).await;
    }

    fn result_of(&self, m: &Value) -> Result<Value> {
        if let Some(err) = m.get("error") {
            let text = err.get("message").and_then(Value::as_str).unwrap_or("unknown error");
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
            bail!("MCP error {code}: {}", self.hide(&clean(text, 300)));
        }
        Ok(m.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let work = async {
            let (mut renewed, mut refreshed) = (false, false);
            loop {
                let used = self.access_token().await?;
                let session = self.session.lock().unwrap().clone();
                let id = self.next_id.fetch_add(1, Ordering::SeqCst);
                match self.post(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}), Some(id)).await {
                    Ok(v) => return Ok(v),
                    Err(Failed::SessionGone) if !renewed => {
                        renewed = true;
                        let _one = self.renewing_session.lock().await;
                        // Another call may have started the new session while we waited.
                        let now = self.session.lock().unwrap().clone();
                        if now == session || now.is_none() {
                            self.initialize_signed_in().await?;
                        }
                    }
                    Err(Failed::SessionGone) => bail!("{} keeps ending the session.", self.host),
                    Err(Failed::Unauthorized(h)) => {
                        if refreshed || !self.refresh_after(used.as_deref()).await? {
                            return Err(self.signed_out(h));
                        }
                        refreshed = true;
                    }
                    Err(Failed::Other(e)) => return Err(e),
                }
            }
        };
        tokio::time::timeout(CALL_LIMIT, work).await.map_err(|_| anyhow!("{} took longer than {} seconds.", self.host, CALL_LIMIT.as_secs()))?
    }

    pub async fn list_tools(&self) -> Result<Vec<ToolInfo>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let res = self.request("tools/list", params).await?;
            out.extend(crate::client::tools_in(&res));
            match res.get("nextCursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() && out.len() < 500 => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    pub async fn call_tool(&self, tool: &str, args: Value) -> Result<ToolResult> {
        let args = if args.is_null() { json!({}) } else { args };
        let res = self.request("tools/call", json!({"name": tool, "arguments": args})).await?;
        let mut r = crate::client::result_in(&res);
        r.text = self.hide(&lines_only(&r.text));
        Ok(r)
    }

    /// Tell the server the session is over.
    pub async fn shutdown(self) {
        if self.session.lock().unwrap().is_none() {
            return;
        }
        let token = self.tokens.lock().await.as_ref().map(|t| t.access_token.clone());
        let _ = tokio::time::timeout(Duration::from_secs(3), self.request_builder(Method::DELETE, token.as_deref()).send()).await;
    }
}

fn is_answer(m: &Value, want: u64) -> bool {
    m.get("method").is_none() && m.get("id").and_then(Value::as_u64) == Some(want)
}
