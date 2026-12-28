//! Signing in to a remote MCP server, as the MCP authorization spec describes.
//!
//! The server says who signs people in (RFC 9728), that service says where its doors are
//! (RFC 8414), MarsMelo registers itself (RFC 7591) and the person signs in with their own browser.
//! The answer comes back to a port on this computer that is open only while we wait, protected by
//! `state` and PKCE. Tokens are returned to the caller to keep with the connector's other secrets;
//! they are never logged or put in an error.

use crate::http::{check_url, read_limited, unreachable, web};
use crate::{clean, random_b64};
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::{Url, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};

/// How long the person has to finish signing in.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(5 * 60);

static CANCEL: Notify = Notify::const_new();

/// Give up on every sign-in that is waiting for the browser.
pub fn cancel_sign_in() {
    CANCEL.notify_waiters();
}

/// What a sign-in leaves behind. Kept as JSON in the secret store.
#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Seconds since 1970.
    pub expires_at: Option<u64>,
    token_endpoint: String,
    client_id: String,
    client_secret: Option<String>,
    /// The secret goes in a Basic header instead of the form.
    #[serde(default)]
    basic: bool,
    resource: String,
}

/// Never prints a token.
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").field("resource", &self.resource).field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

impl Tokens {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Option<Tokens> {
        serde_json::from_str(s).ok()
    }

    /// Were these issued for this server? A changed address must not receive them.
    pub(crate) fn is_for(&self, server: &Url) -> bool {
        Url::parse(&self.resource).is_ok_and(|r| r.origin() == server.origin())
    }

    pub(crate) fn expired(&self) -> bool {
        self.expires_at.is_some_and(|t| t <= now() + 30)
    }

    pub(crate) fn secrets(&self) -> Vec<String> {
        [Some(&self.access_token), self.refresh_token.as_ref(), self.client_secret.as_ref()].into_iter().flatten().cloned().collect()
    }
}

/// The server wants the person to sign in.
#[derive(Debug)]
pub struct NeedsSignIn {
    pub server: String,
    /// The server's `WWW-Authenticate` text, which says where to start.
    pub challenge: Option<String>,
}

impl std::fmt::Display for NeedsSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} needs you to sign in. Press Sign in.", self.server)
    }
}

impl std::error::Error for NeedsSignIn {}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// One `name="value"` from a `WWW-Authenticate` header.
fn challenge_value(header: &str, name: &str) -> Option<String> {
    let start = header.find(&format!("{name}=\""))? + name.len() + 2;
    let len = header[start..].find('"')?;
    Some(header[start..start + len].to_string()).filter(|v| !v.is_empty() && v.len() <= 2048)
}

struct Doors {
    authorize: Url,
    token: Url,
    register: Option<Url>,
    issuer: String,
    resource: String,
    scope: Option<String>,
}

/// An address named by a server: https, or local only when the server itself is local.
fn door(server: &Url, address: &str) -> Result<Url> {
    let u = check_url(address).map_err(|_| anyhow!("The sign-in service gave an address that is not secure."))?;
    if u.scheme() == "http" && server.scheme() != "http" {
        bail!("The sign-in service gave an address that is not secure.");
    }
    Ok(u)
}

async fn get_json(http: &reqwest::Client, u: Url) -> Option<Value> {
    let host = u.host_str().unwrap_or_default().to_string();
    let r = http.get(u).header(header::ACCEPT, "application/json").send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    serde_json::from_slice(&read_limited(&host, r).await.ok()?).ok()
}

/// `https://host/.well-known/<kind><path>`
fn well_known(u: &Url, kind: &str) -> String {
    format!("{}/.well-known/{kind}{}", u.origin().ascii_serialization(), u.path().trim_end_matches('/'))
}

