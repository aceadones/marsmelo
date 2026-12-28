//! Release signatures: who is allowed to say "this SHA256SUMS is a real Marsmelo release".
//!
//! A release carries `SHA256SUMS` and `SHA256SUMS.sig`. The signature is an OpenSSH "SSHSIG"
//! signature (what `ssh-keygen -Y sign -n marsmelo-release` writes) made with an Ed25519 key. The
//! matching public key is compiled into the app ([`RELEASE_PUBLIC_KEY`]), so a changed release
//! asset, a stolen GitHub token or a hostile mirror cannot make the app install something the
//! owner of the signing key did not sign. The private key never lives in this repository.
//!
//! The format is the same one `ssh-keygen -Y verify` reads, so `scripts/install.sh` can check the
//! very same signature with the tool that ships with macOS (see docs/RELEASING.md).

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};

/// The text that marks [`RELEASE_PUBLIC_KEY`] as not set up yet.
pub const PLACEHOLDER_MARK: &str = "REPLACE_WITH_RELEASE_PUBLIC_KEY";

/// PLACEHOLDER. The owner replaces this with the public key line printed by
/// `scripts/signing-keygen.sh` (`ssh-ed25519 AAAA...`) before the first release. Until then a
/// build refuses every update, because it cannot tell a real release from a fake one. The
/// release workflow fails a tag build that still contains the placeholder.
pub const RELEASE_PUBLIC_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKbhtvmHQMehV5eux1K0hapfZdxdQrfGS9xoLB+ad1S+";

/// The SSHSIG namespace. A signature made for anything else (another tool, another project)
/// does not verify here.
pub const NAMESPACE: &str = "marsmelo-release";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignError {
    /// The compiled-in key is still the placeholder.
    NotConfigured,
    /// The release has no signature, or it could not be read.
    Malformed(String),
    /// The signature is well formed but does not match this key and these bytes.
    Invalid,
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignError::NotConfigured => {
                write!(f, "this build has no release signing key set, so it cannot tell a real update from a fake one")
            }
            SignError::Malformed(m) => write!(f, "the release signature could not be read: {m}"),
            SignError::Invalid => write!(f, "the release signature is not valid for this app's key"),
        }
    }
}

impl std::error::Error for SignError {}

fn bad<S: Into<String>>(m: S) -> SignError {
    SignError::Malformed(m.into())
}

/// An Ed25519 public key we trust to sign releases.
#[derive(Clone)]
pub struct TrustedKey {
    key: VerifyingKey,
    blob: Vec<u8>,
}

impl std::fmt::Debug for TrustedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TrustedKey({})", self.fingerprint())
    }
}

