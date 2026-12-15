//! A fake phone talks to the real relay and the real Mac link (practice
//! desktop, offline demo brain). Everything on the wire is encrypted.

use futures_util::{SinkExt, StreamExt};
use mm_core::Runtime;
use mm_remote::crypto::{AAD_MAC_TO_PHONE, AAD_PHONE_TO_MAC, derive_key, join_proof, open, seal};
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
    psid: String,
    seq: u64,
    /// The Mac session id, learnt from `state` (like the real phone).
    msid: Option<String>,
    last_mseq: u64,
    /// Every decrypted Mac frame this phone saw on the wire, including ones addressed to others.
    wire: Vec<Value>,
}

async fn open_ws(addr: std::net::SocketAddr, p: &Pairing, role: &str, proof_secret: &[u8; 32]) -> Result<Ws, String> {
    let (mut ws, _) = connect_async(format!("ws://{addr}/ws")).await.map_err(|e| e.to_string())?;
    let j = json!({"relay": "join", "room": p.room, "role": role, "proof": join_proof(proof_secret, &p.room, role)});
    ws.send(Message::Text(j.to_string().into())).await.unwrap();
    // The relay either lets us in (a presence note) or says why not.
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                return if v["relay"] == "denied" { Err(v["reason"].as_str().unwrap().to_string()) } else { Ok(ws) };
            }
            Ok(Some(Ok(_))) => continue,
            _ => return Err("closed".into()),
        }
    }
}

impl Phone {
    async fn join(addr: std::net::SocketAddr, p: &Pairing) -> Phone {
        Phone::join_as(addr, p, &p.secret, &p.secret).await.expect("the relay admits a phone with the right proof")
    }

    /// `proof_secret` signs the relay join proof, `key_secret` encrypts the messages.
    async fn join_as(addr: std::net::SocketAddr, p: &Pairing, proof_secret: &[u8; 32], key_secret: &[u8; 32]) -> Result<Phone, String> {
        let ws = open_ws(addr, p, "phone", proof_secret).await?;
        Ok(Phone { ws, key: derive_key(key_secret), psid: format!("phone{}{}", rand_tag(), rand_tag()), seq: 0, msid: None, last_mseq: 0, wire: Vec::new() })
    }

    /// A message with every field set; `tweak` can break any of them.
    fn build(&mut self, mut v: Value, id: Option<&str>, ts_offset_ms: i64) -> Value {
        self.seq += 1;
        v["id"] = json!(id.map(String::from).unwrap_or_else(|| format!("m{}-{}", self.seq, rand_tag())));
        v["ts"] = json!(now_ms() + ts_offset_ms);
        v["psid"] = json!(self.psid);
        v["seq"] = json!(self.seq);
        if v["type"] != "hello"
            && let Some(m) = &self.msid
        {
            v["msid"] = json!(m);
        }
        v
    }

    async fn send_value(&mut self, v: Value) {
        let frame = seal(&self.key, AAD_PHONE_TO_MAC, v.to_string().as_bytes());
        self.ws.send(Message::Text(frame.into())).await.unwrap();
    }

    async fn send_raw(&mut self, v: Value, id: Option<&str>, ts_offset_ms: i64) {
        let m = self.build(v, id, ts_offset_ms);
        self.send_value(m).await;
    }

    async fn send(&mut self, v: Value) {
        self.send_raw(v, None, 0).await;
    }

    /// A control for the run in progress.
    async fn control(&mut self, run_id: i64, c: Value) {
        self.send(json!({"type": "control", "run_id": run_id, "c": c})).await;
    }

    /// Next message for this phone from the Mac, decrypted; relay notes and frames addressed to
    /// other phones are skipped, and the Mac's counter must only ever go up.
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
                let v: Value = serde_json::from_slice(&plain).unwrap();
                self.wire.push(v.clone());
                if let Some(to) = v["to"].as_str()
                    && to != self.psid
                {
                    continue;
                }
                assert!(v["ts"].as_i64().is_some() && v["msid"].is_string(), "every Mac frame is stamped: {v}");
                if v["type"] == "state" {
                    self.msid = v["msid"].as_str().map(String::from);
                    self.last_mseq = v["mseq"].as_u64().unwrap();
                } else {
                    assert_eq!(v["msid"].as_str(), self.msid.as_deref());
                    assert!(v["mseq"].as_u64().unwrap() > self.last_mseq, "Mac counter must increase: {v}");
                    self.last_mseq = v["mseq"].as_u64().unwrap();
                }
                return Some(v);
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

