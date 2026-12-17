//! Marsmelo relay: a dumb forwarder with almost no state.
//!
//! A Mac and its phones meet in a "room". Every text frame from the Mac goes to
//! every phone in the room and every frame from a phone goes to the Mac. The
//! frames are end-to-end encrypted, so the relay only ever sees ciphertext.
//! Rooms live in memory and vanish when the last socket leaves.
//!
//! Joining takes a proof: the first frame of a socket is
//! `{"relay":"join","room":..,"role":"mac"|"phone","proof":..}`. The proof is
//! `HMAC(HKDF(secret,"marsmelo-join-v1"), room || role)`; the first Mac of a room
//! also sends `"register":{"phone":<phone proof>}` and the relay keeps only the
//! SHA-256 of the two proofs for as long as the room lives. One Mac per room.
//! Only the relay writes frames that start with `{` (presence, denials).

pub mod google;

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub const MAX_PHONES: usize = 4;
pub const MAX_MACS: usize = 1;
pub const MAX_FRAME: usize = 256 * 1024;
pub const MAX_MSGS_PER_SEC: u32 = 60;
pub const PING_EVERY: Duration = Duration::from_secs(25);
pub const IDLE_AFTER: Duration = Duration::from_secs(90);
/// A new socket must say who it is (the join frame) within this long.
pub const JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// A peer that cannot take a frame this fast is cut off.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_JOIN_FRAME: usize = 1024;

/// Room ids are 32+ url-safe characters (the Mac makes them random).
pub fn valid_room(room: &str) -> bool {
    (32..=128).contains(&room.len()) && room.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Join proofs are base64url of a 32-byte HMAC (43 characters; a little slack is allowed).
pub fn valid_proof(p: &str) -> bool {
    (40..=64).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Which forwarding header, if any, tells the relay the real client address. Anything a client
/// can write itself (`X-Forwarded-For`) must never decide who counts against a limit unless a
/// proxy the operator controls is known to be in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrustProxy {
    /// Every socket counts against the address it connected from (default). Behind a tunnel that
    /// means all clients share the proxy's address.
    #[default]
    None,
    /// Behind Cloudflare or cloudflared: trust `CF-Connecting-IP` (Cloudflare overwrites it).
    Cloudflare,
    /// Behind one reverse proxy that APPENDS the client to `X-Forwarded-For` (nginx, Caddy, Fly):
    /// trust the last entry, the one that proxy added, never the first (a client can fake that).
    ForwardedFor,
}

impl std::str::FromStr for TrustProxy {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "off" => Ok(TrustProxy::None),
            "cloudflare" | "cf" => Ok(TrustProxy::Cloudflare),
            "forwarded-for" | "xff" => Ok(TrustProxy::ForwardedFor),
            other => Err(format!("TRUST_PROXY must be none, cloudflare or forwarded-for (got \"{other}\")")),
        }
    }
}

#[derive(Clone)]
pub struct RelayConfig {
    /// Enables `/auth/google` when set.
    pub google_client_id: Option<String>,
    /// HMAC key for Google room hints (required with `google_client_id`).
    pub secret: Vec<u8>,
    /// Most rooms alive at once.
    pub max_rooms: usize,
    /// Most sockets (joined or not) open at once.
    pub max_sockets: usize,
    /// Most sockets from one client address (see `trust_proxy` for what an address is).
    pub max_per_ip: usize,
    /// Whether a proxy in front is trusted to name the client (default: no).
    pub trust_proxy: TrustProxy,
    /// `/auth/google` attempts allowed per client address per minute.
    pub google_per_ip_per_min: u32,
    /// `/auth/google` attempts allowed in total per minute.
    pub google_per_min: u32,
}

impl Default for RelayConfig {
    fn default() -> RelayConfig {
        RelayConfig {
            google_client_id: None,
            secret: Vec::new(),
            max_rooms: 256,
            max_sockets: 512,
            max_per_ip: 16,
            trust_proxy: TrustProxy::None,
            google_per_ip_per_min: 10,
            google_per_min: 120,
        }
    }
}

impl std::fmt::Debug for RelayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayConfig")
            .field("google_client_id", &self.google_client_id)
            .field("secret", &"<redacted>")
            .field("max_rooms", &self.max_rooms)
            .field("max_sockets", &self.max_sockets)
            .field("max_per_ip", &self.max_per_ip)
            .field("trust_proxy", &self.trust_proxy)
            .finish()
    }
}

