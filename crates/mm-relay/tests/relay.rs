use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
const ROOM: &str = "abcdefghijklmnopqrstuvwxyz0123456789_-AB";

const MAC_P: &str = "macproofmacproofmacproofmacproofmacproofmac";
const PHONE_P: &str = "phoneproofphoneproofphoneproofphoneproofpho";

async fn start_with(cfg: mm_relay::RelayConfig) -> std::net::SocketAddr {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(mm_relay::serve(l, cfg));
    addr
}

async fn start() -> std::net::SocketAddr {
    start_with(mm_relay::RelayConfig::default()).await
}

/// Connect and send the join frame; Ok once the relay lets us in (its first note is the
/// presence), Err(reason) when it denies us or hangs up.
async fn try_join(addr: std::net::SocketAddr, room: &str, role: &str, proof: &str, register: Option<&str>) -> Result<(Ws, serde_json::Value), String> {
    let (mut ws, _) = connect_async(format!("ws://{addr}/ws")).await.map_err(|e| e.to_string())?;
    let mut j = serde_json::json!({"relay": "join", "room": room, "role": role, "proof": proof});
    if let Some(p) = register {
        j["register"] = serde_json::json!({"phone": p});
    }
    ws.send(Message::Text(j.to_string().into())).await.map_err(|e| e.to_string())?;
    loop {
        match tokio::time::timeout(Duration::from_secs(8), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: serde_json::Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                if v["relay"] == "denied" {
                    return Err(v["reason"].as_str().unwrap_or("denied").to_string());
                }
                return Ok((ws, v));
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return Err("closed".into()),
            Ok(Some(Ok(_))) => continue,
            Err(_) => return Err("timeout".into()),
        }
    }
}

async fn mac(addr: std::net::SocketAddr, room: &str) -> Result<Ws, String> {
    try_join(addr, room, "mac", MAC_P, Some(PHONE_P)).await.map(|(w, _)| w)
}

async fn phone(addr: std::net::SocketAddr, room: &str) -> Result<Ws, String> {
    try_join(addr, room, "phone", PHONE_P, None).await.map(|(w, _)| w)
}

/// Next text frame that is not a presence note.
async fn next_data(ws: &mut Ws) -> String {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("timed out").unwrap().unwrap();
        if let Message::Text(t) = m
            && !t.starts_with('{')
        {
            return t.to_string();
        }
    }
}