fn put_string(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

impl TrustedKey {
    /// Parse an OpenSSH public key line: `ssh-ed25519 <base64> [comment]`.
    pub fn parse(line: &str) -> Result<TrustedKey, SignError> {
        if line.contains(PLACEHOLDER_MARK) {
            return Err(SignError::NotConfigured);
        }
        let mut it = line.split_whitespace();
        if it.next() != Some("ssh-ed25519") {
            return Err(bad("the public key is not an ssh-ed25519 key"));
        }
        let b64 = it.next().ok_or_else(|| bad("the public key has no key data"))?;
        let blob = STANDARD.decode(b64).map_err(|_| bad("the public key is not valid base64"))?;
        let mut r = Reader::new(&blob);
        if r.string()? != b"ssh-ed25519" {
            return Err(bad("the public key blob is not ssh-ed25519"));
        }
        let raw: [u8; 32] = r.string()?.try_into().map_err(|_| bad("the public key is not 32 bytes"))?;
        r.finish()?;
        let key = VerifyingKey::from_bytes(&raw).map_err(|_| bad("the public key is not a valid point"))?;
        Ok(TrustedKey { key, blob })
    }

    /// The key compiled into this build.
    pub fn release() -> Result<TrustedKey, SignError> {
        TrustedKey::parse(RELEASE_PUBLIC_KEY)
    }

    /// `SHA256:...`, the same text `ssh-keygen -l` prints, for showing a person which key is trusted.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&self.blob)))
    }

    /// Check an armored SSHSIG `signature` over `message` (the exact bytes of `SHA256SUMS`).
    pub fn verify(&self, message: &[u8], signature: &str) -> Result<(), SignError> {
        self.verify_in(NAMESPACE, message, signature)
    }

    /// The same for something else than a release: `namespace` says what was signed.
    pub fn verify_in(&self, namespace: &str, message: &[u8], signature: &str) -> Result<(), SignError> {
        let raw = unarmor(signature)?;
        let mut r = Reader::new(&raw);
        if r.take(6)? != b"SSHSIG" {
            return Err(bad("not an SSH signature"));
        }
        if r.u32()? != 1 {
            return Err(bad("unsupported signature version"));
        }
        // The key that signed must be exactly the key we trust; anything else is refused before any maths.
        if r.string()? != self.blob.as_slice() {
            return Err(SignError::Invalid);
        }
        let ns = r.string()?;
        let reserved = r.string()?;
        let hash_alg = r.string()?.to_vec();
        let sig_blob = r.string()?;
        r.finish()?;
        if ns != namespace.as_bytes() {
            return Err(SignError::Invalid);
        }
        let digest: Vec<u8> = match hash_alg.as_slice() {
            b"sha512" => Sha512::digest(message).to_vec(),
            b"sha256" => Sha256::digest(message).to_vec(),
            _ => return Err(bad("unsupported hash in the signature")),
        };
        let mut sr = Reader::new(sig_blob);
        if sr.string()? != b"ssh-ed25519" {
            return Err(bad("the signature is not ssh-ed25519"));
        }
        let sig: [u8; 64] = sr.string()?.try_into().map_err(|_| bad("the signature is not 64 bytes"))?;
        sr.finish()?;
        let mut signed = b"SSHSIG".to_vec();
        put_string(&mut signed, ns);
        put_string(&mut signed, reserved);
        put_string(&mut signed, &hash_alg);
        put_string(&mut signed, &digest);
        self.key.verify_strict(&signed, &Signature::from_bytes(&sig)).map_err(|_| SignError::Invalid)
    }
}

/// Verify `SHA256SUMS` bytes against `SHA256SUMS.sig` text with the compiled-in key.
pub fn verify_release_sums(sums: &[u8], sig: &[u8]) -> Result<(), SignError> {
    TrustedKey::release()?.verify(sums, &String::from_utf8_lossy(sig))
}

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Reader { b }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], SignError> {
        if self.b.len() < n {
            return Err(bad("the signature is cut short"));
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32, SignError> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }
    fn string(&mut self) -> Result<&'a [u8], SignError> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn finish(&self) -> Result<(), SignError> {
        if self.b.is_empty() { Ok(()) } else { Err(bad("unexpected extra data in the signature")) }
    }
}

fn unarmor(text: &str) -> Result<Vec<u8>, SignError> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("-----BEGIN SSH SIGNATURE-----") {
        return Err(bad("not an SSH signature file"));
    }
    let mut b64 = String::new();
    let mut closed = false;
    for l in lines {
        if l == "-----END SSH SIGNATURE-----" {
            closed = true;
            break;
        }
        b64.push_str(l);
    }
    if !closed {
        return Err(bad("the signature file is cut short"));
    }
    STANDARD.decode(b64).map_err(|_| bad("the signature is not valid base64"))
}

/// Make an armored SSHSIG signature the same way `ssh-keygen -Y sign` does. The real release
/// signing happens with `scripts/sign-release.sh`; this exists so tests (and tooling) can sign
/// without ssh-keygen.
#[doc(hidden)]
pub fn sign_for_tests(seed: [u8; 32], message: &[u8]) -> (String, String) {
    sign_in_for_tests(NAMESPACE, seed, message)
}