impl RelayConfig {
    pub fn from_env() -> anyhow::Result<RelayConfig> {
        let google_client_id = std::env::var("GOOGLE_CLIENT_ID").ok().filter(|s| !s.trim().is_empty());
        let secret = std::env::var("RELAY_SECRET").unwrap_or_default().into_bytes();
        if google_client_id.is_some() && secret.len() < 16 {
            anyhow::bail!("GOOGLE_CLIENT_ID needs RELAY_SECRET (16+ characters) so room hints stay stable");
        }
        let num = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let d = RelayConfig::default();
        Ok(RelayConfig {
            google_client_id,
            secret,
            max_rooms: num("MAX_ROOMS", d.max_rooms),
            max_sockets: num("MAX_SOCKETS", d.max_sockets),
            max_per_ip: num("MAX_PER_IP", d.max_per_ip),
            trust_proxy: std::env::var("TRUST_PROXY").unwrap_or_default().parse().map_err(|e: String| anyhow::anyhow!(e))?,
            google_per_ip_per_min: num("GOOGLE_PER_IP_PER_MIN", d.google_per_ip_per_min as usize) as u32,
            google_per_min: num("GOOGLE_PER_MIN", d.google_per_min as usize) as u32,
        })
    }
}

type Hash = [u8; 32];

fn hash(proof: &str) -> Hash {
    use sha2::{Digest, Sha256};
    Sha256::digest(proof.as_bytes()).into()
}

fn ct_eq(a: &Hash, b: &Hash) -> bool {
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// A room lives while someone is in it. It holds only the *hashes* of the two
/// join proofs (set by the first Mac), never the proofs or any key.
struct Room {
    to_phones: broadcast::Sender<Utf8Bytes>,
    to_mac: broadcast::Sender<Utf8Bytes>,
    phones: usize,
    macs: usize,
    phone_hash: Hash,
    mac_hash: Hash,
}

impl Room {
    fn new(phone_hash: Hash, mac_hash: Hash) -> Room {
        Room { to_phones: broadcast::channel(64).0, to_mac: broadcast::channel(64).0, phones: 0, macs: 0, phone_hash, mac_hash }
    }
    fn announce(&self) {
        let m: Utf8Bytes = json!({"relay": "peers", "mac": self.macs > 0, "phones": self.phones}).to_string().into();
        let _ = self.to_phones.send(m.clone());
        let _ = self.to_mac.send(m);
    }
}

#[derive(Clone)]
pub struct AppState {
    rooms: Arc<Mutex<HashMap<String, Room>>>,
    cfg: Arc<RelayConfig>,
    jwks: Arc<google::Jwks>,
    conns: Arc<Mutex<Conns>>,
    google_limit: Arc<Mutex<MinuteLimit>>,
}

/// Attempts per client address and in total within the current minute (fixed window).
#[derive(Default)]
struct MinuteLimit {
    started: Option<Instant>,
    total: u32,
    per_ip: HashMap<IpAddr, u32>,
}

impl MinuteLimit {
    /// True when this attempt is allowed (and counts it).
    fn allow(&mut self, ip: IpAddr, per_ip: u32, total: u32) -> bool {
        if self.started.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
            *self = MinuteLimit { started: Some(Instant::now()), ..Default::default() };
        }
        if self.total >= total {
            return false;
        }
        let n = self.per_ip.entry(ip).or_insert(0);
        if *n >= per_ip {
            return false;
        }
        *n += 1;
        self.total += 1;
        true
    }
}

