//! A saved key goes only to the host it was saved for.
//!
//! The model key sits in the Keychain together with a note of which host it belongs to
//! (`key_host`: `openrouter.ai`, `api.deepseek.com`, `my.server.example`). Anything that sends the
//! key (the brain, Live, finding things on screen, the credit check, the "Connect a model" box,
//! `marsmelo connect --base-url`) asks [`Runtime::key_use`] first. A different host, including a
//! look-alike such as `openrouter.ai.evil.com`, gets no key until the person pastes it again or
//! confirms the new host by name.
//!
//! A key given in the environment (`OPENROUTER_API_KEY`, `MARSMELO_API_KEY`) is the person's choice
//! for this run and is not tied to a host.

use crate::{Runtime, Settings};
use anyhow::Result;
use mm_models::connect::{ProviderKind, host_of_url, kind_for_url};
use mm_store::SecretBackend;

const KEY_HOST_SETTING: &str = "key_host";

/// The Keychain as the connectors' secret store (service "Marsmelo").
pub struct KeychainSecrets;

impl SecretBackend for KeychainSecrets {
    fn get(&self, account: &str) -> Option<String> {
        mm_sys::secrets::get_string(crate::KEYCHAIN_SERVICE, account)
    }
    fn has(&self, account: &str) -> bool {
        mm_sys::secrets::exists(crate::KEYCHAIN_SERVICE, account)
    }
    fn set(&self, account: &str, value: &str) -> Result<()> {
        mm_sys::secrets::set(crate::KEYCHAIN_SERVICE, account, value.as_bytes())
    }
    fn delete(&self, account: &str) {
        mm_sys::secrets::delete(crate::KEYCHAIN_SERVICE, account)
    }
}

/// Secrets that live and die with this process. Every in-memory runtime (tests, examples) uses it, so
/// running the test suite never reads, asks for or overwrites the keys the person saved.
#[derive(Default)]
pub struct MemorySecrets(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl SecretBackend for MemorySecrets {
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap().get(account).cloned()
    }
    fn set(&self, account: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap().insert(account.into(), value.into());
        Ok(())
    }
    fn delete(&self, account: &str) {
        self.0.lock().unwrap().remove(account);
    }
}

/// The name a key is filed under for an address: one host per service, so `api.openrouter.ai` and
/// `openrouter.ai` count as the same place, and nothing else does.
pub fn key_host_for(url: &str) -> Option<String> {
    if kind_for_url(url) == ProviderKind::OpenRouter {
        return Some("openrouter.ai".into());
    }
    host_of_url(url)
}

/// Where the settings send the model key.
pub fn settings_key_host(s: &Settings) -> String {
    if s.provider == "openai-compatible" {
        key_host_for(&s.base_url).unwrap_or_default()
    } else {
        "openrouter.ai".into()
    }
}

/// What the saved key may be used for at one address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyUse {
    /// No key is saved.
    NoKey,
    /// The key (the host matches, or it came from the environment).
    Key(String),
    /// A key is saved, but for another host.
    OtherHost { saved: String, wanted: String },
    /// The address is plain `http://` somewhere other than this Mac: a key would travel in the clear.
    Insecure { host: String },
}

impl KeyUse {
    pub fn key(self) -> Option<String> {
        match self {
            KeyUse::Key(k) => Some(k),
            _ => None,
        }
    }

    /// One plain sentence for a person, when the key is for another host.
    pub fn explain(&self) -> Option<String> {
        match self {
            KeyUse::OtherHost { saved, wanted } => Some(format!(
                "The saved key belongs to {saved}, not {wanted}. Paste the key for {wanted} to use it there."
            )),
            KeyUse::Insecure { host } => Some(format!(
                "The address for {host} starts with http://, so the key was not sent. Use an https:// address."
            )),
            _ => None,
        }
    }

    /// True when the key may not be sent (another host, or no encryption).
    pub fn is_blocked(&self) -> bool {
        matches!(self, KeyUse::OtherHost { .. } | KeyUse::Insecure { .. })
    }
}

/// The rule, with no Keychain in it: a key saved for `saved_host` may go to `url` only when the hosts match.
pub fn decide(saved_host: Option<&str>, key: Option<String>, url: &str) -> KeyUse {
    let (Some(saved), Some(key)) = (saved_host, key) else { return KeyUse::NoKey };
    let wanted = key_host_for(url).unwrap_or_default();
    if url.trim().to_ascii_lowercase().starts_with("http://") && !crate::privacy::is_local_url(url) {
        return KeyUse::Insecure { host: wanted };
    }
    if !wanted.is_empty() && wanted == saved { KeyUse::Key(key) } else { KeyUse::OtherHost { saved: saved.to_string(), wanted } }
}

impl Runtime {
    /// The key in this runtime's secret store (the environment is checked by the callers).
    pub(crate) fn saved_key(&self) -> Option<String> {
        self.secrets.get(crate::KEYCHAIN_OPENROUTER).filter(|k| !k.trim().is_empty())
    }

