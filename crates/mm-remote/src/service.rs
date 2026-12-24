//! Starts, stops and describes the phone link from the app's settings:
//! the optional embedded relay, the link to it, and the pairing QR code.

use crate::pairing::PairingStore;
use crate::{LocalRelay, RemoteLink, serve_lan, serve_local};
use mm_core::agent::Emit;
use mm_core::{Runtime, Settings};
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Serialize, Default, Clone)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub connected: bool,
    pub phones: usize,
    pub pairing_link: Option<String>,
    pub qr_svg: Option<String>,
    /// Something the person should know (Keychain refused, ...).
    pub note: Option<String>,
    /// Why the link is not working (port taken, relay refused us, relay unreachable).
    pub error: Option<String>,
    /// The phone is told to open a plain-http address that is not this Mac itself.
    pub insecure_http: bool,
    /// The relay only listens on this Mac, so a phone cannot open the link (no QR code is shown).
    pub local_only: bool,
}

// The pairing link carries the secret: keep it (and the QR code) out of logs and test output.
impl std::fmt::Debug for RemoteStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteStatus")
            .field("enabled", &self.enabled)
            .field("connected", &self.connected)
            .field("phones", &self.phones)
            .field("pairing_link", &self.pairing_link.as_ref().map(|_| "<redacted>"))
            .field("qr_svg", &self.qr_svg.as_ref().map(|_| "<svg>"))
            .field("note", &self.note)
            .field("error", &self.error)
            .field("insecure_http", &self.insecure_http)
            .field("local_only", &self.local_only)
            .finish()
    }
}

#[derive(Default)]
struct Inner {
    link: Option<RemoteLink>,
    local: Option<LocalRelay>,
    /// What the running pieces were started with: relay address, embedded, LAN opt-in.
    running_with: Option<(String, bool, bool)>,
    /// The Wi-Fi address the embedded relay listens on (LAN opt-in only).
    bound_lan: Option<String>,
    note: Option<String>,
    /// Set when the embedded relay could not start: we then connect to nothing.
    error: Option<String>,
    pairing: Option<crate::Pairing>,
}

pub struct RemoteService {
    rt: Arc<Runtime>,
    emit: Emit,
    store: Arc<dyn PairingStore>,
    inner: Mutex<Inner>,
    /// Latest settings handed to `submit` (revision, settings). Only the newest is ever applied.
    latest: tokio::sync::watch::Sender<(u64, Settings)>,
    revision: std::sync::atomic::AtomicU64,
}

const DEFAULT_PORT: u16 = 8787;

/// The LAN opt-in only means something for the default address (this Mac's own): a tunnel or
/// other https address is reached by the tunnel program on this Mac, which needs loopback.
fn lan_wanted(s: &Settings) -> bool {
    s.relay_embedded && s.relay_lan && is_loopback(&s.relay_url.trim().to_ascii_lowercase())
}

/// Plain http/ws to an address that is not this Mac itself: anyone on the path can alter the phone page.
pub fn is_insecure_http(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    let plain = u.starts_with("http://") || u.starts_with("ws://") || !u.contains("://");
    plain && !is_loopback(&u)
}