#[derive(Default)]
struct Conns {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

impl AppState {
    pub fn room_count(&self) -> usize {
        self.rooms.lock().unwrap().len()
    }
    pub fn socket_count(&self) -> usize {
        self.conns.lock().unwrap().total
    }
}

/// One open socket against the global and per-address budgets.
struct ConnGuard {
    state: AppState,
    ip: IpAddr,
}

impl ConnGuard {
    fn take(state: &AppState, ip: IpAddr) -> Result<ConnGuard, StatusCode> {
        let mut c = state.conns.lock().unwrap();
        if c.total >= state.cfg.max_sockets {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let n = c.per_ip.entry(ip).or_insert(0);
        if *n >= state.cfg.max_per_ip {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        *n += 1;
        c.total += 1;
        Ok(ConnGuard { state: state.clone(), ip })
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut c = self.state.conns.lock().unwrap();
        c.total = c.total.saturating_sub(1);
        if let Some(n) = c.per_ip.get_mut(&self.ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.per_ip.remove(&self.ip);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Mac,
    Phone,
}

/// Holds a slot in a room; frees it (and announces) on drop.
struct Slot {
    state: AppState,
    room: String,
    role: Role,
    send: broadcast::Sender<Utf8Bytes>,
    recv: broadcast::Receiver<Utf8Bytes>,
}

#[derive(Debug, PartialEq, Eq)]
enum Denied {
    /// Wrong proof for this room.
    Proof,
    /// A phone asked for a room whose Mac has not registered it (Mac offline).
    NoRoom,
    /// The room already has a Mac, or its phone slots are full.
    Full,
    /// The relay is at its room limit.
    Busy,
    /// First Mac must say what proof phones will present.
    Register,
}

impl Denied {
    fn code(&self) -> &'static str {
        match self {
            Denied::Proof => "proof",
            Denied::NoRoom => "no_mac",
            Denied::Full => "full",
            Denied::Busy => "busy",
            Denied::Register => "register",
        }
    }
}

impl Slot {
    /// `proof` is the joiner's own proof. The first Mac of a room also sends
    /// `register_phone`, the proof phones will present; both are stored hashed.
    fn join(state: &AppState, room: &str, role: Role, proof: &str, register_phone: Option<&str>) -> Result<Slot, Denied> {
        let mut rooms = state.rooms.lock().unwrap();
        if !rooms.contains_key(room) {
            if role != Role::Mac {
                return Err(Denied::NoRoom);
            }
            let Some(phone) = register_phone.filter(|p| valid_proof(p)) else { return Err(Denied::Register) };
            if rooms.len() >= state.cfg.max_rooms {
                return Err(Denied::Busy);
            }
            rooms.insert(room.to_string(), Room::new(hash(phone), hash(proof)));
        }
        let r = rooms.get_mut(room).expect("room exists");
        let fresh = r.macs == 0 && r.phones == 0;
        let expected = match role {
            Role::Mac => &r.mac_hash,
            Role::Phone => &r.phone_hash,
        };
        let verdict = if !ct_eq(expected, &hash(proof)) {
            Err(Denied::Proof)
        } else {
            match role {
                Role::Phone if r.phones >= MAX_PHONES => Err(Denied::Full),
                Role::Mac if r.macs >= MAX_MACS => Err(Denied::Full),
                _ => Ok(()),
            }
        };
        if let Err(d) = verdict {
            if fresh {
                rooms.remove(room);
            }
            return Err(d);
        }
        match role {
            Role::Phone => r.phones += 1,
            Role::Mac => r.macs += 1,
        }
        let (send, recv) = match role {
            Role::Mac => (r.to_phones.clone(), r.to_mac.subscribe()),
            Role::Phone => (r.to_mac.clone(), r.to_phones.subscribe()),
        };
        r.announce();
        Ok(Slot { state: state.clone(), room: room.to_string(), role, send, recv })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut rooms = self.state.rooms.lock().unwrap();
        if let Some(r) = rooms.get_mut(&self.room) {
            match self.role {
                Role::Mac => r.macs = r.macs.saturating_sub(1),
                Role::Phone => r.phones = r.phones.saturating_sub(1),
            }
            if r.macs == 0 && r.phones == 0 {
                rooms.remove(&self.room);
            } else {
                r.announce();
            }
        }
    }
}

/// Addresses a proxy of ours can plausibly have: this machine, a private LAN, a container or
/// private network. A proxy header from anywhere else is never believed, whatever the config says.
fn is_proxy_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// The address a socket counts against. The peer itself, unless the operator said a proxy is in
/// front (`TrustProxy`) AND the peer looks like that proxy: then the one header that proxy writes.
fn client_ip(peer: SocketAddr, headers: &HeaderMap, trust: TrustProxy) -> IpAddr {
    if !is_proxy_peer(peer.ip()) {
        return peer.ip();
    }
    let fwd = match trust {
        TrustProxy::None => None,
        TrustProxy::Cloudflare => headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<IpAddr>().ok()),
        // The last entry of the last header line is what the nearest proxy appended.
        TrustProxy::ForwardedFor => headers
            .get_all("x-forwarded-for")
            .iter()
            .next_back()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok()),
    };
    fwd.unwrap_or(peer.ip())
}

async fn ws_handler(State(st): State<AppState>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let guard = match ConnGuard::take(&st, client_ip(peer, &headers, st.cfg.trust_proxy)) {
        Ok(g) => g,
        Err(code) => return (code, "too many connections").into_response(),
    };
    ws.max_message_size(MAX_FRAME).max_frame_size(MAX_FRAME).on_upgrade(move |sock| socket_loop(sock, st, guard))
}

#[derive(Deserialize)]
struct JoinFrame {
    relay: String,
    room: String,
    role: String,
    proof: String,
    #[serde(default)]
    register: Option<Register>,
}

#[derive(Deserialize)]
struct Register {
    phone: String,
}

async fn send_text(sock: &mut WebSocket, t: impl Into<Utf8Bytes>) -> bool {
    matches!(tokio::time::timeout(WRITE_TIMEOUT, sock.send(Message::Text(t.into()))).await, Ok(Ok(())))
}

async fn deny(sock: &mut WebSocket, reason: &str) {
    let _ = send_text(sock, json!({"relay": "denied", "reason": reason}).to_string()).await;
    let _ = tokio::time::timeout(WRITE_TIMEOUT, sock.send(Message::Close(Some(CloseFrame { code: 1008, reason: "denied".into() })))).await;
}

/// The first frame of a socket: who it is and the proof that it may be there.
async fn read_join(sock: &mut WebSocket, st: &AppState) -> Result<Slot, &'static str> {
    let first = match tokio::time::timeout(JOIN_TIMEOUT, sock.recv()).await {
        Ok(Some(Ok(Message::Text(t)))) if t.len() <= MAX_JOIN_FRAME => t,
        _ => return Err("join"),
    };
    let j: JoinFrame = serde_json::from_str(&first).map_err(|_| "join")?;
    if j.relay != "join" || !valid_room(&j.room) || !valid_proof(&j.proof) {
        return Err("join");
    }
    let role = match j.role.as_str() {
        "mac" => Role::Mac,
        "phone" => Role::Phone,
        _ => return Err("join"),
    };
    let reg = if role == Role::Mac { j.register.as_ref().map(|r| r.phone.as_str()) } else { None };
    Slot::join(st, &j.room, role, &j.proof, reg).map_err(|d| d.code())
}

async fn socket_loop(mut sock: WebSocket, st: AppState, _guard: ConnGuard) {
    let mut slot = match read_join(&mut sock, &st).await {
        Ok(s) => s,
        Err(reason) => return deny(&mut sock, reason).await,
    };
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut last_seen = Instant::now();
    let (mut window, mut in_window) = (Instant::now(), 0u32);
    loop {
        tokio::select! {
            incoming = sock.recv() => {
                let Some(Ok(msg)) = incoming else { break };
                last_seen = Instant::now();
                match msg {
                    Message::Text(t) => {
                        // Frames are base64 ciphertext. A '{' is a relay note, and only the
                        // relay writes those: a client that tries is cut off.
                        if t.starts_with('{') {
                            let _ = sock.send(Message::Close(Some(CloseFrame { code: 1008, reason: "relay notes come from the relay".into() }))).await;
                            break;
                        }
                        if window.elapsed() >= Duration::from_secs(1) {
                            window = Instant::now();
                            in_window = 0;
                        }
                        in_window += 1;
                        if in_window > MAX_MSGS_PER_SEC {
                            let _ = sock.send(Message::Close(Some(CloseFrame { code: 1008, reason: "too many messages".into() }))).await;
                            break;
                        }
                        let _ = slot.send.send(t);
                    }
                    Message::Close(_) => break,
                    Message::Binary(_) => {
                        let _ = sock.send(Message::Close(Some(CloseFrame { code: 1003, reason: "text frames only".into() }))).await;
                        break;
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                }
            }
            out = slot.recv.recv() => match out {
                Ok(t) => { if !send_text(&mut sock, t).await { break; } }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = ping.tick() => {
                if last_seen.elapsed() > IDLE_AFTER { break; }
                if !matches!(tokio::time::timeout(WRITE_TIMEOUT, sock.send(Message::Ping(Vec::new().into()))).await, Ok(Ok(()))) { break; }
            }
        }
    }
}

// ------------------------------------------------------------------ static

const INDEX: &str = include_str!("../web/index.html");
const CSS: &str = include_str!("../web/phone.css");
const JS: &str = include_str!("../web/phone.js");
const MANIFEST: &str = include_str!("../web/manifest.webmanifest");
const MMCRYPTO: &str = include_str!("../web/mmcrypto.js");
const SW: &str = include_str!("../web/sw.js");
const ICON_SVG: &str = include_str!("../web/icon.svg");
const ICON_192: &[u8] = include_bytes!("../web/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../web/icon-512.png");

/// The Content-Security-Policy for the phone page. `host` is the Host header the
/// page was fetched from: the page may only open sockets back to that same host.
fn csp(host: Option<&str>, google: bool) -> String {
    let host = host.filter(|h| !h.is_empty() && h.len() <= 255 && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')));
    let mut connect = String::from("'self'");
    if let Some(h) = host {
        connect.push_str(&format!(" ws://{h} wss://{h}"));
    }
    let (script, style, img, frame) = if google {
        connect.push_str(" https://accounts.google.com/gsi/");
        (
            "'self' https://accounts.google.com/gsi/client",
            "'self' 'unsafe-inline' https://accounts.google.com/gsi/style",
            "'self' data: https://*.googleusercontent.com",
            "https://accounts.google.com/gsi/",
        )
    } else {
        ("'self'", "'self' 'unsafe-inline'", "'self' data:", "'none'")
    };
    format!(
        "default-src 'self'; script-src {script}; style-src {style}; img-src {img}; connect-src {connect}; frame-src {frame}; \
frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'"
    )
}

fn asset(st: &AppState, headers: &HeaderMap, content_type: &'static str, body: impl IntoResponse, cache: &'static str) -> Response {
    let mut r = body.into_response();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(v) = HeaderValue::from_str(&csp(host, st.cfg.google_client_id.is_some())) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    h.insert(HeaderName::from_static("x-frame-options"), HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(HeaderName::from_static("x-content-type-options"), HeaderValue::from_static("nosniff"));
    r
}

// ------------------------------------------------------------------ auth

async fn auth_config(State(st): State<AppState>) -> Response {
    match &st.cfg.google_client_id {
        Some(id) => Json(json!({"client_id": id})).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct GoogleBody {
    id_token: String,
}

async fn auth_google(State(st): State<AppState>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(b): Json<GoogleBody>) -> Response {
    let Some(client_id) = &st.cfg.google_client_id else { return StatusCode::NOT_FOUND.into_response() };
    // Each attempt can make the relay call Google, so attempts are limited per address and overall.
    let ip = client_ip(peer, &headers, st.cfg.trust_proxy);
    if !st.google_limit.lock().unwrap().allow(ip, st.cfg.google_per_ip_per_min, st.cfg.google_per_min) {
        return (StatusCode::TOO_MANY_REQUESTS, "too many sign-in attempts, try again in a minute").into_response();
    }
    match st.jwks.verify(&b.id_token, client_id).await {
        Ok(claims) => {
            let d = google::derive(&st.cfg.secret, &claims.sub);
            Json(json!({"room": d.room, "key": d.key, "email": claims.email})).into_response()
        }
        Err(e) => (StatusCode::UNAUTHORIZED, format!("{e}")).into_response(),
    }
}

pub fn app_state(cfg: RelayConfig) -> AppState {
    AppState { rooms: Default::default(), cfg: Arc::new(cfg), jwks: Default::default(), conns: Default::default(), google_limit: Default::default() }
}

pub fn router(cfg: RelayConfig) -> Router {
    router_with(app_state(cfg))
}

pub fn router_with(state: AppState) -> Router {
    macro_rules! page {
        ($ct:expr, $body:expr, $cache:expr) => {
            get(|State(st): State<AppState>, h: HeaderMap| async move { asset(&st, &h, $ct, $body, $cache) })
        };
    }
    Router::new()
        .route("/", page!("text/html; charset=utf-8", INDEX, "no-cache"))
        .route("/phone.css", page!("text/css; charset=utf-8", CSS, "no-cache"))
        .route("/phone.js", page!("text/javascript; charset=utf-8", JS, "no-cache"))
        .route("/mmcrypto.js", page!("text/javascript; charset=utf-8", MMCRYPTO, "no-cache"))
        .route("/manifest.webmanifest", page!("application/manifest+json", MANIFEST, "no-cache"))
        .route(
            "/sw.js",
            get(|State(st): State<AppState>, h: HeaderMap| async move {
                let mut r = asset(&st, &h, "text/javascript; charset=utf-8", SW, "no-cache");
                r.headers_mut().insert(HeaderName::from_static("service-worker-allowed"), HeaderValue::from_static("/"));
                r
            }),
        )
        .route("/icon.svg", page!("image/svg+xml", ICON_SVG, "public, max-age=86400"))
        .route("/icon-192.png", page!("image/png", ICON_192, "public, max-age=86400"))
        .route("/icon-512.png", page!("image/png", ICON_512, "public, max-age=86400"))
        .route("/healthz", get(|| async { "ok" }))
        .route("/ws", get(ws_handler))
        .route("/auth/google", get(auth_config).post(auth_google))
        .with_state(state)
}

/// Serve the relay on `addr` until the future is dropped.
pub async fn serve(listener: tokio::net::TcpListener, cfg: RelayConfig) -> std::io::Result<()> {
    axum::serve(listener, router(cfg).into_make_service_with_connect_info::<SocketAddr>()).await
}