#[doc(hidden)]
pub fn sign_in_for_tests(namespace: &str, seed: [u8; 32], message: &[u8]) -> (String, String) {
    use ed25519_dalek::Signer;
    let sk = SigningKey::from_bytes(&seed);
    let mut pk_blob = Vec::new();
    put_string(&mut pk_blob, b"ssh-ed25519");
    put_string(&mut pk_blob, sk.verifying_key().as_bytes());
    let digest = Sha512::digest(message);
    let mut signed = b"SSHSIG".to_vec();
    put_string(&mut signed, namespace.as_bytes());
    put_string(&mut signed, b"");
    put_string(&mut signed, b"sha512");
    put_string(&mut signed, &digest);
    let sig = sk.sign(&signed);
    let mut sig_blob = Vec::new();
    put_string(&mut sig_blob, b"ssh-ed25519");
    put_string(&mut sig_blob, &sig.to_bytes());
    let mut raw = b"SSHSIG".to_vec();
    raw.extend_from_slice(&1u32.to_be_bytes());
    put_string(&mut raw, &pk_blob);
    put_string(&mut raw, namespace.as_bytes());
    put_string(&mut raw, b"");
    put_string(&mut raw, b"sha512");
    put_string(&mut raw, &sig_blob);
    let b64 = STANDARD.encode(raw);
    let mut armored = String::from("-----BEGIN SSH SIGNATURE-----\n");
    for chunk in b64.as_bytes().chunks(70) {
        armored.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        armored.push('\n');
    }
    armored.push_str("-----END SSH SIGNATURE-----\n");
    (format!("ssh-ed25519 {} test", STANDARD.encode(pk_blob)), armored)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A key made by `ssh-keygen -t ed25519` and used ONLY here. It signs nothing real.
    const TEST_PUB: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKAbAht5lbsaVIEBw+v2kApJYdL6UZwBsdWZWoUjXjDH marsmelo-test-key";
    // `ssh-keygen -Y sign -n marsmelo-release` over "aaaa  one.zip\n".
    const TEST_SIG: &str = "-----BEGIN SSH SIGNATURE-----
U1NIU0lHAAAAAQAAADMAAAALc3NoLWVkMjU1MTkAAAAgoBsCG3mVuxpUgQHD6/aQCklh0v
pRnAGx1ZlahSNeMMcAAAAQbWFyc21lbG8tcmVsZWFzZQAAAAAAAAAGc2hhNTEyAAAAUwAA
AAtzc2gtZWQyNTUxOQAAAEAAngLC8FHGnoeiYCft8BeWFix6NfJFGbpi4jtBBrA9h5dKwx
dC/dS4U7rNLxT6FuGGiqJ+jqDrZKgr23ZoUxMC
-----END SSH SIGNATURE-----
";
    const TEST_MSG: &[u8] = b"aaaa  one.zip\n";

    #[test]
    fn a_real_ssh_keygen_signature_verifies() {
        let k = TrustedKey::parse(TEST_PUB).unwrap();
        k.verify(TEST_MSG, TEST_SIG).unwrap();
        assert!(k.fingerprint().starts_with("SHA256:"));
    }

    #[test]
    fn a_changed_message_or_signature_is_refused() {
        let k = TrustedKey::parse(TEST_PUB).unwrap();
        assert_eq!(k.verify(b"aaaa  two.zip\n", TEST_SIG), Err(SignError::Invalid));
        assert_eq!(k.verify(b"", TEST_SIG), Err(SignError::Invalid));
        // Flip one bit inside the 64 signature bytes.
        let (_, good) = sign_for_tests([7; 32], TEST_MSG);
        let raw = unarmor(&good).unwrap();
        let mut tampered = raw.clone();
        let last = tampered.len() - 3;
        tampered[last] ^= 1;
        let armored = format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", STANDARD.encode(tampered));
        let (pk, _) = sign_for_tests([7; 32], TEST_MSG);
        assert_eq!(TrustedKey::parse(&pk).unwrap().verify(TEST_MSG, &armored), Err(SignError::Invalid));
    }

    #[test]
    fn a_signature_by_another_key_is_refused() {
        let k = TrustedKey::parse(TEST_PUB).unwrap();
        let (_, theirs) = sign_for_tests([9; 32], TEST_MSG);
        assert_eq!(k.verify(TEST_MSG, &theirs), Err(SignError::Invalid), "an attacker's own valid signature must not pass");
        let (my_pub, mine) = sign_for_tests([9; 32], TEST_MSG);
        TrustedKey::parse(&my_pub).unwrap().verify(TEST_MSG, &mine).unwrap();
    }

    #[test]
    fn garbage_missing_and_truncated_signatures_are_refused() {
        let k = TrustedKey::parse(TEST_PUB).unwrap();
        for s in ["", "hello", "-----BEGIN SSH SIGNATURE-----\n", "-----BEGIN SSH SIGNATURE-----\n!!!\n-----END SSH SIGNATURE-----\n"] {
            assert!(matches!(k.verify(TEST_MSG, s), Err(SignError::Malformed(_))), "{s:?}");
        }
        let cut = TEST_SIG.replace("dC/dS4U7rNLxT6FuGGiqJ+jqDrZKgr23ZoUxMC", "dC/d");
        assert!(k.verify(TEST_MSG, &cut).is_err());
    }

    #[test]
    fn a_signature_for_another_namespace_is_refused() {
        // Same key, but signed for ssh login ("file" namespace) rather than releases.
        let sk = SigningKey::from_bytes(&[5; 32]);
        let (pk, _) = sign_for_tests([5; 32], TEST_MSG);
        use ed25519_dalek::Signer;
        let mut pk_blob = Vec::new();
        put_string(&mut pk_blob, b"ssh-ed25519");
        put_string(&mut pk_blob, sk.verifying_key().as_bytes());
        let mut signed = b"SSHSIG".to_vec();
        put_string(&mut signed, b"file");
        put_string(&mut signed, b"");
        put_string(&mut signed, b"sha512");
        put_string(&mut signed, &Sha512::digest(TEST_MSG));
        let sig = sk.sign(&signed);
        let mut sig_blob = Vec::new();
        put_string(&mut sig_blob, b"ssh-ed25519");
        put_string(&mut sig_blob, &sig.to_bytes());
        let mut raw = b"SSHSIG".to_vec();
        raw.extend_from_slice(&1u32.to_be_bytes());
        put_string(&mut raw, &pk_blob);
        put_string(&mut raw, b"file");
        put_string(&mut raw, b"");
        put_string(&mut raw, b"sha512");
        put_string(&mut raw, &sig_blob);
        let armored = format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", STANDARD.encode(raw));
        assert_eq!(TrustedKey::parse(&pk).unwrap().verify(TEST_MSG, &armored), Err(SignError::Invalid));
    }

    #[test]
    fn the_placeholder_key_refuses_everything() {
        let placeholder = format!("ssh-ed25519 {PLACEHOLDER_MARK}");
        assert_eq!(TrustedKey::parse(&placeholder).unwrap_err(), SignError::NotConfigured);
        // Whatever the compiled-in key is (placeholder now, the owner's key after signing-keygen.sh),
        // a signature made with the test key must never pass.
        let err = verify_release_sums(TEST_MSG, TEST_SIG.as_bytes()).unwrap_err();
        if RELEASE_PUBLIC_KEY.contains(PLACEHOLDER_MARK) {
            assert_eq!(err, SignError::NotConfigured);
        } else {
            assert_eq!(err, SignError::Invalid);
            assert!(TrustedKey::release().is_ok(), "the key set by signing-keygen.sh must parse");
        }
    }

    #[test]
    fn bad_public_keys_are_refused() {
        for k in ["", "ssh-rsa AAAA x", "ssh-ed25519", "ssh-ed25519 !!!", "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5"] {
            assert!(TrustedKey::parse(k).is_err(), "{k:?}");
        }
    }
}
