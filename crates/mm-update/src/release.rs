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
    /// GitHub marks it a prerelease, or its version has a suffix like `-beta.1`.
    #[serde(default)]
    pub prerelease: bool,
}

impl Release {
    pub fn semver(&self) -> Result<Version> {
        parse_version(&self.version)
    }
}

/// Which stream of releases to follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// The newest release by version, prereleases included.
    Beta,
    /// Tested releases: the latest non-prerelease. Also what an unknown saved value means.
    #[default]
    #[serde(other)]
    Stable,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Beta => "beta",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Channel::Stable => "Stable",
            Channel::Beta => "Beta",
        }
    }
}

impl std::str::FromStr for Channel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Ok(Channel::Stable),
            "beta" => Ok(Channel::Beta),
            other => Err(format!("unknown channel \"{other}\" (use stable or beta)")),
        }
    }
}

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

impl Raw {
    fn into_release(self) -> Result<Release> {
        let v = parse_version(&self.tag_name)?;
        Ok(Release {
            version: v.to_string(),
            name: self.name.filter(|n| !n.is_empty()).unwrap_or_else(|| self.tag_name.clone()),
            tag: self.tag_name,
            body: self.body.unwrap_or_default(),
            url: self.html_url.unwrap_or_default(),
            published_at: self.published_at.unwrap_or_default(),
            prerelease: self.prerelease || !v.pre.is_empty(),
            assets: self
                .assets
                .into_iter()
                .map(|a| Asset { name: a.name, url: a.browser_download_url, size: a.size })
                .collect(),
        })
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
/// Drafts and prereleases are refused: the Stable channel never offers them.
pub fn parse_release(json: &str) -> Result<Release> {
    let raw: Raw = serde_json::from_str(json).context("not a GitHub release")?;
    if raw.draft || raw.prerelease {
        bail!("the latest release is a draft or prerelease");
    }
    let rel = raw.into_release()?;
    if rel.prerelease {
        bail!("the latest release is a draft or prerelease");
    }
    Ok(rel)
}

/// Parse `GET /repos/<owner>/<repo>/releases`: drafts are skipped, and so are entries whose tag
/// is not a version number. Prereleases are kept.
pub fn parse_release_list(json: &str) -> Result<Vec<Release>> {
    let raws: Vec<Raw> = serde_json::from_str(json).context("not a list of GitHub releases")?;
    Ok(raws.into_iter().filter(|r| !r.draft).filter_map(|r| r.into_release().ok()).collect())
}

/// The release a channel should follow. Stable: the newest non-prerelease. Beta: the newest of all,
/// so a stable release newer than every beta wins, and `0.3.0-beta.10 > 0.3.0-beta.2`, `0.3.0 > 0.3.0-beta.N`.
pub fn pick_for_channel(releases: &[Release], channel: Channel) -> Option<Release> {
    releases
        .iter()
        .filter(|r| channel == Channel::Beta || !r.prerelease)
        .filter_map(|r| r.semver().ok().map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r.clone())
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
    /// `SHA256SUMS.sig`: the owner's signature over `SHA256SUMS`.
    pub sums_sig: Asset,
    pub cli: Option<Asset>,
}

/// Asset names come from `.github/workflows/release.yml`:
/// `Marsmelo-<tag>-macos-<arch>.app.zip` (preferred) or `.app.tar.gz`,
/// `marsmelo-cli-<tag>-macos-<arch>.tar.gz`, `SHA256SUMS` and its signature `SHA256SUMS.sig`.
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
    let sums_sig = find(&|n| n == "SHA256SUMS.sig").ok_or_else(|| UpdateError::Unsigned(rel.tag.clone()))?;
    let cli = find(&|n| n.starts_with("marsmelo-cli-") && n.ends_with(&format!("-macos-{w}.tar.gz")));
    Ok(Selected { app, archive, sums, sums_sig, cli })
}

/// What a Windows update downloads: the NSIS installer and its own checksum file.
#[derive(Clone, Debug)]
pub struct WindowsSelected {
    pub installer: Asset,
    pub sums: Asset,
    /// `SHA256SUMS-windows.txt.sig`: the owner's signature over the checksum file.
    pub sums_sig: Asset,
}

/// Names come from `.github/workflows/release-windows.yml`:
/// `Marsmelo-<tag>-windows-x64-setup.exe`, `SHA256SUMS-windows.txt` and `SHA256SUMS-windows.txt.sig`.
pub fn select_windows_assets(rel: &Release) -> Result<WindowsSelected, UpdateError> {
    let find = |pred: &dyn Fn(&str) -> bool| rel.assets.iter().find(|a| pred(&a.name)).cloned();
    let installer = find(&|n| n.starts_with("Marsmelo-") && n.ends_with("-windows-x64-setup.exe"))
        .ok_or_else(|| UpdateError::NoAsset(format!("no Windows installer in {}", rel.tag)))?;
    let sums = find(&|n| n == "SHA256SUMS-windows.txt")
        .ok_or_else(|| UpdateError::NoAsset(format!("{} has no SHA256SUMS-windows.txt, so it cannot be verified", rel.tag)))?;
    let sums_sig = find(&|n| n == "SHA256SUMS-windows.txt.sig").ok_or_else(|| UpdateError::Unsigned(rel.tag.clone()))?;
    Ok(WindowsSelected { installer, sums, sums_sig })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_windows_installer() {
        let r = rel(&["Marsmelo-v0.2.0-macos-arm64.app.zip", "Marsmelo-v0.2.0-windows-x64-setup.exe", "SHA256SUMS", "SHA256SUMS-windows.txt", "SHA256SUMS-windows.txt.sig"]);
        let w = select_windows_assets(&r).unwrap();
        assert_eq!(w.installer.name, "Marsmelo-v0.2.0-windows-x64-setup.exe");
        assert_eq!(w.sums.name, "SHA256SUMS-windows.txt");
        let no_sums = rel(&["Marsmelo-v0.2.0-windows-x64-setup.exe", "SHA256SUMS"]);
        assert!(matches!(select_windows_assets(&no_sums), Err(UpdateError::NoAsset(_))));
        let mac_only = rel(&["Marsmelo-v0.2.0-macos-arm64.app.zip", "SHA256SUMS-windows.txt"]);
        assert!(matches!(select_windows_assets(&mac_only), Err(UpdateError::NoAsset(_))));
        let unsigned = rel(&["Marsmelo-v0.2.0-windows-x64-setup.exe", "SHA256SUMS-windows.txt"]);
        assert!(matches!(select_windows_assets(&unsigned), Err(UpdateError::Unsigned(_))), "no .sig, no update");
    }

    fn rel(names: &[&str]) -> Release {
        Release {
            tag: "v0.2.0".into(),
            version: "0.2.0".into(),
            name: "v0.2.0".into(),
            body: String::new(),
            url: String::new(),
            published_at: String::new(),
            prerelease: false,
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
            "SHA256SUMS.sig",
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
        let r = rel(&["Marsmelo-v0.2.0-macos-arm64.app.tar.gz", "SHA256SUMS", "SHA256SUMS.sig"]);
        assert_eq!(select_assets(&r, Arch::Arm64).unwrap().archive, Archive::TarGz);
        assert!(matches!(select_assets(&r, Arch::X86_64), Err(UpdateError::NoAsset(_))));
        let r = rel(&["Marsmelo-v0.2.0-macos-arm64.app.zip"]);
        assert!(matches!(select_assets(&r, Arch::Arm64), Err(UpdateError::NoAsset(_))));
        let unsigned = rel(&["Marsmelo-v0.2.0-macos-arm64.app.zip", "SHA256SUMS"]);
        assert!(matches!(select_assets(&unsigned, Arch::Arm64), Err(UpdateError::Unsigned(_))), "no .sig, no update");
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
        // A tag with a suffix is a prerelease even if GitHub forgot to say so.
        assert!(parse_release(&ok.replace("v0.3.1", "v0.4.0-beta.1")).is_err());
    }

    fn r(tag: &str, pre: bool) -> Release {
        let mut x = rel(&[]);
        x.tag = tag.into();
        x.version = tag.trim_start_matches('v').into();
        x.prerelease = pre;
        x
    }

    #[test]
    fn prerelease_ordering() {
        assert!(is_newer("0.3.0-beta.10", "0.3.0-beta.2"), "numeric, not lexical");
        assert!(!is_newer("0.3.0-beta.2", "0.3.0-beta.10"));
        assert!(is_newer("0.3.0", "0.3.0-beta.10"), "final outranks its betas");
        assert!(!is_newer("0.3.0-beta.1", "0.3.0"));
        assert!(is_newer("0.3.0-beta.1", "0.2.9"));
        assert!(is_newer("0.3.0-rc.1", "0.3.0-beta.9"));
    }

    #[test]
    fn channel_selection() {
        let all = vec![r("v0.2.0", false), r("v0.3.0-beta.2", true), r("v0.3.0-beta.10", true), r("v0.2.1", false)];
        assert_eq!(pick_for_channel(&all, Channel::Stable).unwrap().tag, "v0.2.1");
        assert_eq!(pick_for_channel(&all, Channel::Beta).unwrap().tag, "v0.3.0-beta.10");
        // A newer stable beats older betas on Beta.
        let mut more = all.clone();
        more.push(r("v0.3.0", false));
        assert_eq!(pick_for_channel(&more, Channel::Beta).unwrap().tag, "v0.3.0");
        assert_eq!(pick_for_channel(&more, Channel::Stable).unwrap().tag, "v0.3.0");
        assert!(pick_for_channel(&[r("v0.3.0-beta.1", true)], Channel::Stable).is_none());
        assert!(pick_for_channel(&[], Channel::Beta).is_none());
    }

    #[test]
    fn parses_a_release_list_skipping_drafts() {
        let j = r#"[
          {"tag_name":"v0.4.0","draft":true,"prerelease":false,"assets":[]},
          {"tag_name":"v0.3.0-beta.1","draft":false,"prerelease":true,"assets":[]},
          {"tag_name":"nightly","draft":false,"prerelease":true,"assets":[]},
          {"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[]}]"#;
        let l = parse_release_list(j).unwrap();
        assert_eq!(l.iter().map(|x| x.tag.as_str()).collect::<Vec<_>>(), ["v0.3.0-beta.1", "v0.2.0"]);
        assert!(l[0].prerelease && !l[1].prerelease);
        assert!(parse_release_list("{}").is_err());
    }

    #[test]
    fn channel_names() {
        assert_eq!("Beta".parse::<Channel>().unwrap(), Channel::Beta);
        assert!("nightly".parse::<Channel>().is_err());
        assert_eq!(serde_json::to_string(&Channel::Beta).unwrap(), "\"beta\"");
        assert_eq!(Channel::default(), Channel::Stable);
    }
}
