//! Starts, stops and describes the phone link from the app's settings:
//! the optional embedded relay, the link to it, and the pairing QR code.

use crate::pairing::PairingStore;
use crate::{LocalRelay, RemoteLink, serve_local};
use mm_core::agent::Emit;
use mm_core::{Runtime, Settings};
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Serialize, Debug, Default, Clone)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub connected: bool,
    pub phones: usize,
    pub pairing_link: Option<String>,
    pub qr_svg: Option<String>,
    /// Something the person should know (port busy, Keychain refused, ...).
    pub note: Option<String>,
}

#[derive(Default)]
struct Inner {
    link: Option<RemoteLink>,
    local: Option<LocalRelay>,
    /// What the running pieces were started with.
    running_with: Option<(String, bool)>,
    note: Option<String>,
    pairing: Option<crate::Pairing>,
}

pub struct RemoteService {
    rt: Arc<Runtime>,
    emit: Emit,
    store: Arc<dyn PairingStore>,
    inner: Mutex<Inner>,
}

const DEFAULT_PORT: u16 = 8787;

fn is_loopback(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]")
}

/// The port in a URL like http://host:8787/path, if any.
fn url_port(url: &str) -> Option<u16> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?']).next()?;
    host.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// A phone cannot reach 127.0.0.1: put this Mac's Wi-Fi address in its place.
pub fn phone_facing_url(relay_url: &str, lan_ip: Option<&str>) -> String {
    let u = relay_url.trim().trim_end_matches('/').to_string();
    match lan_ip {
        Some(ip) if is_loopback(&u) => {
            let (scheme, rest) = u.split_once("://").unwrap_or(("http", &u));
            let host_end = rest.find(['/', '?']).unwrap_or(rest.len());
            let (host, tail) = rest.split_at(host_end);
            let port = host.rsplit_once(':').map(|(_, p)| p).filter(|p| p.chars().all(|c| c.is_ascii_digit()));
            match port {
                Some(p) => format!("{scheme}://{ip}:{p}{tail}"),
                None => format!("{scheme}://{ip}{tail}"),
            }
        }
        _ => u,
    }
}

/// This Mac's address on the local network (no packets are sent).
pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

pub fn qr_svg(text: &str) -> Option<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    Some(
        code.render::<svg::Color>()
            .min_dimensions(224, 224)
            .quiet_zone(true)
            .dark_color(svg::Color("#121212"))
            .light_color(svg::Color("#ffffff"))
            .build(),
    )
}

impl RemoteService {
    pub fn new(rt: Arc<Runtime>, emit: Emit, store: Arc<dyn PairingStore>) -> RemoteService {
        RemoteService { rt, emit, store, inner: Mutex::new(Inner::default()) }
    }

    /// Make the running pieces match the settings (start, stop or restart).
    pub async fn apply(&self, s: &Settings) {
        let mut g = self.inner.lock().await;
        let want = s.remote_enabled.then(|| (s.relay_url.clone(), s.relay_embedded));
        if g.running_with == want {
            return;
        }
        g.link = None;
        g.local = None;
        g.note = None;
        g.pairing = None;
        g.running_with = want.clone();
        let Some((relay_url, embedded)) = want else { return };

        let pairing = match self.store.load_or_create() {
            Ok(p) => {
                g.pairing = Some(p.clone());
                p
            }
            Err(e) => {
                g.note = Some(format!("{e:#}"));
                return;
            }
        };
        let mac_url = if embedded {
            let mut port = if is_loopback(&relay_url) { url_port(&relay_url).unwrap_or(DEFAULT_PORT) } else { DEFAULT_PORT };
            match serve_local(port).await {
                Ok(l) => {
                    port = l.addr.port();
                    g.local = Some(l);
                }
                Err(e) => g.note = Some(format!("Could not start the relay on port {port} ({e}). If another relay is already there, Marsmelo will use it.")),
            }
            // The Mac always talks to its own relay directly, even when phones come in through a tunnel.
            format!("http://127.0.0.1:{port}")
        } else {
            relay_url.clone()
        };
        g.link = Some(RemoteLink::start_with(self.rt.clone(), &mac_url, pairing, self.emit.clone()));
    }

