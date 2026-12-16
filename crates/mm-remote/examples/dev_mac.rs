//! A stand-in "Mac" for trying the phone page without the app:
//!   cargo run -p mm-remote --example dev_mac [port]
//! Starts the relay, links an offline-demo practice runtime to it and prints
//! the pairing link. Try: "click New Message, then click Send".

use mm_remote::{MemoryStore, PairingStore, RemoteLink, serve_local};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(8787);
    let rt = mm_core::Runtime::open_in_memory()?;
    let mut s = rt.settings();
    s.practice = true;
    s.provider = "demo".into();
    s.mouse_speed = "slow".into();
    s.confirm_seconds = 8;
    rt.save_settings(&s)?;
    let _chat = rt.store.create_chat("Email Sam about Friday")?;
    let relay = serve_local(port).await?;
    let pairing = MemoryStore::default().load_or_create()?;
    let _link = RemoteLink::start(rt, &format!("http://127.0.0.1:{}", relay.addr.port()), pairing.clone());
    println!("{}", pairing.link(&format!("http://127.0.0.1:{}", relay.addr.port())));
    tokio::signal::ctrl_c().await?;
    Ok(())
}