    /// Is a key saved? Does not read it, so the Keychain never has to ask.
    pub(crate) fn has_saved_key(&self) -> bool {
        self.secrets.has(crate::KEYCHAIN_OPENROUTER)
    }

    /// The host the saved key belongs to. A key saved before hosts were recorded is filed under
    /// the host of the connection in use now, once, the first time it is looked at.
    pub fn key_host(&self) -> Option<String> {
        if !self.has_saved_key() {
            return None;
        }
        if let Some(h) = self.store.get_setting(KEY_HOST_SETTING).ok().flatten().filter(|h| !h.is_empty()) {
            return Some(h);
        }
        let h = settings_key_host(&self.settings());
        if h.is_empty() {
            return None;
        }
        let _ = self.store.set_setting(KEY_HOST_SETTING, &h);
        Some(h)
    }

    /// May the key be sent to `url` (or a bare host)? See [`KeyUse`].
    pub fn key_use(&self, url: &str) -> KeyUse {
        if let Some(k) = &self.env_key {
            return KeyUse::Key(k.clone());
        }
        decide(self.key_host().as_deref(), self.saved_key(), url)
    }

    /// The key for `url`, or None (no key, or one saved for another host).
    pub fn api_key_for(&self, url: &str) -> Option<String> {
        self.key_use(url).key()
    }

    /// The key for where the current settings send requests.
    pub fn api_key_for_settings(&self, s: &Settings) -> KeyUse {
        let target = if s.provider == "openai-compatible" { s.base_url.clone() } else { "openrouter.ai".to_string() };
        self.key_use(&target)
    }

    /// Save (or forget) the key for `base_url`'s host.
    pub fn set_api_key_for(&self, key: Option<&str>, base_url: &str) -> Result<()> {
        let key = key.map(str::trim).filter(|k| !k.is_empty());
        let host = key_host_for(base_url).unwrap_or_default();
        self.write_key(key, &host)
    }

    /// Move the saved key to a new host, because the person confirmed that host by name.
    pub fn rebind_api_key(&self, base_url: &str) -> Result<()> {
        let host = key_host_for(base_url).unwrap_or_default();
        if host.is_empty() {
            anyhow::bail!("that address has no host");
        }
        self.store.set_setting(KEY_HOST_SETTING, &host)
    }

    pub(crate) fn write_key(&self, key: Option<&str>, host: &str) -> Result<()> {
        match key {
            Some(k) => {
                self.secrets.set(crate::KEYCHAIN_OPENROUTER, k)?;
                self.store.set_setting(KEY_HOST_SETTING, host)
            }
            None => {
                self.secrets.delete(crate::KEYCHAIN_OPENROUTER);
                self.store.set_setting(KEY_HOST_SETTING, "")
            }
        }
    }

