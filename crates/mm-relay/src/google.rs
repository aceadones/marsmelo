//! Optional Google sign-in: verify a Google ID token and derive a stable
//! room + key from the account, so a Mac and a phone signed into the same
//! Google account can find each other without scanning a QR code.
//!
//! The relay holds the HMAC secret, so in this mode the relay operator can
//! derive the room key. Use it on a relay you run yourself.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub const JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];
const JWKS_MAX_AGE: Duration = Duration::from_secs(3600);
/// Google is asked for its keys at most this often, hit or miss, success or failure. A token with
/// a made-up `kid` can therefore never make the relay call Google more than this.
const JWKS_MIN_REFETCH: Duration = Duration::from_secs(60);

type FetchFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<JwkSet>> + Send>>;
type Fetcher = Box<dyn Fn() -> FetchFuture + Send + Sync>;

#[derive(Debug, Deserialize)]
pub struct GoogleClaims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
}

/// Check signature, audience, issuer and expiry of a Google ID token.
pub fn verify_claims(token: &str, key: &DecodingKey, client_id: &str) -> Result<GoogleClaims> {
    let mut v = Validation::new(Algorithm::RS256);
    v.set_audience(&[client_id]);
    v.set_issuer(&ISSUERS);
    v.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
    let data = decode::<GoogleClaims>(token, key, &v).map_err(|e| anyhow!("invalid Google token: {e}"))?;
    if data.claims.sub.is_empty() {
        bail!("token has no subject");
    }
    Ok(data.claims)
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Derived {
    /// 64 hex chars: a valid room id.
    pub room: String,
    /// base64url of 32 bytes: the same shape as a pairing secret.
    pub key: String,
}

fn mac(secret: &[u8], label: &str, sub: &str) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(secret).expect("hmac takes any key length");
    m.update(label.as_bytes());
    m.update(b":");
    m.update(sub.as_bytes());
    m.finalize().into_bytes().to_vec()
}

pub fn derive(secret: &[u8], sub: &str) -> Derived {
    let room: String = mac(secret, "room", sub).iter().map(|b| format!("{b:02x}")).collect();
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac(secret, "key", sub));
    Derived { room, key }
}

/// Fetches and caches Google's signing keys.
pub struct Jwks {
    state: Mutex<JwksState>,
    fetcher: Fetcher,
    min_refetch: Duration,
}

#[derive(Default)]
struct JwksState {
    set: Option<(Instant, JwkSet)>,
    /// When Google was last asked (even if it failed).
    last_attempt: Option<Instant>,
}

impl Default for Jwks {
    fn default() -> Jwks {
        Jwks::with_fetcher(Box::new(|| Box::pin(Jwks::fetch())), JWKS_MIN_REFETCH)
    }
}

impl Jwks {
    /// For tests: a fake Google and a short minimum gap.
    pub fn with_fetcher(fetcher: Fetcher, min_refetch: Duration) -> Jwks {
        Jwks { state: Mutex::new(JwksState::default()), fetcher, min_refetch }
    }

    async fn fetch() -> Result<JwkSet> {
        let r = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?
            .get(JWKS_URL)
            .send()
            .await
            .context("could not reach Google")?
            .error_for_status()?;
        Ok(r.json::<JwkSet>().await?)
    }

    async fn key_for(&self, kid: &str) -> Result<DecodingKey> {
        let mut c = self.state.lock().await;
        let fresh = matches!(&c.set, Some((t, set)) if t.elapsed() < JWKS_MAX_AGE && set.find(kid).is_some());
        if !fresh {
            // Unknown kid or stale cache: Google rotates keys, so ask again, but never more often
            // than `min_refetch` (a forged kid would otherwise cost one Google call per request).
            if c.last_attempt.is_some_and(|t| t.elapsed() < self.min_refetch) {
                if c.set.as_ref().is_some_and(|(_, set)| set.find(kid).is_none()) || c.set.is_none() {
                    bail!("unknown signing key");
                }
            } else {
                c.last_attempt = Some(Instant::now());
                let set = (self.fetcher)().await?;
                c.set = Some((Instant::now(), set));
            }
        }
        let (_, set) = c.set.as_ref().ok_or_else(|| anyhow!("signing keys are not available"))?;
        let jwk = set.find(kid).ok_or_else(|| anyhow!("unknown signing key"))?;
        Ok(DecodingKey::from_jwk(jwk)?)
    }

