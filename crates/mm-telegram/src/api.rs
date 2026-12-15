//! The few Telegram Bot API calls Marsmelo needs. The base URL is a parameter so
//! tests can point it at a local mock server.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::time::Duration;

pub const DEFAULT_BASE: &str = "https://api.telegram.org";

#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}

// Never print the token.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).field("token", &"<redacted>").finish()
    }
}

impl Client {
    pub fn new(base: &str, token: &str) -> Client {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("http client");
        Client { base: base.trim_end_matches('/').to_string(), token: token.trim().to_string(), http }
    }

    async fn call(&self, method: &str, body: Value, timeout: Duration) -> Result<Value> {
        let url = format!("{}/bot{}/{}", self.base, self.token, method);
        // Errors must not carry the URL (it contains the token).
        let resp = self.http.post(url).json(&body).timeout(timeout).send().await.map_err(|e| anyhow!("Telegram request failed: {}", e.without_url()))?;
        let status = resp.status();
        let v: Value = resp.json().await.map_err(|_| anyhow!("Telegram answered with something unreadable (HTTP {status})"))?;
        if v["ok"].as_bool() != Some(true) {
            // Bounded and scrubbed: the description is shown in Settings.
            let d: String = v["description"].as_str().unwrap_or("unknown error").replace(&self.token, "<token>").chars().filter(|c| !c.is_control()).take(120).collect();
            bail!("Telegram said no: {d}");
        }
        Ok(v["result"].clone())
    }

    /// Long-poll for updates after `offset`.
    pub async fn get_updates(&self, offset: i64, poll_secs: u64) -> Result<Vec<Value>> {
        let r = self
            .call("getUpdates", json!({"offset": offset, "timeout": poll_secs, "allowed_updates": ["message", "callback_query"]}), Duration::from_secs(poll_secs + 15))
            .await?;
        Ok(r.as_array().cloned().unwrap_or_default())
    }

    pub async fn send_message(&self, chat_id: i64, text: &str, reply_markup: Option<Value>) -> Result<()> {
        let text: String = text.chars().take(3500).collect();
        let mut body = json!({"chat_id": chat_id, "text": text});
        if let Some(m) = reply_markup {
            body["reply_markup"] = m;
        }
        self.call("sendMessage", body, Duration::from_secs(20)).await.map(|_| ())
    }

    pub async fn answer_callback(&self, id: &str, text: &str) -> Result<()> {
        self.call("answerCallbackQuery", json!({"callback_query_id": id, "text": text}), Duration::from_secs(20)).await.map(|_| ())
    }

    /// Who the token belongs to (for a quick "token works" check).
    pub async fn get_me(&self) -> Result<Value> {
        self.call("getMe", json!({}), Duration::from_secs(15)).await
    }
}

const SERVICE: &str = "Marsmelo";
const ACCOUNT: &str = "telegram-bot-token";

/// The bot token lives only in the macOS Keychain.
pub fn keychain_token() -> Option<String> {
    security_framework::passwords::get_generic_password(SERVICE, ACCOUNT)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|t| !t.trim().is_empty())
}

pub fn set_keychain_token(token: Option<&str>) -> Result<()> {
    match token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            if !t.contains(':') || t.contains(char::is_whitespace) {
                bail!("That does not look like a bot token (it looks like 123456:ABC…). Copy it from @BotFather.");
            }
            security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, t.as_bytes()).map_err(|e| anyhow!("could not save the token in the Keychain: {e}"))
        }
        None => {
            let _ = security_framework::passwords::delete_generic_password(SERVICE, ACCOUNT);
            Ok(())
        }
    }
}
