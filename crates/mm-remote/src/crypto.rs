//! End-to-end encryption between the Mac and a phone.
//!
//! key   = HKDF-SHA256(secret, salt = none, info = "marsmelo-remote-v1")  (32 bytes)
//! frame = base64(nonce(12) || AES-256-GCM(key, nonce, plaintext, aad))
//! aad   = "p2m" for phone -> Mac and "m2p" for Mac -> phone, so a frame can
//!         never be bounced back in the other direction.
//!
//! The phone does the same with WebCrypto (see crates/mm-relay/web/phone.js).

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hkdf::Hkdf;
use rand::RngCore;
use sha2::Sha256;

pub const INFO: &[u8] = b"marsmelo-remote-v1";
pub const AAD_PHONE_TO_MAC: &[u8] = b"p2m";
pub const AAD_MAC_TO_PHONE: &[u8] = b"m2p";

pub fn derive_key(secret: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::new(None, secret).expand(INFO, &mut key).expect("32 bytes is a valid HKDF length");
    key
}

pub fn seal_with_nonce(key: &[u8; 32], nonce: [u8; 12], aad: &[u8], plaintext: &[u8]) -> String {
    let c = Aes256Gcm::new(key.into());
    let ct = c.encrypt(Nonce::from_slice(&nonce), Payload { msg: plaintext, aad }).expect("AES-GCM encryption does not fail");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    STANDARD.encode(out)
}

pub fn seal(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> String {
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    seal_with_nonce(key, nonce, aad, plaintext)
}

pub fn open(key: &[u8; 32], aad: &[u8], frame: &str) -> Result<Vec<u8>> {
    let raw = STANDARD.decode(frame.trim()).map_err(|_| anyhow!("not base64"))?;
    if raw.len() < 12 + 16 {
        bail!("frame too short");
    }
    let (nonce, ct) = raw.split_at(12);
    Aes256Gcm::new(key.into())
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad })
        .map_err(|_| anyhow!("could not decrypt (wrong key or tampered)"))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Shared with the JavaScript check in crates/mm-relay/web/crypto-vector.mjs.
    pub const VECTOR_SECRET: [u8; 32] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
    ];
    pub const VECTOR_NONCE: [u8; 12] = [0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab];
    pub const VECTOR_PLAIN: &str = r#"{"type":"hello"}"#;
    pub const VECTOR_KEY_HEX: &str = "39fd61b42812f302b172da09d4aa656568fa904e7a4f82a38413b7a92ac7c4da";
    pub const VECTOR_FRAME: &str = "oKGio6SlpqeoqaqruGTdJnydLPIKpzXQvo0v5POs1lPYRBLshO/hGdEHepA=";

    #[test]
    fn fixed_vector_matches_javascript() {
        let key = derive_key(&VECTOR_SECRET);
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, VECTOR_KEY_HEX);
        let frame = seal_with_nonce(&key, VECTOR_NONCE, AAD_PHONE_TO_MAC, VECTOR_PLAIN.as_bytes());
        assert_eq!(frame, VECTOR_FRAME);
        assert_eq!(open(&key, AAD_PHONE_TO_MAC, VECTOR_FRAME).unwrap(), VECTOR_PLAIN.as_bytes());
    }

    #[test]
    fn round_trip_and_tamper() {
        let key = derive_key(b"some secret");
        let f = seal(&key, AAD_MAC_TO_PHONE, b"hello");
        assert_eq!(open(&key, AAD_MAC_TO_PHONE, &f).unwrap(), b"hello");
        // Wrong direction, wrong key, junk and a flipped byte all fail.
        assert!(open(&key, AAD_PHONE_TO_MAC, &f).is_err());
        assert!(open(&derive_key(b"other"), AAD_MAC_TO_PHONE, &f).is_err());
        assert!(open(&key, AAD_MAC_TO_PHONE, "!!!").is_err());
        let mut raw = STANDARD.decode(&f).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        assert!(open(&key, AAD_MAC_TO_PHONE, &STANDARD.encode(raw)).is_err());
        // Two seals of the same text differ (random nonce).
        assert_ne!(seal(&key, AAD_MAC_TO_PHONE, b"x"), seal(&key, AAD_MAC_TO_PHONE, b"x"));
    }
}
