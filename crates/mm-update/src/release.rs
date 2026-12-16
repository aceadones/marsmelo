//! GitHub release JSON, version comparison and picking the right asset for this Mac.

use anyhow::{Context, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::UpdateError;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// The git tag, e.g. `v0.2.0`.
    pub tag: String,
    /// The tag without the leading `v`, e.g. `0.2.0`.
    pub version: String,
    pub name: String,
    /// Release notes, markdown. Treat as untrusted text.
    pub body: String,
    pub url: String,
    pub published_at: String,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn semver(&self) -> Result<Version> {
        parse_version(&self.version)
    }
}

/// Accepts `0.2.0`, `v0.2.0` and `V0.2.0`.
pub fn parse_version(s: &str) -> Result<Version> {
    let t = s.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    Version::parse(t).with_context(|| format!("\"{s}\" is not a version number"))
}

/// True when `latest` is strictly newer than `current`. Anything unparsable is "no".
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Ok(l), Ok(c)) => l > c,
        _ => false,
    }
}

/// Parse the body of `GET /repos/<owner>/<repo>/releases/latest`.
/// Drafts and prereleases are refused: they are never offered.
pub fn parse_release(json: &str) -> Result<Release> {
    #[derive(Deserialize)]
    struct RawAsset {
        name: String,
        browser_download_url: String,
        #[serde(default)]
        size: u64,
    }
    #[derive(Deserialize)]
    struct Raw {
        tag_name: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        html_url: Option<String>,
        #[serde(default)]
        published_at: Option<String>,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        assets: Vec<RawAsset>,
    }
    let raw: Raw = serde_json::from_str(json).context("not a GitHub release")?;
    if raw.draft || raw.prerelease {
        bail!("the latest release is a draft or prerelease");
    }
    let v = parse_version(&raw.tag_name)?;
    Ok(Release {
        version: v.to_string(),
        name: raw.name.filter(|n| !n.is_empty()).unwrap_or_else(|| raw.tag_name.clone()),
        tag: raw.tag_name,
        body: raw.body.unwrap_or_default(),
        url: raw.html_url.unwrap_or_default(),
        published_at: raw.published_at.unwrap_or_default(),
        assets: raw
            .assets
            .into_iter()
            .map(|a| Asset { name: a.name, url: a.browser_download_url, size: a.size })
            .collect(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Arm64,
    X86_64,
}

impl Arch {
    pub fn current() -> Arch {
        if cfg!(target_arch = "aarch64") { Arch::Arm64 } else { Arch::X86_64 }
    }
    /// The word used in release asset names.
    pub fn word(self) -> &'static str {
        match self {
            Arch::Arm64 => "arm64",
            Arch::X86_64 => "x86_64",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Archive {
    Zip,
    TarGz,
}

#[derive(Clone, Debug)]
pub struct Selected {
    pub app: Asset,
    pub archive: Archive,
    pub sums: Asset,
    pub cli: Option<Asset>,
}

/// Asset names come from `.github/workflows/release.yml`:
/// `Marsmelo-<tag>-macos-<arch>.app.zip` (preferred) or `.app.tar.gz`,
/// `marsmelo-cli-<tag>-macos-<arch>.tar.gz` and `SHA256SUMS`.
pub fn select_assets(rel: &Release, arch: Arch) -> Result<Selected, UpdateError> {
    let w = arch.word();
    let find = |pred: &dyn Fn(&str) -> bool| rel.assets.iter().find(|a| pred(&a.name)).cloned();
    let zip = find(&|n| n.starts_with("Marsmelo-") && n.ends_with(&format!("-macos-{w}.app.zip")));
    let tgz = find(&|n| n.starts_with("Marsmelo-") && n.ends_with(&format!("-macos-{w}.app.tar.gz")));
    let (app, archive) = match (zip, tgz) {
        (Some(z), _) => (z, Archive::Zip),
        (None, Some(t)) => (t, Archive::TarGz),
        _ => return Err(UpdateError::NoAsset(format!("no Mac app for {w} in {}", rel.tag))),
    };
    let sums = find(&|n| n == "SHA256SUMS")
        .ok_or_else(|| UpdateError::NoAsset(format!("{} has no SHA256SUMS, so it cannot be verified", rel.tag)))?;
    let cli = find(&|n| n.starts_with("marsmelo-cli-") && n.ends_with(&format!("-macos-{w}.tar.gz")));
    Ok(Selected { app, archive, sums, cli })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(names: &[&str]) -> Release {
        Release {
            tag: "v0.2.0".into(),
            version: "0.2.0".into(),
            name: "v0.2.0".into(),
            body: String::new(),
            url: String::new(),
            published_at: String::new(),
            assets: names
                .iter()
                .map(|n| Asset { name: (*n).into(), url: format!("http://x/{n}"), size: 1 })
                .collect(),
        }
    }

    #[test]
    fn semver_compare() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"), "never downgrade");
        assert!(!is_newer("1.0.0-beta.1", "1.0.0"), "a prerelease is older than its release");
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(!is_newer("0.2.0", "garbage"));
        assert_eq!(parse_version(" V1.2.3 ").unwrap(), Version::new(1, 2, 3));
    }

    #[test]
    fn picks_the_asset_for_the_arch() {
        let r = rel(&[
            "Marsmelo-v0.2.0-macos-arm64.dmg",
            "Marsmelo-v0.2.0-macos-arm64.app.zip",
            "Marsmelo-v0.2.0-macos-x86_64.app.zip",
            "marsmelo-cli-v0.2.0-macos-arm64.tar.gz",
            "marsmelo-cli-v0.2.0-macos-x86_64.tar.gz",
            "SHA256SUMS",
            "install.sh",
        ]);
        let a = select_assets(&r, Arch::Arm64).unwrap();
        assert_eq!(a.app.name, "Marsmelo-v0.2.0-macos-arm64.app.zip");
        assert_eq!(a.archive, Archive::Zip);
        assert_eq!(a.cli.unwrap().name, "marsmelo-cli-v0.2.0-macos-arm64.tar.gz");
        let b = select_assets(&r, Arch::X86_64).unwrap();
        assert_eq!(b.app.name, "Marsmelo-v0.2.0-macos-x86_64.app.zip");
    }

    #[test]
    fn falls_back_to_tarball_and_refuses_without_sums_or_arch() {
        let r = rel(&["Marsmelo-v0.2.0-macos-arm64.app.tar.gz", "SHA256SUMS"]);
        assert_eq!(select_assets(&r, Arch::Arm64).unwrap().archive, Archive::TarGz);
        assert!(matches!(select_assets(&r, Arch::X86_64), Err(UpdateError::NoAsset(_))));
        let r = rel(&["Marsmelo-v0.2.0-macos-arm64.app.zip"]);
        assert!(matches!(select_assets(&r, Arch::Arm64), Err(UpdateError::NoAsset(_))));
    }

    #[test]
    fn parses_github_json_and_refuses_prereleases() {
        let ok = r#"{"tag_name":"v0.3.1","name":"","body":"- fast","html_url":"https://example/r",
            "published_at":"2026-12-16T00:00:00Z","draft":false,"prerelease":false,
            "assets":[{"name":"SHA256SUMS","browser_download_url":"https://example/s","size":9,"extra":1}]}"#;
        let r = parse_release(ok).unwrap();
        assert_eq!((r.version.as_str(), r.name.as_str(), r.assets.len()), ("0.3.1", "v0.3.1", 1));
        assert!(parse_release(&ok.replace("\"prerelease\":false", "\"prerelease\":true")).is_err());
        assert!(parse_release("{\"message\":\"Not Found\"}").is_err());
        assert!(parse_release("nope").is_err());
    }
}
