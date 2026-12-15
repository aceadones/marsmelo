//! A fake phone talks to the real relay and the real Mac link (practice
//! desktop, offline demo brain). Everything on the wire is encrypted.

use futures_util::{SinkExt, StreamExt};
use mm_core::Runtime;
use mm_remote::crypto::{AAD_MAC_TO_PHONE, AAD_PHONE_TO_MAC, derive_key, open, seal};
use mm_remote::{MemoryStore, Pairing, PairingStore, RemoteLink, serve_on};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Phone {
    ws: Ws,
    key: [u8; 32],
    seq: u64,
}

impl Phone {
    async fn join(addr: std::net::SocketAddr, p: &Pairing) -> Phone {
        let (ws, _) = connect_async(format!("ws://{addr}/ws?room={}&role=phone", p.room)).await.unwrap();
        Phone { ws, key: derive_key(&p.secret), seq: 0 }
    }

    async fn send_raw(&mut self, mut v: Value, id: Option<&str>, ts_offset_ms: i64) {
        self.seq += 1;
        v["id"] = json!(id.map(String::from).unwrap_or_else(|| format!("m{}-{}", self.seq, rand_tag())));
        v["ts"] = json!(now_ms() + ts_offset_ms);
        let frame = seal(&self.key, AAD_PHONE_TO_MAC, v.to_string().as_bytes());
        self.ws.send(Message::Text(frame.into())).await.unwrap();
    }

    async fn send(&mut self, v: Value) {
        self.send_raw(v, None, 0).await;
    }

    /// Next message from the Mac, decrypted; relay notes are skipped.
    async fn next(&mut self) -> Value {
        self.next_within(Duration::from_secs(10)).await.expect("timed out waiting for the Mac")
    }

    async fn next_within(&mut self, d: Duration) -> Option<Value> {
        let deadline = tokio::time::Instant::now() + d;
        loop {
            let m = tokio::time::timeout_at(deadline, self.ws.next()).await.ok()??.ok()?;
            if let Message::Text(t) = m {
                if t.starts_with('{') {
                    continue;
                }
                let plain = open(&self.key, AAD_MAC_TO_PHONE, &t).expect("Mac frames decrypt with the pairing key");
                return Some(serde_json::from_slice(&plain).unwrap());
            }
        }
    }

