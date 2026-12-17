//! SHA-256 checking against a release's `SHA256SUMS`.

use crate::UpdateError;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Parse `sha256sum` output: `<64 hex>  <name>` or `<64 hex> *<name>`.
pub fn parse_sums(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((hash, rest)) = line.split_once(char::is_whitespace) else { continue };
        let name = rest.trim().trim_start_matches('*');
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() {
            m.insert(name.to_string(), hash.to_ascii_lowercase());
        }
    }
    m
}

/// An asset name from the release JSON must be one plain file name for this tag: no folders, no
/// `..`, and the tag in it, so old signed files cannot be replayed under a newer release.
pub fn check_asset_name(name: &str, tag: &str) -> Result<(), UpdateError> {
    let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0']);
    if !plain {
        return Err(UpdateError::NoAsset(format!("the release lists a file with an unsafe name: {name:?}")));
    }
    if !name.contains(&format!("-{tag}-")) {
        return Err(UpdateError::NoAsset(format!("{name} does not belong to release {tag}, so it was not installed")));
    }
    Ok(())
}

/// Compare a downloaded file with the expected hash for `name`.
pub fn verify_file(path: &Path, name: &str, sums: &HashMap<String, String>) -> Result<(), UpdateError> {
    let expected = sums.get(name).ok_or_else(|| UpdateError::MissingChecksum(name.to_string()))?;
    let actual = sha256_file(path).map_err(|e| UpdateError::Other(format!("could not read {}: {e}", path.display())))?;
    if &actual != expected {
        return Err(UpdateError::ChecksumMismatch { name: name.to_string(), expected: expected.clone(), actual });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hash_and_parsing() {
        assert_eq!(sha256_bytes(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let t = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  a.zip\n\
                 not a line\n\
                 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad *b.zip\n";
        let m = parse_sums(t);
        assert_eq!(m.len(), 2);
        assert!(m["a.zip"].starts_with("ba78"));
        assert!(m.contains_key("b.zip"));
    }

    #[test]
    fn asset_names_must_be_plain_and_match_the_tag() {
        check_asset_name("Marsmelo-v0.2.0-macos-arm64.app.zip", "v0.2.0").unwrap();
        for bad in ["../Marsmelo-v0.2.0-x.zip", "a/Marsmelo-v0.2.0-x.zip", "..", "", "x\\Marsmelo-v0.2.0-x"] {
            assert!(check_asset_name(bad, "v0.2.0").is_err(), "{bad:?}");
        }
        // An older, genuinely signed file renamed into a newer release is not accepted.
        assert!(check_asset_name("Marsmelo-v0.1.0-macos-arm64.app.zip", "v0.2.0").is_err());
    }

    #[test]
    fn mismatch_and_missing_are_refused() {
        let d = std::env::temp_dir().join(format!("mm-verify-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.zip");
        std::fs::write(&f, b"abc").unwrap();
        let mut m = parse_sums("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  x.zip");
        verify_file(&f, "x.zip", &m).unwrap();
        m.insert("x.zip".into(), "0".repeat(64));
        assert!(matches!(verify_file(&f, "x.zip", &m), Err(UpdateError::ChecksumMismatch { .. })));
        assert!(matches!(verify_file(&f, "y.zip", &m), Err(UpdateError::MissingChecksum(_))));
        let _ = std::fs::remove_dir_all(&d);
    }
}