    /// hello, and wait for the state that carries the Mac session id.
    async fn hello(&mut self) -> Value {
        self.send(json!({"type": "hello"})).await;
        self.next_of_type("state").await
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}
fn rand_tag() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(1);
    (now_ms() as u32).wrapping_mul(2654435761).wrapping_add(N.fetch_add(7919, Ordering::Relaxed))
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

    let st = phone.hello().await;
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
    phone.hello().await;
    phone.send(json!({"type": "run", "task": "click New Message, then click Send"})).await;
    let started = phone.next_of_type("run_started").await;
    let run_id = started["run_id"].as_i64().unwrap();
    let c = phone.next_of_type("confirm").await;
    assert!(c["reason"].is_string());
    phone.control(run_id, json!({"type": "cancel", "id": c["id"]})).await;
    let r = phone.next_of_type("confirm_resolved").await;
    assert_eq!(r["approved"], false);
    phone.next_of_type("finished").await;
    assert!(!rt.practice_log().iter().any(|l| l == "press Send"), "{:?}", rt.practice_log());
}

#[tokio::test(flavor = "multi_thread")]
async fn controls_are_bound_to_the_run_they_were_issued_for() {
    let (rt, addr, pairing, _link, _relay) = setup(30).await;
    let mut phone = Phone::join(addr, &pairing).await;
    phone.hello().await;
    phone.send(json!({"type": "run", "task": "click New Message, then click Send"})).await;
    let run_id = phone.next_of_type("run_started").await["run_id"].as_i64().unwrap();
    let c = phone.next_of_type("confirm").await;

    // Wrong run id, no run id: refused, and the run keeps waiting at the confirm.
    phone.control(run_id + 1, json!({"type": "approve", "id": c["id"]})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "stale_run");
    phone.send(json!({"type": "control", "c": {"type": "stop"}})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "stale_run");
    phone.control(run_id - 1, json!({"type": "stop"})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "stale_run");
    assert!(rt.is_running(), "a control for another run must not touch this one");
    assert!(!rt.practice_log().iter().any(|l| l == "press Send"));

    // The right run id works.
    phone.control(run_id, json!({"type": "stop"})).await;
    phone.next_of_type("finished").await;

    // The run is over: a late control for it is refused instead of landing on the next run.
    phone.control(run_id, json!({"type": "approve", "id": c["id"]})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "stale_run");
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_second_run_stale_messages_and_replays() {
    let (rt, addr, pairing, _link, _relay) = setup(30).await;
    let mut phone = Phone::join(addr, &pairing).await;
    phone.hello().await;
    phone.send(json!({"type": "run", "task": "click New Message, then click Send"})).await;
    let run_id = phone.next_of_type("run_started").await["run_id"].as_i64().unwrap();
    let c = phone.next_of_type("confirm").await;
    assert!(rt.is_running());

    // Busy: a second task is refused while the first waits at the confirm.
    phone.send(json!({"type": "run", "task": "open safari"})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "busy");

    // A late phone joining mid-run catches up, and only that phone gets the catch-up.
    let mut late = Phone::join(addr, &pairing).await;
    let st = late.hello().await;
    assert_eq!(st["running"], true);
    assert_eq!(late.next_of_type("run_started").await["task"], "click New Message, then click Send");
    assert_eq!(late.next_of_type("confirm").await["id"], c["id"]);
    let _ = phone.next_within(Duration::from_millis(300)).await;
    let for_late = phone.wire.iter().filter(|v| v["to"].as_str() == Some(late.psid.as_str())).count();
    assert!(for_late >= 2, "the first phone's socket carries the late phone's snapshot, but addressed to it only ({for_late})");
    assert!(phone.wire.iter().filter(|v| v["to"].as_str() == Some(late.psid.as_str())).all(|v| v["type"] != "error"));

    // Old timestamps are refused (replay protection); extreme ones do not crash anything.
    phone.send_raw(json!({"type": "hello"}), None, -10 * 60 * 1000).await;
    assert_eq!(phone.next_of_type("error").await["code"], "clock");
    phone.send_value(json!({"type": "hello", "id": "x1", "psid": phone.psid, "seq": 90, "ts": i64::MIN})).await;
    phone.send_value(json!({"type": "hello", "id": "x2", "psid": phone.psid, "seq": 91, "ts": i64::MAX})).await;
    assert_eq!(phone.next_of_type("error").await["code"], "clock");
    assert_eq!(phone.next_of_type("error").await["code"], "clock");
    phone.send(json!({"type": "hello"})).await;
    phone.next_of_type("state").await;

    // The same message id is only ever acted on once, even many messages later.
    phone.send_raw(json!({"type": "chats"}), Some("same-id"), 0).await;
    phone.next_of_type("chats").await;
    for _ in 0..40 {
        // (the unit tests cover far more ids than the old 1,024-entry cache; the relay limits us to 60 a second)
        phone.send_raw(json!({"type": "nothing"}), None, 0).await;
    }
    phone.send_raw(json!({"type": "chats"}), Some("same-id"), 0).await;
    assert!(phone.next_within(Duration::from_millis(800)).await.is_none(), "replayed id must be ignored");

    // A captured frame replayed byte for byte is ignored too (same id, and a used sequence number).
    let chats = phone.build(json!({"type": "chats"}), None, 0);
    let raw = seal(&phone.key, AAD_PHONE_TO_MAC, chats.to_string().as_bytes());
    phone.ws.send(Message::Text(raw.clone().into())).await.unwrap();
    phone.next_of_type("chats").await;
    phone.ws.send(Message::Text(raw.into())).await.unwrap();
    assert!(phone.next_within(Duration::from_millis(600)).await.is_none(), "replayed frame must be ignored");

    // A fresh id with a sequence number that does not go up is ignored (reordered or replayed).
    let low = json!({"type": "chats", "id": "fresh-id-1", "ts": now_ms(), "psid": phone.psid, "seq": 3, "msid": phone.msid});
    phone.send_value(low).await;
    assert!(phone.next_within(Duration::from_millis(600)).await.is_none(), "non-increasing seq must be ignored");

    // A command for another Mac session (e.g. captured before a restart) does nothing.
    let old = json!({"type": "run", "task": "open safari", "id": "old-session", "ts": now_ms(), "psid": phone.psid, "seq": phone.seq + 1, "msid": "deadbeef"});
    phone.seq += 1;
    phone.send_value(old).await;
    assert_eq!(phone.next_of_type("error").await["code"], "stale_session");
    phone.next_of_type("state").await;
    assert!(rt.is_running() && rt.active_run().unwrap().0 == run_id, "still the original run");

    phone.control(run_id, json!({"type": "stop"})).await;
    phone.next_of_type("finished").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_phone_that_proves_the_secret_gets_in() {
    let (_rt, addr, pairing, _link, _relay) = setup(1).await;
    // A spy that knows the room (say, from a log) but not the secret is turned away at the door.
    assert_eq!(Phone::join_as(addr, &pairing, &[9; 32], &[9; 32]).await.err().unwrap(), "proof");
    // The Mac's proof does not open the phone door either.
    assert_eq!(open_ws(addr, &pairing, "phone", &[1; 32]).await.err().unwrap(), "proof");

    // A phone with the right proof but the wrong message key is ignored by the Mac.
    let mut odd = Phone::join_as(addr, &pairing, &pairing.secret, &[9; 32]).await.unwrap();
    odd.send(json!({"type": "run", "task": "open safari"})).await;
    assert!(odd.next_within(Duration::from_millis(800)).await.is_none(), "Mac must ignore frames it cannot decrypt");

    // And its raw view of a real phone's traffic is ciphertext.
    let mut real = Phone::join(addr, &pairing).await;
    real.hello().await;
    let mut raw_frames = 0;
    while let Ok(Some(Ok(Message::Text(t)))) = tokio::time::timeout(Duration::from_millis(500), odd.ws.next()).await {
        if t.starts_with('{') {
            continue;
        }
        raw_frames += 1;
        assert!(!t.contains("state") && !t.contains("chats"), "plaintext leaked");
        assert!(open(&odd.key, AAD_MAC_TO_PHONE, &t).is_err());
    }
    assert!(raw_frames >= 1, "the other phone should have seen the Mac's (encrypted) reply");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_mac_for_the_same_pairing_is_refused() {
    let (_rt, addr, pairing, link, _relay) = setup(1).await;
    // Another Marsmelo (or an attacker with the proofs) cannot become a second Mac.
    let rt2 = Runtime::open_in_memory().unwrap();
    let second = RemoteLink::start(rt2, &format!("http://{addr}"), pairing.clone());
    let mut err = None;
    for _ in 0..60 {
        if let Some(e) = second.status.error() {
            err = Some(e);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(err.unwrap().contains("already has a Mac"));
    assert!(!second.status.connected());
    // The first Mac is untouched.
    assert!(link.status.connected());
    let mut phone = Phone::join(addr, &pairing).await;
    assert_eq!(phone.hello().await["type"], "state");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mac_only_trusts_the_relay_for_presence() {
    // Phones cannot make the Mac think it has phones: the relay cuts off any client that tries.
    let (_rt, addr, pairing, link, _relay) = setup(1).await;
    let mut phone = Phone::join(addr, &pairing).await;
    phone.ws.send(Message::Text(r#"{"relay":"peers","mac":true,"phones":4}"#.into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(link.status.phones() <= 1, "spoofed presence must not count: {}", link.status.phones());
}