    async fn next_of_type(&mut self, ty: &str) -> Value {
        loop {
            let v = self.next().await;
            if v["type"] == ty {
                return v;
            }
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}
fn rand_tag() -> u32 {
    (now_ms() as u32).wrapping_mul(2654435761)
}

async fn setup(confirm_seconds: u32) -> (Arc<Runtime>, std::net::SocketAddr, Pairing, RemoteLink, mm_remote::LocalRelay) {
    let rt = Runtime::open_in_memory().unwrap();
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "demo".into();
    s.mouse_speed = "instant".into();
    s.confirm_seconds = confirm_seconds;
    rt.save_settings(&s).unwrap();
    let relay = serve_on(([127, 0, 0, 1], 0).into()).await.unwrap();
    let pairing = MemoryStore::default().load_or_create().unwrap();
    let link = RemoteLink::start(rt.clone(), &format!("http://{}", relay.addr), pairing.clone());
    for _ in 0..100 {
        if link.status.connected() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(link.status.connected(), "Mac link must connect to the relay");
    (rt, relay.addr, pairing, link, relay)
}

#[tokio::test(flavor = "multi_thread")]
async fn encrypted_round_trip_hello_run_and_events() {
    let (rt, addr, pairing, link, _relay) = setup(1).await;
    let mut phone = Phone::join(addr, &pairing).await;

    phone.send(json!({"type": "hello"})).await;
    let st = phone.next_of_type("state").await;
    assert_eq!(st["running"], false);
    assert_eq!(st["practice"], true);
    assert!(st["chats"].is_array());
    assert_eq!(link.status.phones(), 1);

    phone.send(json!({"type": "run", "task": "click New Message, then type hello"})).await;
    let started = phone.next_of_type("started").await;
    let chat_id = started["chat_id"].as_i64().unwrap();
    let mut types = Vec::new();
    loop {
        let v = phone.next().await;
        let t = v["type"].as_str().unwrap().to_string();
        types.push(t.clone());
        if t == "finished" {
            assert_eq!(v["status"], "done");
            break;
        }
    }
    assert!(types.contains(&"run_started".to_string()), "{types:?}");
    assert!(types.contains(&"step".to_string()), "{types:?}");
    // Chatty events never reach the phone.
    for bad in ["cursor", "highlight", "screen", "text"] {
        assert!(!types.contains(&bad.to_string()), "{bad} must not be forwarded: {types:?}");
    }
    assert_eq!(rt.store.messages(chat_id).unwrap().len(), 2);
    assert!(rt.practice_log().iter().any(|l| l == "type hello"));

    phone.send(json!({"type": "chats"})).await;
    let chats = phone.next_of_type("chats").await;
    assert_eq!(chats["chats"][0]["id"], chat_id);
    phone.send(json!({"type": "messages", "chat_id": chat_id})).await;
    let msgs = phone.next_of_type("messages").await;
    assert_eq!(msgs["messages"].as_array().unwrap().len(), 2);
    assert_eq!(msgs["messages"][0]["role"], "user");
}

#[tokio::test(flavor = "multi_thread")]
async fn confirm_can_be_cancelled_from_the_phone() {
    let (rt, addr, pairing, _link, _relay) = setup(30).await;
    let mut phone = Phone::join(addr, &pairing).await;
    phone.send(json!({"type": "run", "task": "click New Message, then click Send"})).await;
    let c = phone.next_of_type("confirm").await;
    assert!(c["reason"].is_string());
    phone.send(json!({"type": "control", "c": {"type": "cancel", "id": c["id"]}})).await;
    let r = phone.next_of_type("confirm_resolved").await;
    assert_eq!(r["approved"], false);
    phone.next_of_type("finished").await;
    assert!(!rt.practice_log().iter().any(|l| l == "press Send"), "{:?}", rt.practice_log());
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_second_run_stale_messages_and_replays() {
    let (rt, addr, pairing, _link, _relay) = setup(30).await;
    let mut phone = Phone::join(addr, &pairing).await;
    phone.send(json!({"type": "run", "task": "click New Message, then click Send"})).await;
    let c = phone.next_of_type("confirm").await;
    assert!(rt.is_running());

    // Busy: a second task is refused while the first waits at the confirm.
    phone.send(json!({"type": "run", "task": "open safari"})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "busy");

    // A late phone joining mid-run catches up with the events so far.
    let mut late = Phone::join(addr, &pairing).await;
    late.send(json!({"type": "hello"})).await;
    let st = late.next_of_type("state").await;
    assert_eq!(st["running"], true);
    assert_eq!(late.next_of_type("run_started").await["task"], "click New Message, then click Send");
    assert_eq!(late.next_of_type("confirm").await["id"], c["id"]);

    // Old timestamps are refused (replay protection).
    phone.send_raw(json!({"type": "hello"}), None, -10 * 60 * 1000).await;
    assert_eq!(phone.next_of_type("error").await["code"], "clock");
    // The same message id is only ever acted on once.
    phone.send_raw(json!({"type": "chats"}), Some("same-id"), 0).await;
    phone.next_of_type("chats").await;
    phone.send_raw(json!({"type": "chats"}), Some("same-id"), 0).await;
    assert!(phone.next_within(Duration::from_millis(600)).await.is_none(), "replayed frame must be ignored");

    phone.send(json!({"type": "control", "c": {"type": "stop"}})).await;
    phone.next_of_type("finished").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn relay_only_sees_ciphertext_and_wrong_keys_get_nothing() {
    let (_rt, addr, pairing, _link, _relay) = setup(1).await;
    // A spy that knows the room (it is in the URL) but not the secret.
    let spy_pairing = Pairing { room: pairing.room.clone(), secret: [9; 32] };
    let mut spy = Phone::join(addr, &spy_pairing).await;
    spy.send(json!({"type": "run", "task": "open safari"})).await;
    assert!(spy.next_within(Duration::from_millis(800)).await.is_none(), "Mac must ignore frames it cannot decrypt");

    // What the spy sees of a real phone's traffic cannot be decrypted with its key.
    let mut real = Phone::join(addr, &pairing).await;
    real.send(json!({"type": "hello"})).await;
    real.next_of_type("state").await;
    let mut raw_frames = 0;
    while let Ok(Some(Ok(Message::Text(t)))) = tokio::time::timeout(Duration::from_millis(500), spy.ws.next()).await {
        if t.starts_with('{') {
            continue;
        }
        raw_frames += 1;
        assert!(!t.contains("state") && !t.contains("chats"), "plaintext leaked");
        assert!(open(&spy.key, AAD_MAC_TO_PHONE, &t).is_err());
    }
    assert!(raw_frames >= 1, "the spy should have seen the Mac's (encrypted) reply");
}
