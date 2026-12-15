use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
const ROOM: &str = "abcdefghijklmnopqrstuvwxyz0123456789_-AB";

async fn start() -> std::net::SocketAddr {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(mm_relay::serve(l, mm_relay::RelayConfig::default()));
    addr
}

async fn join(addr: std::net::SocketAddr, room: &str, role: &str) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    connect_async(format!("ws://{addr}/ws?room={room}&role={role}")).await.map(|(w, _)| w)
}

/// Next text frame that is not a presence note.
async fn next_data(ws: &mut Ws) -> String {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("timed out").unwrap().unwrap();
        if let Message::Text(t) = m {
            if !t.starts_with('{') {
                return t.to_string();
            }
        }
    }
}

async fn next_presence(ws: &mut Ws) -> serde_json::Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("timed out").unwrap().unwrap();
        if let Message::Text(t) = m {
            if t.starts_with('{') {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }
}

#[tokio::test]
async fn forwards_both_ways_and_announces_peers() {
    let addr = start().await;
    let mut mac = join(addr, ROOM, "mac").await.unwrap();
    assert_eq!(next_presence(&mut mac).await["phones"], 0);
    let mut p1 = join(addr, ROOM, "phone").await.unwrap();
    let mut p2 = join(addr, ROOM, "phone").await.unwrap();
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
    let mut stranger = join(addr, other, "phone").await.unwrap();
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
async fn rejects_bad_rooms_roles_and_a_fifth_phone() {
    let addr = start().await;
    assert!(join(addr, "short", "mac").await.is_err());
    assert!(join(addr, &"a".repeat(200), "mac").await.is_err());
    assert!(join(addr, "has spaces and is long enough to pass length", "mac").await.is_err());
    assert!(join(addr, ROOM, "admin").await.is_err());
    let mut keep = Vec::new();
    for _ in 0..4 {
        keep.push(join(addr, ROOM, "phone").await.unwrap());
    }
    assert!(join(addr, ROOM, "phone").await.is_err(), "fifth phone must be refused");
    // The Mac is not limited by the phone count.
    assert!(join(addr, ROOM, "mac").await.is_ok());
}

#[tokio::test]
async fn drops_oversized_frames_and_floods() {
    let addr = start().await;
    let mut mac = join(addr, ROOM, "mac").await.unwrap();
    let mut phone = join(addr, ROOM, "phone").await.unwrap();
    phone.send(Message::Text("x".repeat(300 * 1024).into())).await.unwrap();
    // The phone is cut off; the Mac never sees the frame.
    let end = tokio::time::timeout(Duration::from_secs(5), async { while phone.next().await.map(|m| m.is_ok()).unwrap_or(false) {} }).await;
    assert!(end.is_ok(), "oversized frame must close the socket");
    assert!(tokio::time::timeout(Duration::from_millis(300), next_data(&mut mac)).await.is_err());

    let mut phone = join(addr, ROOM, "phone").await.unwrap();
    for i in 0..200 {
        if phone.send(Message::Text(format!("m{i}").into())).await.is_err() {
            break;
        }
    }
    let end = tokio::time::timeout(Duration::from_secs(5), async { while phone.next().await.map(|m| m.is_ok()).unwrap_or(false) {} }).await;
    assert!(end.is_ok(), "flooding must close the socket");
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
    let cfg = mm_relay::RelayConfig { google_client_id: Some("cid.apps.googleusercontent.com".into()), secret: b"0123456789abcdef".to_vec() };
    tokio::spawn(mm_relay::serve(l, cfg));
    let (st, _, body) = http_get(addr, "/auth/google").await;
    assert_eq!(st, 200);
    assert!(body.contains("cid.apps.googleusercontent.com"));
}
