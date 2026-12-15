//! Marsmelo relay: a dumb, stateless forwarder.
//!
//! A Mac and its phones meet in a "room". Every text frame from the Mac goes to
//! every phone in the room and every frame from a phone goes to the Mac. The
//! frames are end-to-end encrypted, so the relay only ever sees ciphertext.
//! Rooms live in memory and vanish when the last socket leaves.

pub mod google;

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub const MAX_PHONES: usize = 4;
pub const MAX_FRAME: usize = 256 * 1024;
pub const MAX_MSGS_PER_SEC: u32 = 60;
pub const PING_EVERY: Duration = Duration::from_secs(25);
pub const IDLE_AFTER: Duration = Duration::from_secs(90);

/// Room ids are 32+ url-safe characters (the Mac makes them random).
pub fn valid_room(room: &str) -> bool {
    (32..=128).contains(&room.len()) && room.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Clone, Default)]
pub struct RelayConfig {
    /// Enables `/auth/google` when set.
    pub google_client_id: Option<String>,
    /// HMAC key for Google room hints (required with `google_client_id`).
    pub secret: Vec<u8>,
}

impl RelayConfig {
    pub fn from_env() -> anyhow::Result<RelayConfig> {
        let google_client_id = std::env::var("GOOGLE_CLIENT_ID").ok().filter(|s| !s.trim().is_empty());
        let secret = std::env::var("RELAY_SECRET").unwrap_or_default().into_bytes();
        if google_client_id.is_some() && secret.len() < 16 {
            anyhow::bail!("GOOGLE_CLIENT_ID needs RELAY_SECRET (16+ characters) so room hints stay stable");
        }
        Ok(RelayConfig { google_client_id, secret })
    }
}

struct Room {
    to_phones: broadcast::Sender<Utf8Bytes>,
    to_mac: broadcast::Sender<Utf8Bytes>,
    phones: usize,
    macs: usize,
}

impl Room {
    fn new() -> Room {
        Room { to_phones: broadcast::channel(64).0, to_mac: broadcast::channel(64).0, phones: 0, macs: 0 }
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
}

impl AppState {
    pub fn room_count(&self) -> usize {
        self.rooms.lock().unwrap().len()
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

impl Slot {
    fn join(state: &AppState, room: &str, role: Role) -> Result<Slot, StatusCode> {
        let mut rooms = state.rooms.lock().unwrap();
        let r = rooms.entry(room.to_string()).or_insert_with(Room::new);
        match role {
            Role::Phone if r.phones >= MAX_PHONES => return Err(StatusCode::TOO_MANY_REQUESTS),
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

#[derive(Deserialize)]
struct WsQuery {
    room: String,
    role: String,
}

async fn ws_handler(State(st): State<AppState>, Query(q): Query<WsQuery>, ws: WebSocketUpgrade) -> Response {
    if !valid_room(&q.room) {
        return (StatusCode::BAD_REQUEST, "room must be 32+ url-safe characters").into_response();
    }
    let role = match q.role.as_str() {
        "mac" => Role::Mac,
        "phone" => Role::Phone,
        _ => return (StatusCode::BAD_REQUEST, "role must be mac or phone").into_response(),
    };
    let slot = match Slot::join(&st, &q.room, role) {
        Ok(s) => s,
        Err(code) => return (code, "this room already has the maximum number of phones").into_response(),
    };
    ws.max_message_size(MAX_FRAME).max_frame_size(MAX_FRAME).on_upgrade(move |sock| socket_loop(sock, slot))
}

async fn socket_loop(mut sock: WebSocket, mut slot: Slot) {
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
                Ok(t) => { if sock.send(Message::Text(t)).await.is_err() { break; } }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = ping.tick() => {
                if last_seen.elapsed() > IDLE_AFTER { break; }
                if sock.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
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

const CSP: &str = "default-src 'self'; script-src 'self' https://accounts.google.com/gsi/client; \
style-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/style; img-src 'self' data: https://*.googleusercontent.com; \
connect-src 'self' ws: wss: https://accounts.google.com/gsi/; frame-src https://accounts.google.com/gsi/; \
base-uri 'none'; form-action 'none'; object-src 'none'";

fn asset(content_type: &'static str, body: impl IntoResponse, cache: &'static str) -> Response {
    let mut r = body.into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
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

async fn auth_google(State(st): State<AppState>, Json(b): Json<GoogleBody>) -> Response {
    let Some(client_id) = &st.cfg.google_client_id else { return StatusCode::NOT_FOUND.into_response() };
    match st.jwks.verify(&b.id_token, client_id).await {
        Ok(claims) => {
            let d = google::derive(&st.cfg.secret, &claims.sub);
            Json(json!({"room": d.room, "key": d.key, "email": claims.email})).into_response()
        }
        Err(e) => (StatusCode::UNAUTHORIZED, format!("{e}")).into_response(),
    }
}

pub fn app_state(cfg: RelayConfig) -> AppState {
    AppState { rooms: Default::default(), cfg: Arc::new(cfg), jwks: Default::default() }
}

pub fn router(cfg: RelayConfig) -> Router {
    router_with(app_state(cfg))
}

pub fn router_with(state: AppState) -> Router {
    Router::new()
        .route("/", get(|| async { asset("text/html; charset=utf-8", INDEX, "no-cache") }))
        .route("/phone.css", get(|| async { asset("text/css; charset=utf-8", CSS, "no-cache") }))
        .route("/phone.js", get(|| async { asset("text/javascript; charset=utf-8", JS, "no-cache") }))
        .route("/mmcrypto.js", get(|| async { asset("text/javascript; charset=utf-8", MMCRYPTO, "no-cache") }))
        .route("/manifest.webmanifest", get(|| async { asset("application/manifest+json", MANIFEST, "no-cache") }))
        .route(
            "/sw.js",
            get(|| async {
                let mut r = asset("text/javascript; charset=utf-8", SW, "no-cache");
                r.headers_mut().insert(HeaderName::from_static("service-worker-allowed"), HeaderValue::from_static("/"));
                r
            }),
        )
        .route("/icon.svg", get(|| async { asset("image/svg+xml", ICON_SVG, "public, max-age=86400") }))
        .route("/icon-192.png", get(|| async { asset("image/png", ICON_192, "public, max-age=86400") }))
        .route("/icon-512.png", get(|| async { asset("image/png", ICON_512, "public, max-age=86400") }))
        .route("/healthz", get(|| async { "ok" }))
        .route("/ws", get(ws_handler))
        .route("/auth/google", get(auth_config).post(auth_google))
        .with_state(state)
}

/// Serve the relay on `addr` until the future is dropped.
pub async fn serve(listener: tokio::net::TcpListener, cfg: RelayConfig) -> std::io::Result<()> {
    axum::serve(listener, router(cfg)).await
}
