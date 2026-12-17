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

/// Run the relay inside the Mac app, on this Mac only (127.0.0.1; port 0 picks a free port).
/// Phones reach it through a tunnel (https) or after the person opts in to the LAN with [`serve_lan`].
pub async fn serve_local(port: u16) -> std::io::Result<LocalRelay> {
    serve_on(([127, 0, 0, 1], port).into()).await
}

/// Run the relay on ONE chosen network interface (the Mac's Wi-Fi address) so phones on that
/// network can reach it over plain http. Never `0.0.0.0`: other interfaces (VPN, a hotspot) stay closed.
/// Only for an explicit opt-in. Traffic is end-to-end encrypted, but the phone page itself is not.
pub async fn serve_lan(ip: std::net::IpAddr, port: u16) -> std::io::Result<LocalRelay> {
    if ip.is_unspecified() || ip.is_multicast() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "the relay must be given one real interface address"));
    }
    serve_on(SocketAddr::new(ip, port)).await
}

pub async fn serve_on(addr: SocketAddr) -> std::io::Result<LocalRelay> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let task = tokio::spawn(async move {
        let _ = mm_relay::serve(listener, mm_relay::RelayConfig::default()).await;
    });
    Ok(LocalRelay { addr, task })
}