async fn next_presence(ws: &mut Ws) -> serde_json::Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("timed out").unwrap().unwrap();
        if let Message::Text(t) = m
            && t.starts_with('{')
        {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

async fn closed(ws: &mut Ws) -> bool {
    tokio::time::timeout(Duration::from_secs(5), async { while ws.next().await.map(|m| m.is_ok()).unwrap_or(false) {} }).await.is_ok()
}

#[tokio::test]
async fn forwards_both_ways_and_announces_peers() {
    let addr = start().await;
    let mut mac = mac(addr, ROOM).await.unwrap();
    let mut p1 = phone(addr, ROOM).await.unwrap();
    let mut p2 = phone(addr, ROOM).await.unwrap();
    // The Mac hears about each phone.
    assert_eq!(next_presence(&mut mac).await["phones"], 1);
    assert_eq!(next_presence(&mut mac).await["phones"], 2);

    mac.send(Message::Text("from-mac".into())).await.unwrap();
    assert_eq!(next_data(&mut p1).await, "from-mac");
    assert_eq!(next_data(&mut p2).await, "from-mac");

    p1.send(Message::Text("from-phone".into())).await.unwrap();
    assert_eq!(next_data(&mut mac).await, "from-phone");

    // A different room hears nothing.
    let other = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";
    let _other_mac = self::mac(addr, other).await.unwrap();
    let mut stranger = phone(addr, other).await.unwrap();
    mac.send(Message::Text("again".into())).await.unwrap();
    assert_eq!(next_data(&mut p2).await, "again");
    assert!(tokio::time::timeout(Duration::from_millis(300), next_data(&mut stranger)).await.is_err());

    drop(p2);
    // Presence drops back to one phone.
    loop {
        if next_presence(&mut mac).await["phones"] == 1 {
            break;
        }
    }
}

#[tokio::test]
async fn join_proof_is_required() {
    let addr = start().await;
    // A phone cannot create a room: no Mac has registered it.
    assert_eq!(try_join(addr, ROOM, "phone", PHONE_P, None).await.err().unwrap(), "no_mac");
    // The first Mac must say what proof phones will use.
    assert_eq!(try_join(addr, ROOM, "mac", MAC_P, None).await.err().unwrap(), "register");
    let _mac = mac(addr, ROOM).await.unwrap();
    // Wrong proofs for either role are refused, even with a registration attached.
    assert_eq!(try_join(addr, ROOM, "phone", "wrongwrongwrongwrongwrongwrongwrongwrongwro", None).await.err().unwrap(), "proof");
    assert_eq!(try_join(addr, ROOM, "phone", MAC_P, None).await.err().unwrap(), "proof", "the Mac's proof is not a phone proof");
    // The right proof gets in.
    assert!(phone(addr, ROOM).await.is_ok());
}

#[tokio::test]
async fn a_second_mac_is_rejected_and_cannot_overwrite_the_proofs() {
    let addr = start().await;
    let mut first = mac(addr, ROOM).await.unwrap();
    // Same proof or not, a second Mac is refused while the first is there.
    assert_eq!(try_join(addr, ROOM, "mac", MAC_P, Some(PHONE_P)).await.err().unwrap(), "full");
    // A rival cannot re-register the room with its own proofs.
    let evil = "evilevilevilevilevilevilevilevilevilevilevil";
    assert_eq!(try_join(addr, ROOM, "mac", evil, Some(evil)).await.err().unwrap(), "proof");
    // The real phones still get in and the Mac still hears them.
    let mut p = phone(addr, ROOM).await.unwrap();
    assert_eq!(next_presence(&mut first).await["phones"], 1);
    p.send(Message::Text("hi".into())).await.unwrap();
    assert_eq!(next_data(&mut first).await, "hi");
    // After the Mac leaves and returns (the phone keeps the room alive), it can rejoin.
    drop(first);
    assert_eq!(next_presence(&mut p).await["mac"], false);
    assert!(mac(addr, ROOM).await.is_ok());
}

#[tokio::test]
async fn rejects_bad_rooms_roles_join_frames_and_a_fifth_phone() {
    let addr = start().await;
    assert!(mac(addr, "short").await.is_err());
    assert!(mac(addr, &"a".repeat(200)).await.is_err());
    assert!(mac(addr, "has spaces and is long enough to pass length").await.is_err());
    assert!(try_join(addr, ROOM, "admin", MAC_P, Some(PHONE_P)).await.is_err());
    assert!(try_join(addr, ROOM, "mac", "short", Some(PHONE_P)).await.is_err());
    // The old query-string style is gone: nothing but a join frame works.
    let (mut ws, _) = connect_async(format!("ws://{addr}/ws?room={ROOM}&role=mac")).await.unwrap();
    ws.send(Message::Text("not json".into())).await.unwrap();
    assert!(closed(&mut ws).await);
    let _mac = mac(addr, ROOM).await.unwrap();
    let mut keep = Vec::new();
    for _ in 0..4 {
        keep.push(phone(addr, ROOM).await.unwrap());
    }
    assert_eq!(try_join(addr, ROOM, "phone", PHONE_P, None).await.err().unwrap(), "full", "fifth phone must be refused");
}

#[tokio::test]
async fn a_socket_that_never_joins_is_dropped() {
    let addr = start().await;
    let (mut ws, _) = connect_async(format!("ws://{addr}/ws")).await.unwrap();
    let t = std::time::Instant::now();
    let end = tokio::time::timeout(Duration::from_secs(9), async { while ws.next().await.map(|m| m.is_ok()).unwrap_or(false) {} }).await;
    assert!(end.is_ok(), "silent sockets must be closed");
    assert!(t.elapsed() < Duration::from_secs(8));
}

#[tokio::test]
async fn clients_cannot_forge_relay_notes() {
    let addr = start().await;
    let mut mac = mac(addr, ROOM).await.unwrap();
    let mut p = phone(addr, ROOM).await.unwrap();
    assert_eq!(next_presence(&mut mac).await["phones"], 1);
    p.send(Message::Text(r#"{"relay":"peers","mac":true,"phones":0}"#.into())).await.unwrap();
    assert!(closed(&mut p).await, "a forged presence note closes the sender");
    // The Mac sees the real presence change (phone left), never the forgery.
    let n = next_presence(&mut mac).await;
    assert_eq!(n["phones"], 0, "{n}");
}

#[tokio::test]
async fn drops_oversized_frames_and_floods() {
    let addr = start().await;
    let mut mac = mac(addr, ROOM).await.unwrap();
    let mut phone_ws = phone(addr, ROOM).await.unwrap();
    phone_ws.send(Message::Text("x".repeat(300 * 1024).into())).await.unwrap();
    // The phone is cut off; the Mac never sees the frame.
    assert!(closed(&mut phone_ws).await, "oversized frame must close the socket");
    assert!(tokio::time::timeout(Duration::from_millis(300), next_data(&mut mac)).await.is_err());

    let mut phone_ws = phone(addr, ROOM).await.unwrap();
    for i in 0..200 {
        if phone_ws.send(Message::Text(format!("m{i}").into())).await.is_err() {
            break;
        }
    }
    assert!(closed(&mut phone_ws).await, "flooding must close the socket");
}

#[tokio::test]
async fn global_and_per_address_limits_hold() {
    // Per address: 3 sockets, the 4th is refused at the upgrade.
    let addr = start_with(mm_relay::RelayConfig { max_per_ip: 3, ..Default::default() }).await;
    let mut held = Vec::new();
    for _ in 0..3 {
        held.push(connect_async(format!("ws://{addr}/ws")).await.unwrap());
    }
    assert!(connect_async(format!("ws://{addr}/ws")).await.is_err(), "per-address cap");
    drop(held);

    // A configured proxy is trusted to say who the client is (here: it appends to X-Forwarded-For).
    let addr = start_with(mm_relay::RelayConfig { max_per_ip: 1, trust_proxy: mm_relay::TrustProxy::ForwardedFor, ..Default::default() }).await;
    let mut a = format!("ws://{addr}/ws").into_client_request().unwrap();
    a.headers_mut().insert("x-forwarded-for", "203.0.113.1".parse().unwrap());
    let mut b = format!("ws://{addr}/ws").into_client_request().unwrap();
    b.headers_mut().insert("x-forwarded-for", "203.0.113.2".parse().unwrap());
    let _one = connect_async(a.clone()).await.unwrap();
    let _two = connect_async(b).await.unwrap();
    assert!(connect_async(a).await.is_err(), "same forwarded client twice");

    // Rooms: the third room is refused.
    let addr = start_with(mm_relay::RelayConfig { max_rooms: 2, ..Default::default() }).await;
    let r = |c: char| c.to_string().repeat(40);
    let _m1 = mac(addr, &r('a')).await.unwrap();
    let _m2 = mac(addr, &r('b')).await.unwrap();
    assert_eq!(try_join(addr, &r('c'), "mac", MAC_P, Some(PHONE_P)).await.err().unwrap(), "busy");
    // Total sockets.
    let addr = start_with(mm_relay::RelayConfig { max_sockets: 2, ..Default::default() }).await;
    let _a = connect_async(format!("ws://{addr}/ws")).await.unwrap();
    let _b = connect_async(format!("ws://{addr}/ws")).await.unwrap();
    assert!(connect_async(format!("ws://{addr}/ws")).await.is_err(), "global socket cap");
}

async fn http_get(addr: std::net::SocketAddr, path: &str) -> (u16, String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    (status, head.to_lowercase(), body.to_string())
}

#[tokio::test]
async fn serves_the_phone_app_and_hides_google_by_default() {
    let addr = start().await;
    let (st, head, body) = http_get(addr, "/").await;
    assert_eq!(st, 200);
    assert!(head.contains("text/html") && head.contains("content-security-policy"));
    // Cannot be framed, and may only open sockets back to its own host (no Google without Google).
    assert!(head.contains("frame-ancestors 'none'") && head.contains("x-frame-options: deny"), "{head}");
    assert!(head.contains("connect-src 'self' ws://x wss://x;"), "{head}");
    assert!(!head.contains("google") && !head.contains("connect-src 'self' ws: wss:"), "{head}");
    assert!(body.contains("<html"));
    for (path, ct) in [("/phone.js", "javascript"), ("/phone.css", "text/css"), ("/mmcrypto.js", "javascript"), ("/sw.js", "javascript"), ("/manifest.webmanifest", "manifest+json"), ("/icon-192.png", "image/png")] {
        let (st, head, _) = http_get(addr, path).await;
        assert_eq!(st, 200, "{path}");
        assert!(head.contains(ct), "{path}: {head}");
    }
    assert_eq!(http_get(addr, "/healthz").await.0, 200);
    assert_eq!(http_get(addr, "/auth/google").await.0, 404);
    assert_eq!(http_get(addr, "/nope").await.0, 404);
}

#[tokio::test]
async fn google_endpoint_appears_when_configured() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let cfg = mm_relay::RelayConfig { google_client_id: Some("cid.apps.googleusercontent.com".into()), secret: b"0123456789abcdef".to_vec(), ..Default::default() };
    tokio::spawn(mm_relay::serve(l, cfg));
    let (st, _, body) = http_get(addr, "/auth/google").await;
    assert_eq!(st, 200);
    assert!(body.contains("cid.apps.googleusercontent.com"));
    // Google's endpoints are only allowed by the page's CSP when Google sign-in is on.
    let (_, head, _) = http_get(addr, "/").await;
    assert!(head.contains("accounts.google.com") && head.contains("frame-ancestors 'none'"), "{head}");
}


fn with_header(addr: std::net::SocketAddr, name: &'static str, value: &str) -> tokio_tungstenite::tungstenite::handshake::client::Request {
    let mut r = format!("ws://{addr}/ws").into_client_request().unwrap();
    r.headers_mut().insert(name, value.parse().unwrap());
    r
}

#[tokio::test]
async fn forwarding_headers_are_ignored_unless_a_proxy_is_configured() {
    // Default: every socket counts against the peer address, so changing X-Forwarded-For buys nothing.
    let addr = start_with(mm_relay::RelayConfig { max_per_ip: 1, ..Default::default() }).await;
    let _one = connect_async(with_header(addr, "x-forwarded-for", "203.0.113.1")).await.unwrap();
    assert!(connect_async(with_header(addr, "x-forwarded-for", "203.0.113.2")).await.is_err(), "a spoofed header must not dodge the per-address limit");
    assert!(connect_async(with_header(addr, "cf-connecting-ip", "203.0.113.3")).await.is_err(), "nor CF-Connecting-IP");
}

#[tokio::test]
async fn forwarded_for_trusts_only_the_entry_the_proxy_added() {
    let cfg = mm_relay::RelayConfig { max_per_ip: 1, trust_proxy: mm_relay::TrustProxy::ForwardedFor, ..Default::default() };
    let addr = start_with(cfg).await;
    // The client writes the first value; the proxy appended the real address (198.51.100.7) last.
    let _one = connect_async(with_header(addr, "x-forwarded-for", "1.1.1.1, 198.51.100.7")).await.unwrap();
    assert!(
        connect_async(with_header(addr, "x-forwarded-for", "2.2.2.2, 198.51.100.7")).await.is_err(),
        "changing the client-written first value must not make a new client"
    );
    let _other = connect_async(with_header(addr, "x-forwarded-for", "2.2.2.2, 198.51.100.8")).await.unwrap();
    // cf-connecting-ip means nothing in this mode: it counts as the peer (127.0.0.1), one socket, then the limit.
    let _peer = connect_async(with_header(addr, "cf-connecting-ip", "198.51.100.9")).await.unwrap();
    assert!(connect_async(with_header(addr, "cf-connecting-ip", "198.51.100.10")).await.is_err());
}

#[tokio::test]
async fn cloudflare_mode_uses_cf_connecting_ip_only() {
    let cfg = mm_relay::RelayConfig { max_per_ip: 1, trust_proxy: mm_relay::TrustProxy::Cloudflare, ..Default::default() };
    let addr = start_with(cfg).await;
    let _one = connect_async(with_header(addr, "cf-connecting-ip", "198.51.100.1")).await.unwrap();
    let _two = connect_async(with_header(addr, "cf-connecting-ip", "198.51.100.2")).await.unwrap();
    assert!(connect_async(with_header(addr, "cf-connecting-ip", "198.51.100.1")).await.is_err());
    // X-Forwarded-For is not read here, so it cannot be used to look like someone else.
    let _peer = connect_async(with_header(addr, "x-forwarded-for", "198.51.100.77")).await.expect("falls back to the peer (127.0.0.1), first socket from it");
    assert!(connect_async(with_header(addr, "x-forwarded-for", "198.51.100.78")).await.is_err(), "and the peer is now at its limit");
}

#[tokio::test]
async fn google_sign_in_attempts_are_rate_limited() {
    let cfg = mm_relay::RelayConfig {
        google_client_id: Some("cid.apps.googleusercontent.com".into()),
        secret: b"0123456789abcdef".to_vec(),
        google_per_ip_per_min: 3,
        ..Default::default()
    };
    let addr = start_with(cfg).await;
    let post = |n: usize| async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let body = r#"{"id_token":"not-a-jwt"}"#;
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(format!("POST /auth/google HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let _ = n;
        String::from_utf8_lossy(&buf).split(' ').nth(1).unwrap().parse::<u16>().unwrap()
    };
    // The first three reach token checking (a junk token is 401, without any call to Google), then 429.
    let codes = [post(0).await, post(1).await, post(2).await, post(3).await, post(4).await];
    assert_eq!(codes, [401, 401, 401, 429, 429], "{codes:?}");
}