async fn discover(http: &reqwest::Client, name: &str, server: &Url, challenge: Option<&str>) -> Result<Doors> {
    let root = server.origin().ascii_serialization();
    // Who signs people in for this server (the server's own metadata, on the server's own host).
    let mut places: Vec<String> = challenge.and_then(|c| challenge_value(c, "resource_metadata")).into_iter().collect();
    places.push(well_known(server, "oauth-protected-resource"));
    places.push(format!("{root}/.well-known/oauth-protected-resource"));
    let mut about = None;
    for p in places {
        if let Ok(u) = door(server, &p)
            && u.origin() == server.origin()
            && let Some(v) = get_json(http, u).await
        {
            about = Some(v);
            break;
        }
    }
    let mut resource = server.to_string();
    let mut scope = challenge.and_then(|c| challenge_value(c, "scope"));
    let mut issuer = root.clone();
    if let Some(a) = &about {
        if let Some(r) = a["resource"].as_str() {
            if !Url::parse(r).is_ok_and(|u| u.origin() == server.origin()) {
                bail!("{name} describes a different site than the one you connected to.");
            }
            resource = r.to_string();
        }
        if let Some(i) = a["authorization_servers"][0].as_str() {
            issuer = i.to_string();
        }
        if scope.is_none() {
            let all: Vec<&str> = a["scopes_supported"].as_array().map(|s| s.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            scope = Some(all.join(" ")).filter(|s| !s.is_empty());
        }
    }
    let iu = door(server, &issuer)?;
    let places = [
        well_known(&iu, "oauth-authorization-server"),
        well_known(&iu, "openid-configuration"),
        format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/')),
    ];
    let mut meta = None;
    for p in places {
        if let Some(v) = get_json(http, door(server, &p)?).await
            && v["authorization_endpoint"].is_string()
        {
            meta = Some(v);
            break;
        }
    }
    let m = meta.ok_or_else(|| anyhow!("{name} does not say how to sign in, so MarsMelo cannot connect to it."))?;
    let named = m["issuer"].as_str().unwrap_or_default();
    if about.is_some() && named.trim_end_matches('/') != issuer.trim_end_matches('/') {
        bail!("The sign-in service for {name} is not the one {name} pointed to.");
    }
    if !m["code_challenge_methods_supported"].as_array().is_some_and(|a| a.iter().any(|v| v == "S256")) {
        bail!("The sign-in service for {name} is missing a protection MarsMelo requires (PKCE).");
    }
    if m["scopes_supported"].as_array().is_some_and(|a| a.iter().any(|v| v == "offline_access"))
        && let Some(s) = &mut scope
        && !s.split(' ').any(|w| w == "offline_access")
    {
        s.push_str(" offline_access");
    }
    Ok(Doors {
        authorize: door(server, m["authorization_endpoint"].as_str().unwrap_or_default())?,
        token: door(server, m["token_endpoint"].as_str().unwrap_or_default())?,
        register: m["registration_endpoint"].as_str().map(|r| door(server, r)).transpose()?,
        issuer: named.to_string(),
        resource,
        scope,
    })
}

struct Me {
    id: String,
    secret: Option<String>,
    basic: bool,
}

async fn register(http: &reqwest::Client, name: &str, doors: &Doors, redirect: &str) -> Result<Me> {
    let refused = || format!("{name} does not let new apps sign in by themselves, so MarsMelo cannot connect to it yet.");
    let Some(at) = &doors.register else { bail!(refused()) };
    let host = at.host_str().unwrap_or_default().to_string();
    let mut body = json!({
        "client_name": "MarsMelo",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native"
    });
    if let Some(s) = &doors.scope {
        body["scope"] = json!(s);
    }
    let r = http.post(at.clone()).header(header::CONTENT_TYPE, "application/json").body(body.to_string()).send().await.map_err(|e| unreachable(&host, e))?;
    if !r.status().is_success() {
        bail!("{} (HTTP {})", refused(), r.status().as_u16());
    }
    let v: Value = serde_json::from_slice(&read_limited(&host, r).await?).map_err(|_| anyhow!(refused()))?;
    let id = v["client_id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!(refused()))?.to_string();
    let secret = v["client_secret"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let basic = v["token_endpoint_auth_method"] == "client_secret_basic";
    Ok(Me { id, secret, basic })
}

/// Ask the token endpoint, as a form.
async fn token_request(http: &reqwest::Client, at: &Url, me: (&str, Option<&str>, bool), fields: &[(&str, &str)]) -> Result<Value> {
    let (id, secret, basic) = me;
    let host = at.host_str().unwrap_or_default().to_string();
    let mut form = Url::parse("http://form.invalid/").expect("a fixed address");
    {
        let mut q = form.query_pairs_mut();
        q.extend_pairs(fields).append_pair("client_id", id);
        if let Some(s) = secret.filter(|_| !basic) {
            q.append_pair("client_secret", s);
        }
    }
    let mut r = http
        .post(at.clone())
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .body(form.query().unwrap_or_default().to_string());
    if let Some(s) = secret.filter(|_| basic) {
        r = r.basic_auth(id, Some(s));
    }
    let r = r.send().await.map_err(|e| unreachable(&host, e))?;
    let status = r.status();
    let v: Value = serde_json::from_slice(&read_limited(&host, r).await?).unwrap_or(Value::Null);
    if !status.is_success() || v["access_token"].as_str().is_none_or(str::is_empty) {
        let why = v["error"].as_str().map(|e| format!(": {}", clean(e, 60))).unwrap_or_default();
        bail!("{host} did not finish the sign-in{why}. Try again.");
    }
    Ok(v)
}

fn expiry(v: &Value) -> Option<u64> {
    v["expires_in"].as_u64().or_else(|| v["expires_in"].as_str().and_then(|s| s.parse().ok())).map(|s| now().saturating_add(s))
}

/// A new access token from the refresh token.
pub(crate) async fn refresh(http: &reqwest::Client, t: &Tokens) -> Result<Tokens> {
    let old = t.refresh_token.as_deref().ok_or_else(|| anyhow!("no refresh token"))?;
    let at = check_url(&t.token_endpoint).map_err(|e| anyhow!(e))?;
    let v = token_request(http, &at, (&t.client_id, t.client_secret.as_deref(), t.basic), &[("grant_type", "refresh_token"), ("refresh_token", old), ("resource", &t.resource)]).await?;
    Ok(Tokens {
        access_token: v["access_token"].as_str().unwrap_or_default().to_string(),
        refresh_token: v["refresh_token"].as_str().map(str::to_string).or_else(|| t.refresh_token.clone()),
        expires_at: expiry(&v),
        ..t.clone()
    })
}

/// Opens the sign-in page in the person's browser.
pub type Opener<'a> = &'a (dyn Fn(&str) -> Result<()> + Send + Sync);

/// The whole sign-in. `challenge` is the server's `WWW-Authenticate` text, if it sent one.
pub async fn sign_in(name: &str, address: &str, challenge: Option<&str>, open: Opener<'_>) -> Result<Tokens> {
    sign_in_within(name, address, challenge, open, SIGN_IN_LIMIT).await
}

async fn sign_in_within(name: &str, address: &str, challenge: Option<&str>, open: Opener<'_>, limit: Duration) -> Result<Tokens> {
    let server = check_url(address).map_err(|e| anyhow!(e))?;
    let http = web()?;
    let doors = discover(&http, name, &server, challenge).await?;
    // Listening only from here to the end of this function, and only to this computer.
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
    let me = register(&http, name, &doors, &redirect).await?;
    let verifier = random_b64(32)?;
    let state = random_b64(16)?;
    let mut page = doors.authorize.clone();
    {
        let mut q = page.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &me.id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("state", &state)
            .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &doors.resource);
        if let Some(s) = &doors.scope {
            q.append_pair("scope", s);
        }
    }
    let cancelled = CANCEL.notified();
    tokio::pin!(cancelled);
    cancelled.as_mut().enable();
    open(page.as_str()).map_err(|_| anyhow!("Could not open your browser to sign in to {name}."))?;
    let code = tokio::select! {
        c = wait_for_code(&listener, &state, &doors.issuer) => c?,
        _ = cancelled => bail!("Sign-in cancelled."),
        _ = tokio::time::sleep(limit) => bail!("Sign-in to {name} took too long, so it was stopped. Try again."),
    };
    let v = token_request(
        &http,
        &doors.token,
        (&me.id, me.secret.as_deref(), me.basic),
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect), ("code_verifier", &verifier), ("resource", &doors.resource)],
    )
    .await?;
    Ok(Tokens {
        access_token: v["access_token"].as_str().unwrap_or_default().to_string(),
        refresh_token: v["refresh_token"].as_str().map(str::to_string),
        expires_at: expiry(&v),
        token_endpoint: doors.token.to_string(),
        client_id: me.id,
        client_secret: me.secret,
        basic: me.basic,
        resource: doors.resource,
    })
}