    pub async fn verify(&self, token: &str, client_id: &str) -> Result<GoogleClaims> {
        let header = decode_header(token).map_err(|e| anyhow!("not a JWT: {e}"))?;
        if header.alg != Algorithm::RS256 {
            bail!("unexpected algorithm");
        }
        let kid = header.kid.ok_or_else(|| anyhow!("token has no key id"))?;
        let key = self.key_for(&kid).await?;
        verify_claims(token, &key, client_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{EncodingKey, Header};
    use serde_json::json;

    use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};

    /// A throwaway RSA key made fresh for the test run: no key material lives in the repo.
    fn test_keys() -> &'static (String, String) {
        static K: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
        K.get_or_init(|| {
            let private = rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap();
            let public = rsa::RsaPublicKey::from(&private);
            (private.to_pkcs1_pem(LineEnding::LF).unwrap().to_string(), public.to_pkcs1_pem(LineEnding::LF).unwrap())
        })
    }
    const CID: &str = "123-abc.apps.googleusercontent.com";

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    fn token(aud: &str, iss: &str, exp: u64) -> String {
        let claims = json!({"sub": "1234567890", "email": "a@b.c", "aud": aud, "iss": iss, "exp": exp, "iat": now()});
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &EncodingKey::from_rsa_pem(test_keys().0.as_bytes()).unwrap()).unwrap()
    }

    fn key() -> DecodingKey {
        DecodingKey::from_rsa_pem(test_keys().1.as_bytes()).unwrap()
    }

    #[test]
    fn accepts_a_good_token() {
        let c = verify_claims(&token(CID, "https://accounts.google.com", now() + 600), &key(), CID).unwrap();
        assert_eq!(c.sub, "1234567890");
        assert_eq!(c.email.as_deref(), Some("a@b.c"));
        assert!(verify_claims(&token(CID, "accounts.google.com", now() + 600), &key(), CID).is_ok());
    }

    #[test]
    fn rejects_wrong_audience_issuer_expiry_and_signature() {
        assert!(verify_claims(&token("other-client", "https://accounts.google.com", now() + 600), &key(), CID).is_err());
        assert!(verify_claims(&token(CID, "https://evil.example", now() + 600), &key(), CID).is_err());
        assert!(verify_claims(&token(CID, "https://accounts.google.com", now() - 3600), &key(), CID).is_err());
        let mut t = token(CID, "https://accounts.google.com", now() + 600);
        t.push('x'); // corrupt the signature
        assert!(verify_claims(&t, &key(), CID).is_err());
    }

    fn jwk_set(kid: &str) -> JwkSet {
        use rsa::pkcs1::DecodeRsaPublicKey;
        use rsa::traits::PublicKeyParts;
        let public = rsa::RsaPublicKey::from_pkcs1_pem(&test_keys().1).unwrap();
        let b64 = |b: Vec<u8>| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        serde_json::from_value(json!({"keys": [{"kty": "RSA", "kid": kid, "use": "sig", "alg": "RS256",
            "n": b64(public.n().to_bytes_be()), "e": b64(public.e().to_bytes_be())}]}))
        .unwrap()
    }

    fn counting(fail: bool) -> (Jwks, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        test_keys(); // make the (slow) test key before the clock starts
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = calls.clone();
        let j = Jwks::with_fetcher(
            Box::new(move || {
                c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async move { if fail { Err(anyhow!("Google is down")) } else { Ok(jwk_set("good")) } })
            }),
            Duration::from_millis(500),
        );
        (j, calls)
    }

    #[tokio::test]
    async fn a_forged_kid_cannot_make_the_relay_call_google_again_and_again() {
        use std::sync::atomic::Ordering::SeqCst;
        let (j, calls) = counting(false);
        assert!(j.key_for("good").await.is_ok());
        assert_eq!(calls.load(SeqCst), 1);
        for i in 0..50 {
            let e = j.key_for(&format!("forged-{i}")).await.unwrap_err().to_string();
            assert!(e.contains("unknown signing key"), "{e}");
        }
        assert_eq!(calls.load(SeqCst), 1, "unknown kids inside the window never reach Google");
        assert!(j.key_for("good").await.is_ok(), "known keys keep working from the cache");
        // After the gap one more refresh is allowed (Google really did rotate).
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(j.key_for("forged").await.is_err());
        assert_eq!(calls.load(SeqCst), 2);
        assert!(j.key_for("forged-again").await.is_err());
        assert_eq!(calls.load(SeqCst), 2);
    }

    #[tokio::test]
    async fn a_failing_google_is_not_hammered_either() {
        use std::sync::atomic::Ordering::SeqCst;
        let (j, calls) = counting(true);
        for _ in 0..20 {
            assert!(j.key_for("x").await.is_err());
        }
        assert_eq!(calls.load(SeqCst), 1);
    }

    #[test]
    fn derive_is_stable_and_account_specific() {
        let a = derive(b"secret", "user-1");
        assert_eq!(a, derive(b"secret", "user-1"));
        assert_ne!(a.room, derive(b"secret", "user-2").room);
        assert_ne!(a.room, derive(b"other", "user-1").room);
        assert_eq!(a.room.len(), 64);
        assert!(crate::valid_room(&a.room));
        assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&a.key).unwrap().len(), 32);
    }
}