    pub async fn status(&self, s: &Settings) -> RemoteStatus {
        let g = self.inner.lock().await;
        let mut st = RemoteStatus { enabled: s.remote_enabled, note: g.note.clone(), ..Default::default() };
        if !s.remote_enabled {
            return st;
        }
        if let Some(l) = &g.link {
            st.connected = l.status.connected();
            st.phones = l.status.phones();
        }
        if let Some(p) = &g.pairing {
            let lan = if s.relay_embedded { lan_ip() } else { None };
            let link = p.link(&phone_facing_url(&s.relay_url, lan.as_deref()));
            st.qr_svg = qr_svg(&link);
            st.pairing_link = Some(link);
        }
        st
    }

    /// New room and secret: every phone paired so far is cut off.
    pub async fn reset_pairing(&self, s: &Settings) -> anyhow::Result<()> {
        self.store.reset()?;
        {
            let mut g = self.inner.lock().await;
            g.link = None;
            g.running_with = None;
        }
        self.apply(s).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_urls_get_the_lan_address() {
        assert_eq!(phone_facing_url("http://127.0.0.1:8787", Some("192.168.1.20")), "http://192.168.1.20:8787");
        assert_eq!(phone_facing_url("http://localhost:9000/", Some("10.0.0.5")), "http://10.0.0.5:9000");
        assert_eq!(phone_facing_url("http://127.0.0.1", Some("10.0.0.5")), "http://10.0.0.5");
        assert_eq!(phone_facing_url("https://x.trycloudflare.com/", Some("10.0.0.5")), "https://x.trycloudflare.com");
        assert_eq!(phone_facing_url("http://127.0.0.1:8787", None), "http://127.0.0.1:8787");
    }

    #[test]
    fn ports() {
        assert_eq!(url_port("http://127.0.0.1:9001/x"), Some(9001));
        assert_eq!(url_port("https://example.com"), None);
        assert!(is_loopback("http://localhost:1"));
        assert!(!is_loopback("http://192.168.1.2:1"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn service_follows_the_settings() {
        use crate::MemoryStore;
        let rt = Runtime::open_in_memory().unwrap();
        let svc = RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default()));
        let mut s = rt.settings();

        // Off by default: nothing runs, nothing is shown.
        let st = svc.status(&s).await;
        assert!(!st.enabled && !st.connected && st.pairing_link.is_none());

        // On with the embedded relay (port 0 = any free port): connects to itself.
        s.remote_enabled = true;
        s.relay_url = "http://127.0.0.1:0".into();
        svc.apply(&s).await;
        let mut st = svc.status(&s).await;
        for _ in 0..60 {
            if st.connected {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            st = svc.status(&s).await;
        }
        assert!(st.connected, "{st:?}");
        let first = st.pairing_link.clone().unwrap();
        assert!(first.contains("/#r=") && first.contains("&k="));
        assert!(st.qr_svg.unwrap().contains("<svg"));

        // A new pairing changes the link and reconnects.
        svc.reset_pairing(&s).await.unwrap();
        let mut st = svc.status(&s).await;
        for _ in 0..60 {
            if st.connected {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            st = svc.status(&s).await;
        }
        assert_ne!(st.pairing_link.unwrap(), first);
        assert!(st.connected);

        // Switching it off disconnects.
        s.remote_enabled = false;
        svc.apply(&s).await;
        let st = svc.status(&s).await;
        assert!(!st.enabled && !st.connected && st.pairing_link.is_none());
    }

    #[test]
    fn qr_is_an_svg() {
        let s = qr_svg("http://192.168.1.20:8787/#r=abc&k=def").unwrap();
        assert!(s.contains("<svg"));
    }
}