async fn wait_for_code(listener: &TcpListener, state: &str, issuer: &str) -> Result<String> {
    let (tx, mut rx) = mpsc::channel(1);
    loop {
        tokio::select! {
            got = rx.recv() => return got.unwrap_or_else(|| Err(anyhow!("Sign-in stopped."))),
            conn = listener.accept() => {
                let (conn, _) = conn?;
                // Side by side: browsers open spare connections that never send anything.
                let (tx, state, issuer) = (tx.clone(), state.to_string(), issuer.to_string());
                tokio::spawn(async move {
                    if let Ok(Some(outcome)) = tokio::time::timeout(Duration::from_secs(10), answer_browser(conn, &state, &issuer)).await {
                        let _ = tx.send(outcome).await;
                    }
                });
            }
        }
    }
}

/// Read one request from the browser and reply. Some(..) when it ends the sign-in.
async fn answer_browser(mut conn: TcpStream, state: &str, issuer: &str) -> Option<Result<String>> {
    let mut head = Vec::new();
    let mut piece = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = conn.read(&mut piece).await.ok()?;
        if n == 0 || head.len() > 16 * 1024 {
            return None;
        }
        head.extend_from_slice(&piece[..n]);
    }
    let head = String::from_utf8_lossy(&head);
    let target = head.lines().next()?.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    if url.path() != "/callback" {
        reply(&mut conn, "404 Not Found", "There is nothing here.").await;
        return None;
    }
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    // Anything without our state, or naming another sign-in service (RFC 9207), is not our answer.
    if get("state").as_deref() != Some(state) || get("iss").is_some_and(|i| i != issuer) {
        reply(&mut conn, "400 Bad Request", "This sign-in link did not match. Go back to MarsMelo and try again.").await;
        return None;
    }
    match get("code") {
        Some(code) if get("error").is_none() => {
            reply(&mut conn, "200 OK", "You can close this tab and go back to MarsMelo.").await;
            Some(Ok(code))
        }
        _ => {
            reply(&mut conn, "200 OK", "Sign-in did not finish. You can close this tab.").await;
            Some(Err(anyhow!("Sign-in was not allowed.")))
        }
    }
}

async fn reply(conn: &mut TcpStream, status: &str, text: &str) {
    let body = format!("<!doctype html><meta charset=\"utf-8\"><title>MarsMelo</title><meta name=\"color-scheme\" content=\"light dark\"><body style=\"font:16px -apple-system,sans-serif;text-align:center;margin-top:20vh\"><p>{text}</p>");
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = conn.write_all(format!("{head}{body}").as_bytes()).await;
    let _ = conn.shutdown().await;
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
