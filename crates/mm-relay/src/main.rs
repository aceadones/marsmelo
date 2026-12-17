//! `marsmelo-relay`: PORT (default 8787), BIND (default 127.0.0.1),
//! GOOGLE_CLIENT_ID + RELAY_SECRET (optional Google sign-in),
//! TRUST_PROXY (none, cloudflare or forwarded-for; default none: forwarding headers are ignored).

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8787);
    let bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1".into());
    let cfg = mm_relay::RelayConfig::from_env()?;
    let google = cfg.google_client_id.is_some();
    let listener = tokio::net::TcpListener::bind((bind.as_str(), port)).await?;
    eprintln!("marsmelo-relay listening on http://{}  (google sign-in: {})", listener.local_addr()?, if google { "on" } else { "off" });
    tokio::select! {
        r = mm_relay::serve(listener, cfg) => r?,
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}