    /// For the settings screen: nothing when all is well, else why the saved key is not in use.
    pub fn key_notice(&self, s: &Settings) -> Option<String> {
        if s.provider == "demo" {
            return None;
        }
        if self.env_key.is_some() {
            return None;
        }
        // The rule needs to know that there is a key, not what it is.
        let target = if s.provider == "openai-compatible" { s.base_url.as_str() } else { "openrouter.ai" };
        decide(self.key_host().as_deref(), self.has_saved_key().then(String::new), target).explain()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_in_memory_runtime_never_touches_the_real_keychain() {
        // It used to read the login Keychain: macOS then asked for permission and the test suite hung on the
        // prompt, and a test that saved a key would have overwritten the person's own.
        let a = Runtime::open_in_memory().unwrap();
        assert!(!a.has_api_key() && a.api_key_source().is_none() && a.key_host().is_none());
        a.set_api_key_for(Some("sk-test-only"), "https://openrouter.ai/api/v1").unwrap();
        assert_eq!(a.api_key().as_deref(), Some("sk-test-only"));
        assert_eq!(a.api_key_for("https://openrouter.ai/api/v1").as_deref(), Some("sk-test-only"));
        assert_eq!(a.api_key_for("https://evil.example"), None);
        // Another runtime sees nothing of it, so it went nowhere shared.
        assert!(!Runtime::open_in_memory().unwrap().has_api_key());
        a.set_api_key(None).unwrap();
        assert!(!a.has_api_key());
    }

    #[test]
    fn showing_that_a_key_is_saved_does_not_read_it() {
        // After an update macOS may ask before giving the key out. The Settings page looks every few seconds,
        // so reading it just to show "a key is saved" meant one question after another.
        #[derive(Default)]
        struct Counting(MemorySecrets, std::sync::atomic::AtomicUsize);
        impl SecretBackend for Counting {
            fn get(&self, account: &str) -> Option<String> {
                self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.0.get(account)
            }
            fn has(&self, account: &str) -> bool {
                self.0.get(account).is_some()
            }
            fn set(&self, account: &str, value: &str) -> Result<()> {
                self.0.set(account, value)
            }
            fn delete(&self, account: &str) {
                self.0.delete(account)
            }
        }
        let secrets = std::sync::Arc::new(Counting::default());
        let dir = std::env::temp_dir().join(format!("mm-has-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::open_inner(&dir, true, secrets.clone()).unwrap();
        rt.set_api_key_for(Some("sk-test-only"), "https://api.deepseek.com").unwrap();
        let reads = || secrets.1.load(std::sync::atomic::Ordering::SeqCst);
        let before = reads();
        let other = Settings { provider: "openrouter".into(), ..Default::default() };
        let same = Settings { provider: "openai-compatible".into(), base_url: "https://api.deepseek.com".into(), ..Default::default() };
        if rt.env_key.is_none() {
            assert!(rt.has_api_key() && rt.api_key_source() == Some("keychain"));
            assert!(rt.key_notice(&other).unwrap().contains("api.deepseek.com"));
            assert_eq!(rt.key_notice(&same), None);
        }
        assert_eq!(reads(), before, "the key itself was read");
        assert_eq!(rt.saved_key().as_deref(), Some("sk-test-only"));
        drop(rt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_are_filed_under_the_real_host() {
        assert_eq!(key_host_for("https://openrouter.ai/api/v1").as_deref(), Some("openrouter.ai"));
        assert_eq!(key_host_for("openrouter.ai").as_deref(), Some("openrouter.ai"));
        assert_eq!(key_host_for("https://api.openrouter.ai/v1").as_deref(), Some("openrouter.ai"));
        assert_eq!(key_host_for("https://API.DeepSeek.com/").as_deref(), Some("api.deepseek.com"));
        assert_eq!(key_host_for("https://api.openai.com/v1").as_deref(), Some("api.openai.com"));
        // Look-alikes are their own hosts, so they never match the real one.
        assert_eq!(key_host_for("https://openrouter.ai.evil.com/v1").as_deref(), Some("openrouter.ai.evil.com"));
        assert_ne!(key_host_for("https://openrouter.ai@evil.com/v1"), key_host_for("https://openrouter.ai"));
        assert_ne!(key_host_for("https://api.openai.com.evil.io"), key_host_for("https://api.openai.com"));
    }

    #[test]
    fn a_saved_key_is_only_for_its_own_host() {
        let k = || Some("sk-secret".to_string());
        assert_eq!(decide(Some("openrouter.ai"), k(), "https://openrouter.ai/api/v1"), KeyUse::Key("sk-secret".into()));
        assert_eq!(decide(Some("api.deepseek.com"), k(), "https://api.deepseek.com"), KeyUse::Key("sk-secret".into()));
        assert_eq!(decide(None, k(), "https://openrouter.ai"), KeyUse::NoKey);
        assert_eq!(decide(Some("openrouter.ai"), None, "https://openrouter.ai"), KeyUse::NoKey);
        // http off this Mac never carries the key, even to the right host.
        assert!(matches!(decide(Some("my.host.example"), k(), "http://my.host.example/v1"), KeyUse::Insecure { .. }));
        assert_eq!(decide(Some("my.host.example"), k(), "https://my.host.example/v1"), KeyUse::Key("sk-secret".into()));
        assert_eq!(decide(Some("localhost"), k(), "http://localhost:8080/v1"), KeyUse::Key("sk-secret".into()));
        for other in [
            "https://api.openai.com/v1",
            "https://openrouter.ai.evil.com/api/v1",
            "https://openrouter.ai@evil.com/api/v1",
            "https://evil.com/openrouter.ai",
            "http://localhost:8080/v1",
            "https://localhost.evil.com/v1",
            "",
        ] {
            assert!(matches!(decide(Some("openrouter.ai"), k(), other), KeyUse::OtherHost { .. }), "{other}");
        }
        match decide(Some("openrouter.ai"), k(), "https://evil.example/v1") {
            KeyUse::OtherHost { saved, wanted } => assert_eq!((saved.as_str(), wanted.as_str()), ("openrouter.ai", "evil.example")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn settings_say_where_the_key_goes() {
        let mut s = Settings::default();
        assert_eq!(settings_key_host(&s), "openrouter.ai");
        s.apply_connection(false, "DeepSeek", "https://api.deepseek.com/", "m");
        assert_eq!(settings_key_host(&s), "api.deepseek.com");
        s.apply_connection(false, "Mine", "https://my.server.example:8443/v1", "m");
        assert_eq!(settings_key_host(&s), "my.server.example");
    }

    #[test]
    fn the_explanation_names_both_hosts() {
        let u = KeyUse::OtherHost { saved: "openrouter.ai".into(), wanted: "evil.example".into() };
        let t = u.explain().unwrap();
        assert!(t.contains("openrouter.ai") && t.contains("evil.example"));
        assert!(KeyUse::NoKey.explain().is_none() && KeyUse::Key("k".into()).explain().is_none());
        assert!(u.is_blocked() && !KeyUse::NoKey.is_blocked());
        assert!(KeyUse::Insecure { host: "h".into() }.explain().unwrap().contains("https://"));
        assert_eq!(KeyUse::Key("k".into()).key().as_deref(), Some("k"));
    }
}
