//! The pairing secret: a random room id plus 32 random bytes, kept in the
//! macOS Keychain (service "Marsmelo", account "remote-pairing", as JSON).

use anyhow::{Result, anyhow};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const SERVICE: &str = "Marsmelo";
const ACCOUNT: &str = "remote-pairing";
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    pub room: String,
    pub secret: [u8; 32],
}

// Never print the secret (or enough of the room to rejoin it) in logs or test output.
impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pairing").field("room", &format!("{}…", self.room.chars().take(4).collect::<String>())).field("secret", &"<redacted>").finish()
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    room: String,
    secret: String,
}

impl Pairing {
    pub fn generate() -> Pairing {
        let mut rng = rand::thread_rng();
        let room: String = (0..32).map(|_| *ALPHABET.choose(&mut rng).unwrap() as char).collect();
        let mut secret = [0u8; 32];
        rng.fill_bytes(&mut secret);
        Pairing { room, secret }
    }

    /// The link a phone opens (or scans): the secret sits in the URL fragment,
    /// which browsers never send to a server.
    pub fn link(&self, relay_url: &str) -> String {
        format!("{}/#r={}&k={}", relay_url.trim().trim_end_matches('/'), self.room, URL_SAFE_NO_PAD.encode(self.secret))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&Stored { room: self.room.clone(), secret: URL_SAFE_NO_PAD.encode(self.secret) }).expect("plain struct")
    }

    pub fn from_json(s: &str) -> Result<Pairing> {
        let st: Stored = serde_json::from_str(s)?;
        let raw = URL_SAFE_NO_PAD.decode(st.secret)?;
        let secret: [u8; 32] = raw.try_into().map_err(|_| anyhow!("pairing secret has the wrong length"))?;
        if !mm_relay::valid_room(&st.room) {
            return Err(anyhow!("pairing room is not valid"));
        }
        Ok(Pairing { room: st.room, secret })
    }
}

/// Where the pairing lives. The app uses the Keychain; tests use memory.
pub trait PairingStore: Send + Sync {
    fn load_or_create(&self) -> Result<Pairing>;
    /// Replace the pairing: every phone paired before stops working.
    fn reset(&self) -> Result<Pairing>;
}

pub struct KeychainStore;

impl PairingStore for KeychainStore {
    fn load_or_create(&self) -> Result<Pairing> {
        if let Ok(bytes) = security_framework::passwords::get_generic_password(SERVICE, ACCOUNT)
            && let Ok(p) = Pairing::from_json(&String::from_utf8_lossy(&bytes))
        {
            return Ok(p);
        }
        self.reset()
    }

    fn reset(&self) -> Result<Pairing> {
        let p = Pairing::generate();
        security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, p.to_json().as_bytes())
            .map_err(|e| anyhow!("could not save the pairing in the Keychain: {e}"))?;
        Ok(p)
    }
}

#[derive(Default)]
pub struct MemoryStore(Mutex<Option<Pairing>>);

impl PairingStore for MemoryStore {
    fn load_or_create(&self) -> Result<Pairing> {
        let mut g = self.0.lock().unwrap();
        Ok(g.get_or_insert_with(Pairing::generate).clone())
    }
    fn reset(&self) -> Result<Pairing> {
        let p = Pairing::generate();
        *self.0.lock().unwrap() = Some(p.clone());
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_pairing_is_valid_and_round_trips() {
        let p = Pairing::generate();
        assert_eq!(p.room.len(), 32);
        assert!(mm_relay::valid_room(&p.room));
        assert_ne!(p, Pairing::generate());
        assert_eq!(Pairing::from_json(&p.to_json()).unwrap(), p);
        assert!(Pairing::from_json("{}").is_err());
    }

    #[test]
    fn link_keeps_the_secret_in_the_fragment() {
        let p = Pairing { room: "r".repeat(32), secret: [7; 32] };
        let l = p.link("https://relay.example.com/");
        assert!(l.starts_with("https://relay.example.com/#r="));
        assert!(l.contains(&format!("#r={}&k={}", p.room, URL_SAFE_NO_PAD.encode([7u8; 32]))));
        assert!(!l.split('#').next().unwrap().contains(&p.room));
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let p = Pairing { room: "R".repeat(32), secret: [7; 32] };
        let d = format!("{p:?}");
        assert!(d.contains("redacted") && !d.contains(&p.room) && !d.contains("7, 7"), "{d}");
    }

    #[test]
    fn reset_changes_the_pairing() {
        let s = MemoryStore::default();
        let a = s.load_or_create().unwrap();
        assert_eq!(a, s.load_or_create().unwrap());
        assert_ne!(a, s.reset().unwrap());
    }
}