fn is_loopback(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let name = if host.starts_with('[') { host.split_inclusive(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    matches!(name, "127.0.0.1" | "localhost" | "[::1]")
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

/// The LAN opt-in listens on one address; if the Wi-Fi address changed since, it has to move.
pub fn lan_address_changed(bound: Option<&str>, now: Option<&str>) -> bool {
    bound.is_some() && bound != now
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
        let (latest, _) = tokio::sync::watch::channel((0, Settings::default()));
        RemoteService { rt, emit, store, inner: Mutex::new(Inner::default()), latest, revision: Default::default() }
    }

    /// Hand over new settings. They are applied by `run_worker`, one at a time and
    /// newest first: an older snapshot can never be applied after a newer one.
    pub fn submit(&self, s: &Settings) {
        let rev = self.revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.latest.send_replace((rev, s.clone()));
    }

    /// The single task that applies settings (and retries a link that failed to start).
    /// Spawn it once; it ends when the service is dropped.
    pub async fn run_worker(self: Arc<Self>) {
        let mut rx = self.latest.subscribe();
        let mut retry = tokio::time::interval(std::time::Duration::from_secs(15));
        retry.tick().await;
        loop {
            tokio::select! {
                changed = rx.changed() => {
                    if changed.is_err() { return; }
                    let (_, s) = rx.borrow_and_update().clone();
                    self.apply(&s).await;
                }
                _ = retry.tick() => {
                    let s = rx.borrow().1.clone();
                    self.retry_failed(&s).await;
                }
            }
        }
    }

    /// If the embedded relay failed to start (port taken), try again.
    async fn retry_failed(&self, s: &Settings) {
        let mut g = self.inner.lock().await;
        let moved = g.local.is_some() && lan_address_changed(g.bound_lan.as_deref(), lan_ip().as_deref());
        if (g.error.is_some() || moved) && g.running_with.is_some() && s.remote_enabled {
            g.running_with = None;
            self.apply_locked(&mut g, s).await;
        }
    }

    /// Make the running pieces match the settings (start, stop or restart).
    pub async fn apply(&self, s: &Settings) {
        let mut g = self.inner.lock().await;
        self.apply_locked(&mut g, s).await;
    }

    async fn apply_locked(&self, g: &mut Inner, s: &Settings) {
        let want = s.remote_enabled.then(|| (s.relay_url.clone(), s.relay_embedded, lan_wanted(s)));
        if g.running_with == want {
            return;
        }
        g.link = None;
        g.local = None;
        g.note = None;
        g.error = None;
        g.pairing = None;
        g.bound_lan = None;
        g.running_with = want.clone();
        let Some((relay_url, embedded, lan)) = want else { return };

        let pairing = match self.store.load_or_create() {
            Ok(p) => {
                g.pairing = Some(p.clone());
                p
            }
            Err(e) => {
                g.error = Some(format!("{e:#}"));
                return;
            }
        };
        let mac_url = if embedded {
            let port = if is_loopback(&relay_url) { url_port(&relay_url).unwrap_or(DEFAULT_PORT) } else { DEFAULT_PORT };
            // This Mac only, unless the person opted in to the LAN: then ONE interface, never 0.0.0.0.
            let started = if lan {
                match lan_ip().and_then(|ip| ip.parse::<std::net::IpAddr>().ok()) {
                    Some(ip) => serve_lan(ip, port).await.map(|l| (l, ip.to_string())),
                    None => {
                        g.error = Some("No Wi-Fi address found, so phones on your Wi-Fi cannot connect. Join a network, or turn off \"Let phones on my Wi-Fi connect\".".into());
                        return;
                    }
                }
            } else {
                serve_local(port).await.map(|l| (l, "127.0.0.1".to_string()))
            };
            match started {
                Ok((l, host)) => {
                    let bound = l.addr.port();
                    g.local = Some(l);
                    if lan {
                        g.bound_lan = Some(host.clone());
                    }
                    // The Mac talks to its own relay directly, even when phones come in through a tunnel.
                    format!("http://{host}:{bound}")
                }
                Err(e) => {
                    // Fail closed: never connect to whatever else may be listening there.
                    g.error = Some(format!(
                        "Port {port} is not available ({e}), so the phone link is off. Close whatever uses it, or change the port in the Relay address."
                    ));
                    return;
                }
            }
        } else {
            relay_url.clone()
        };
        g.link = Some(RemoteLink::start_with(self.rt.clone(), &mac_url, pairing, self.emit.clone()));
    }

    /// Read-only: describes what is running for these settings. It never starts or stops anything.
    pub async fn status(&self, s: &Settings) -> RemoteStatus {
        let g = self.inner.lock().await;
        let mut st = RemoteStatus { enabled: s.remote_enabled, note: g.note.clone(), error: g.error.clone(), ..Default::default() };
        if !s.remote_enabled {
            return st;
        }
        if let Some(l) = &g.link {
            st.connected = l.status.connected();
            st.phones = l.status.phones();
            if st.error.is_none() && !st.connected {
                st.error = l.status.error();
            }
        }
        if let Some(p) = &g.pairing
            && g.error.is_none()
        {
            // Only the LAN opt-in puts this Mac's Wi-Fi address into the link.
            let lan = if lan_wanted(s) { lan_ip() } else { None };
            let phone_url = phone_facing_url(&s.relay_url, lan.as_deref());
            st.insecure_http = is_insecure_http(&phone_url);
            st.local_only = s.relay_embedded && is_loopback(&phone_url);
            let link = p.link(&phone_url);
            // A code that points at 127.0.0.1 is useless on a phone: show none, the link still works on this Mac.
            st.qr_svg = if st.local_only { None } else { qr_svg(&link) };
            st.pairing_link = Some(link);
        }
        st
    }

    /// New room and secret: every phone paired so far is cut off. The swap happens under the
    /// service lock, so nothing can connect with the old pairing in between.
    pub async fn reset_pairing(&self, s: &Settings) -> anyhow::Result<()> {
        let mut g = self.inner.lock().await;
        self.store.reset()?;
        g.link = None;
        g.running_with = None;
        let (rev, latest) = self.latest.borrow().clone();
        let s = if rev > 0 { latest } else { s.clone() };
        self.apply_locked(&mut g, &s).await;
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
        assert!(is_loopback("http://[::1]:8787/x") && !is_loopback("http://localhost.example.com:8787"));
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
        // Default: the relay is on this Mac only, so the link is for this Mac and there is no QR for a phone.
        assert!(st.local_only && st.qr_svg.is_none() && first.starts_with("http://127.0.0.1:"), "{st:?}");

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
    fn plain_http_is_flagged_unless_it_is_this_mac() {
        assert!(is_insecure_http("http://192.168.1.20:8787"));
        assert!(is_insecure_http("http://my-mac.local:8787/x"));
        assert!(is_insecure_http("my-mac.local:8787"));
        assert!(is_insecure_http("ws://10.0.0.5"));
        assert!(!is_insecure_http("https://x.trycloudflare.com"));
        assert!(!is_insecure_http("https://my-mac.tail1234.ts.net"));
        assert!(!is_insecure_http("http://127.0.0.1:8787"));
        assert!(!is_insecure_http("http://localhost:8787"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_taken_port_fails_closed() {
        use crate::MemoryStore;
        // Something else owns the port (and would happily answer as a "relay").
        let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = squatter.local_addr().unwrap().port();
        let rt = Runtime::open_in_memory().unwrap();
        let svc = RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default()));
        let mut s = rt.settings();
        s.remote_enabled = true;
        s.relay_url = format!("http://127.0.0.1:{port}");
        svc.apply(&s).await;
        let st = svc.status(&s).await;
        assert!(st.error.as_deref().unwrap_or("").contains("not available"), "{st:?}");
        assert!(!st.connected && st.pairing_link.is_none() && st.qr_svg.is_none(), "no link and no code: {st:?}");
        assert!(svc.inner.lock().await.link.is_none(), "must not connect to a foreign service");
        // The pairing link never shows up in Debug output.
        assert!(!format!("{:?}", RemoteStatus { pairing_link: Some("http://x/#r=SECRET&k=SECRET".into()), ..Default::default() }).contains("SECRET"));
        drop(squatter);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_worker_applies_only_the_newest_settings() {
        use crate::MemoryStore;
        let rt = Runtime::open_in_memory().unwrap();
        let svc = Arc::new(RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default())));
        let worker = tokio::spawn(svc.clone().run_worker());
        let mut on = rt.settings();
        on.remote_enabled = true;
        on.relay_url = "http://127.0.0.1:0".into();
        let mut off = on.clone();
        off.remote_enabled = false;
        // Rapid enable/disable/enable/disable: the end state must be the last one submitted.
        for _ in 0..5 {
            svc.submit(&on);
            svc.submit(&off);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let st = svc.status(&off).await;
        assert!(!st.enabled && !st.connected && st.pairing_link.is_none());
        assert!(svc.inner.lock().await.link.is_none() && svc.inner.lock().await.local.is_none());
        // And status never starts anything by itself.
        let _ = svc.status(&on).await;
        assert!(svc.inner.lock().await.link.is_none());
        worker.abort();
    }

    async fn wait_connected(svc: &RemoteService, s: &Settings) -> RemoteStatus {
        let mut st = svc.status(s).await;
        for _ in 0..60 {
            if st.connected || st.error.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            st = svc.status(s).await;
        }
        st
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn by_default_the_relay_listens_on_loopback_only() {
        use crate::MemoryStore;
        let rt = Runtime::open_in_memory().unwrap();
        let svc = RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default()));
        let mut s = rt.settings();
        assert!(!s.relay_lan, "LAN is opt-in");
        s.remote_enabled = true;
        s.relay_url = "http://127.0.0.1:0".into();
        svc.apply(&s).await;
        let st = wait_connected(&svc, &s).await;
        assert!(st.connected && st.local_only && !st.insecure_http, "{st:?}");
        let addr = svc.inner.lock().await.local.as_ref().unwrap().addr;
        assert!(addr.ip().is_loopback(), "bound to {addr}");
        // Not reachable through the Mac's Wi-Fi address (when this machine has one).
        if let Some(ip) = lan_ip() {
            let wifi = std::net::SocketAddr::new(ip.parse().unwrap(), addr.port());
            assert!(
                tokio::time::timeout(std::time::Duration::from_secs(2), tokio::net::TcpStream::connect(wifi)).await.is_ok_and(|r| r.is_err()),
                "the relay answered on {wifi}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_lan_opt_in_uses_one_interface_and_shows_the_qr() {
        use crate::MemoryStore;
        let rt = Runtime::open_in_memory().unwrap();
        let svc = RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default()));
        let mut s = rt.settings();
        s.remote_enabled = true;
        s.relay_lan = true;
        s.relay_url = "http://127.0.0.1:0".into();
        svc.apply(&s).await;
        let st = wait_connected(&svc, &s).await;
        match lan_ip() {
            Some(ip) => {
                assert!(st.connected && !st.local_only && st.insecure_http && st.qr_svg.is_some(), "{st:?}");
                assert!(st.pairing_link.unwrap().starts_with(&format!("http://{ip}:")));
                let addr = svc.inner.lock().await.local.as_ref().unwrap().addr;
                assert_eq!(addr.ip().to_string(), ip, "one interface, not 0.0.0.0");
                assert!(!addr.ip().is_unspecified());
            }
            None => assert!(st.error.as_deref().unwrap_or("").contains("No Wi-Fi address"), "{st:?}"),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lan_opt_in_is_ignored_for_a_tunnel_address() {
        use crate::MemoryStore;
        let rt = Runtime::open_in_memory().unwrap();
        let svc = RemoteService::new(rt.clone(), Arc::new(|_| {}), Arc::new(MemoryStore::default()));
        let mut s = rt.settings();
        s.remote_enabled = true;
        s.relay_lan = true;
        s.relay_url = "https://x.trycloudflare.com".into();
        assert!(!lan_wanted(&s));
        // (Not started here: it would try to bind 8787. The decision is what matters.)
        s.relay_url = "http://localhost:9000".into();
        assert!(lan_wanted(&s));
        s.relay_embedded = false;
        assert!(!lan_wanted(&s));
        let _ = svc;
    }

    #[test]
    fn the_wifi_address_moving_restarts_the_lan_relay() {
        assert!(!lan_address_changed(None, Some("192.168.1.2")), "loopback relay never moves");
        assert!(!lan_address_changed(Some("192.168.1.2"), Some("192.168.1.2")));
        assert!(lan_address_changed(Some("192.168.1.2"), Some("10.0.0.7")));
        assert!(lan_address_changed(Some("192.168.1.2"), None));
    }

    #[tokio::test]
    async fn serve_lan_refuses_a_wildcard_address() {
        assert!(crate::serve_lan("0.0.0.0".parse().unwrap(), 0).await.is_err());
        assert!(crate::serve_lan("::".parse().unwrap(), 0).await.is_err());
        assert!(crate::serve_local(0).await.unwrap().addr.ip().is_loopback());
    }

    #[test]
    fn qr_is_an_svg() {
        let s = qr_svg("http://192.168.1.20:8787/#r=abc&k=def").unwrap();
        assert!(s.contains("<svg"));
    }
}
