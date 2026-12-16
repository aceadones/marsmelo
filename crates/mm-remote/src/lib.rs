//! mm-remote: control Marsmelo from a phone.
//!
//! The Mac connects out to a relay (see mm-relay) and talks to phones through it,
//! end-to-end encrypted with a secret that only the Mac and the paired phones hold.

pub mod crypto;
pub mod link;
pub mod pairing;
pub mod service;

pub use link::{LinkStatus, RemoteLink};
pub use pairing::{KeychainStore, MemoryStore, Pairing, PairingStore};
pub use service::{RemoteService, RemoteStatus};

use std::net::SocketAddr;

/// A relay running inside this process. Dropping it stops it.
pub struct LocalRelay {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for LocalRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Run the relay inside the Mac app, on every interface so phones on the same
/// Wi-Fi can reach it (port 0 picks a free port). Traffic is end-to-end encrypted.
pub async fn serve_local(port: u16) -> std::io::Result<LocalRelay> {
    serve_on(([0, 0, 0, 0], port).into()).await
}

pub async fn serve_on(addr: SocketAddr) -> std::io::Result<LocalRelay> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let task = tokio::spawn(async move {
        let _ = mm_relay::serve(listener, mm_relay::RelayConfig::default()).await;
    });
    Ok(LocalRelay { addr, task })
}
