//! mm-update: find, download, verify and install new Marsmelo releases from GitHub.
//!
//! Used by the app (sidebar pill, update sheet) and by `marsmelo update`. Everything that
//! touches the network or the disk takes its locations as parameters, so tests run against a
//! local mock server and temp folders, never the real GitHub or /Applications.

pub mod install;
pub mod notes;
pub mod release;
pub mod sign;
pub mod state;
pub mod uninstall;
pub mod verify;

use anyhow::Result;
pub use release::Channel;
use release::{Arch, Release, Selected, is_newer, parse_release, parse_release_list, pick_for_channel, select_assets};
use semver::Version;
use serde::Serialize;
use state::{Pending, Receipt, State, WhatsNew};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// GitHub `<owner>/<repo>` the releases come from. Placeholder until the repo is public.
pub const REPO: &str = "aceadones/marsmelo";
/// Replaces the whole "latest release" URL (used by tests and for self-hosting).
pub const ENV_URL: &str = "MARSMELO_UPDATE_URL";
/// Replaces the "all releases" list URL the Beta channel reads (tests, self-hosting).
pub const ENV_LIST_URL: &str = "MARSMELO_UPDATE_LIST_URL";
/// Automatic checks happen at most this often after a successful one.
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// After a failed attempt (offline, rate limited) wait this long before trying again on their own.
pub const RETRY_AFTER_FAIL: Duration = Duration::from_secs(15 * 60);
const LOCK_STALE_SECS: u64 = 30 * 60;

pub fn latest_url() -> String {
    std::env::var(ENV_URL).ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| {
        format!("https://api.github.com/repos/{REPO}/releases/latest")
    })
}

/// The release list (prereleases included) that the Beta channel reads.
pub fn list_url() -> String {
    std::env::var(ENV_LIST_URL).ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| {
        format!("https://api.github.com/repos/{REPO}/releases?per_page=20")
    })
}

#[derive(Debug)]
pub enum UpdateError {
    /// A task is running (or the app is busy): nothing is touched.
    Busy,
    /// Another update is already in progress.
    Locked,
    NoAsset(String),
    MissingChecksum(String),
    /// The release (tag) has no `.sig` file.
    Unsigned(String),
    /// The signature is missing, unreadable or not made by the owner's key.
    BadSignature(String),
    ChecksumMismatch { name: String, expected: String, actual: String },
    BadArchive(String),
    NotNewer { latest: String, current: String },
    Network(String),
    Other(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::Busy => write!(f, "Marsmelo is in the middle of a task. Update when it finishes."),
            UpdateError::Locked => write!(f, "Another update is already running."),
            UpdateError::NoAsset(m) => write!(f, "{m}"),
            UpdateError::MissingChecksum(n) => write!(f, "SHA256SUMS has no entry for {n}, so it was not installed."),
            UpdateError::Unsigned(tag) => write!(f, "{tag} is not signed, so it was not installed. Nothing was changed."),
            UpdateError::BadSignature(m) => write!(f, "{m} Nothing was installed."),
            UpdateError::ChecksumMismatch { name, .. } => {
                write!(f, "The download of {name} did not match its checksum, so it was discarded. Nothing was changed.")
            }
            UpdateError::BadArchive(m) => write!(f, "The download could not be unpacked: {m}"),
            UpdateError::NotNewer { latest, current } => write!(f, "{latest} is not newer than {current}."),
            UpdateError::Network(m) => write!(f, "Could not reach GitHub: {m}"),
            UpdateError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Where an update is, for a progress bar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Progress {
    Downloading { done: u64, total: u64 },
    Verifying,
    Installing,
    Relaunching,
}

/// The answer to "is there a newer version?".
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub current: String,
    /// The channel this answer is for.
    pub channel: Channel,
    /// You are on a prerelease build.
    pub current_is_prerelease: bool,
    /// Set on Stable when you run a beta that is newer than the newest stable release: no
    /// downgrade is offered, and this says when you will move over.
    pub note: Option<String>,
    pub latest: Option<Release>,
    /// A newer release exists.
    pub update_available: bool,
    /// ...but the person chose to skip exactly that version.
    pub skipped: bool,
    /// GitHub could not be reached; `latest` is whatever was cached.
    pub offline: bool,
    pub checked_at: i64,
}

impl Status {
    /// Should the app show the "Update available" pill on its own?
    pub fn should_notify(&self) -> bool {
        self.update_available && !self.skipped
    }
}

pub struct ApplyOptions {
    pub arch: Arch,
    /// The app bundle to replace, e.g. /Applications/Marsmelo.app.
    pub app_path: PathBuf,
    /// Replace the `marsmelo` command here too (None leaves it alone).
    pub cli_path: Option<PathBuf>,
    /// Install even if the release is not newer (reinstall).
    pub force: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Applied {
    pub version: String,
    pub app_path: PathBuf,
    pub backup: PathBuf,
    /// Some(None) = CLI updated, Some(Some(why)) = CLI left alone, None = not asked.
    pub cli: Option<Option<String>>,
}

pub struct Updater {
    dir: PathBuf,
    current: Version,
    channel: Channel,
    api_url: String,
    list_url: String,
    client: reqwest::Client,
    /// The OpenSSH public key line releases must be signed with (the compiled-in one unless a test swaps it).
    release_key: String,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Updates only come over https. Plain http is allowed for loopback only (tests, self-hosting on one machine).
pub fn check_transport(url: &str) -> Result<(), UpdateError> {
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|p| url.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/', '?'])));
    if url.starts_with("https://") || loopback {
        Ok(())
    } else {
        Err(UpdateError::Network(format!("refusing to use {url}: updates must come over https")))
    }
}

fn net<E: std::fmt::Display>(e: E) -> UpdateError {
    UpdateError::Network(e.to_string())
}

fn io<E: std::fmt::Display>(what: &str) -> impl Fn(E) -> UpdateError + '_ {
    move |e| UpdateError::Other(format!("{what}: {e}"))
}

struct LockGuard(PathBuf);
impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Updater {
    /// `dir` is where `update.json` and downloads live (the Marsmelo data folder).
    pub fn new(dir: &Path, current_version: &str) -> Result<Updater> {
        let current = release::parse_version(current_version)?;
        let (api_url, list_url) = (latest_url(), list_url());
        let is_local = |u: &str| u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost");
        let local = is_local(&api_url) || is_local(&list_url);
        let mut b = reqwest::Client::builder()
            .user_agent(format!("marsmelo-updater/{current}"))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30));
        if local {
            b = b.no_proxy();
        }
        Ok(Updater {
            dir: dir.to_path_buf(),
            current,
            channel: Channel::Stable,
            api_url,
            list_url,
            client: b.build()?,
            release_key: sign::RELEASE_PUBLIC_KEY.to_string(),
            now: Arc::new(unix_now),
        })
    }

    pub fn with_channel(mut self, channel: Channel) -> Self {
        self.channel = channel;
        self
    }

    pub fn channel(&self) -> Channel {
        self.channel
    }

    /// Replaces the Beta channel's release-list URL.
    pub fn with_list_url(mut self, url: &str) -> Self {
        self.list_url = url.to_string();
        self
    }

    pub fn with_api_url(mut self, url: &str) -> Self {
        self.api_url = url.to_string();
        self
    }

    /// Trust this OpenSSH public key line instead of the compiled-in one. For tests.
    pub fn with_release_key(mut self, key_line: &str) -> Self {
        self.release_key = key_line.to_string();
        self
    }

    pub fn with_clock(mut self, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now = now;
        self
    }

    pub fn current(&self) -> &Version {
        &self.current
    }

    pub fn state(&self) -> State {
        state::load(&self.dir)
    }

    fn status_from(&self, st: &State, offline: bool) -> Status {
        let cache = st.cache(self.channel);
        let latest = cache.latest;
        let update_available = latest.as_ref().is_some_and(|r| is_newer(&r.version, &self.current.to_string()));
        let skipped = update_available && latest.as_ref().is_some_and(|r| st.skipped.as_deref() == Some(r.version.as_str()));
        let current_is_prerelease = !self.current.pre.is_empty();
        // Stable, but running a beta that is ahead of every stable release: never downgrade by itself.
        let note = (self.channel == Channel::Stable
            && current_is_prerelease
            && latest.as_ref().and_then(|r| r.semver().ok()).is_some_and(|v| v < self.current))
        .then(|| format!("You're on a newer beta than stable; you'll move to stable when it passes v{}.", self.current));
        Status {
            current: self.current.to_string(),
            channel: self.channel,
            current_is_prerelease,
            note,
            latest,
            update_available,
            skipped,
            offline,
            checked_at: cache.last_ok,
        }
    }

    /// What we know without asking GitHub.
    pub fn cached_status(&self) -> Status {
        self.status_from(&self.state(), false)
    }

    /// Ask GitHub for the latest release.
    ///
    /// `manual = false` is for the background loop: it does nothing if the last good check was less
    /// than six hours ago, or the last failed one less than fifteen minutes ago. `manual = true`
    /// (the person pressed "Check now" or ran `marsmelo update`) always asks. Errors never
    /// surface: offline just means the cached answer with `offline: true`.
    pub async fn check(&self, manual: bool) -> Status {
        let mut st = self.state();
        let now = (self.now)();
        if !manual {
            let cache = st.cache(self.channel);
            let fresh = now - cache.last_ok < CHECK_EVERY.as_secs() as i64 && cache.last_ok > 0;
            let cooling = now - cache.last_attempt < RETRY_AFTER_FAIL.as_secs() as i64 && cache.last_attempt > cache.last_ok;
            if fresh || cooling {
                return self.status_from(&st, false);
            }
        }
        st.cache_mut(self.channel).last_attempt = now;
        let outcome = self.fetch_latest(&st).await;
        let ch = self.channel;
        let offline = match outcome {
            Ok(Fetched::Unchanged) => {
                st.cache_mut(ch).last_ok = now;
                false
            }
            Ok(Fetched::New { release, etag }) => {
                let c = st.cache_mut(ch);
                c.last_ok = now;
                c.etag = etag;
                c.latest = release;
                false
            }
            Err(_) => true,
        };
        state::save(&self.dir, &st);
        self.status_from(&st, offline)
    }

    async fn fetch_latest(&self, st: &State) -> Result<Fetched, UpdateError> {
        let cache = st.cache(self.channel);
        let url = if self.channel == Channel::Beta { &self.list_url } else { &self.api_url };
        check_transport(url)?;
        let mut req = self.client.get(url).header("Accept", "application/vnd.github+json").timeout(Duration::from_secs(20));
        // A conditional request only makes sense when we still hold the answer it refers to.
        if let (Some(etag), true) = (&cache.etag, cache.latest.is_some()) {
            req = req.header("If-None-Match", etag);
        }
        let resp = req.send().await.map_err(net)?;
        let code = resp.status();
        if code == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(Fetched::Unchanged);
        }
        if !code.is_success() {
            return Err(UpdateError::Network(format!("HTTP {code}")));
        }
        let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = resp.text().await.map_err(net)?;
        let release = match self.channel {
            Channel::Stable => Some(parse_release(&text).map_err(|e| UpdateError::Other(e.to_string()))?),
            Channel::Beta => {
                let all = parse_release_list(&text).map_err(|e| UpdateError::Other(e.to_string()))?;
                pick_for_channel(&all, Channel::Beta)
            }
        };
        Ok(Fetched::New { release, etag })
    }

    /// "Skip this version": it stops showing the pill until a newer one is released.
    pub fn skip(&self, version: &str) {
        let mut st = self.state();
        st.skipped = Some(version.trim_start_matches('v').to_string());
        state::save(&self.dir, &st);
    }

    pub fn unskip(&self) {
        let mut st = self.state();
        st.skipped = None;
        state::save(&self.dir, &st);
    }

    fn lock(&self) -> Result<LockGuard, UpdateError> {
        let _ = std::fs::create_dir_all(&self.dir);
        let p = self.dir.join("update.lock");
        if let Ok(m) = std::fs::metadata(&p)
            && m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > LOCK_STALE_SECS)
        {
            let _ = std::fs::remove_file(&p);
        }
        std::fs::OpenOptions::new().write(true).create_new(true).open(&p).map_err(|_| UpdateError::Locked)?;
        Ok(LockGuard(p))
    }

    async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, UpdateError> {
        check_transport(url)?;
        let r = self.client.get(url).timeout(Duration::from_secs(60)).send().await.map_err(net)?;
        if !r.status().is_success() {
            return Err(UpdateError::Network(format!("HTTP {} for {url}", r.status())));
        }
        Ok(r.bytes().await.map_err(net)?.to_vec())
    }

    /// Small text assets (checksums, signatures): capped so a hostile server cannot make us read forever.
    async fn get_small(&self, url: &str) -> Result<Vec<u8>, UpdateError> {
        let b = self.get_bytes(url).await?;
        if b.len() > 1 << 20 {
            return Err(UpdateError::Other(format!("{url} is too large to be a checksum file")));
        }
        Ok(b)
    }

    /// Fetch the checksum file and its signature and check the signature BEFORE the checksums are
    /// believed. Returns the parsed sums. Nothing else in an update is trusted until this passes.
    async fn fetch_signed_sums(
        &self,
        sums: &release::Asset,
        sig: &release::Asset,
        tag: &str,
    ) -> Result<std::collections::HashMap<String, String>, UpdateError> {
        let sums_bytes = self.get_small(&sums.url).await?;
        let sig_bytes = match self.get_small(&sig.url).await {
            Err(UpdateError::Network(m)) if m.starts_with("HTTP 404") => return Err(UpdateError::Unsigned(tag.to_string())),
            other => other?,
        };
        let key = sign::TrustedKey::parse(&self.release_key).map_err(|e| UpdateError::BadSignature(format!("{e}.")))?;
        key.verify(&sums_bytes, &String::from_utf8_lossy(&sig_bytes))
            .map_err(|e| UpdateError::BadSignature(format!("{e}.")))?;
        Ok(verify::parse_sums(&String::from_utf8_lossy(&sums_bytes)))
    }

    async fn download(&self, url: &str, dest: &Path, progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<(), UpdateError> {
        use tokio::io::AsyncWriteExt;
        check_transport(url)?;
        let mut r = self.client.get(url).send().await.map_err(net)?;
        if !r.status().is_success() {
            return Err(UpdateError::Network(format!("HTTP {} for {url}", r.status())));
        }
        let total = r.content_length().unwrap_or(0);
        let mut f = tokio::fs::File::create(dest).await.map_err(io("could not write the download"))?;
        let (mut done, mut last_sent) = (0u64, 0u64);
        progress(Progress::Downloading { done: 0, total });
        while let Some(chunk) = r.chunk().await.map_err(net)? {
            f.write_all(&chunk).await.map_err(io("could not write the download"))?;
            done += chunk.len() as u64;
            // About a hundred updates per download is plenty for a progress bar.
            if total == 0 || done - last_sent > total / 100 {
                progress(Progress::Downloading { done, total });
                last_sent = done;
            }
        }
        f.flush().await.map_err(io("could not write the download"))?;
        progress(Progress::Downloading { done, total: total.max(done) });
        Ok(())
    }

    /// Download, verify and install `rel`. The old app is kept as a backup until the new one has
    /// launched (see [`Updater::confirm_launch`]). Nothing is installed if a task is running, if
    /// the checksum does not match, or if the download is not the app we meant.
    ///
    /// The caller relaunches afterwards ([`install::relaunch`]).
    pub async fn apply(
        &self,
        rel: &Release,
        opts: &ApplyOptions,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<Applied, UpdateError> {
        if busy() {
            return Err(UpdateError::Busy);
        }
        // Never a downgrade, not even with `force` (which only allows reinstalling the same version).
        let current = self.current.to_string();
        if is_newer(&current, &rel.version) || (!opts.force && !is_newer(&rel.version, &current)) {
            return Err(UpdateError::NotNewer { latest: rel.version.clone(), current: self.current.to_string() });
        }
        let _lock = self.lock()?;
        let result = self.apply_locked(rel, opts, busy, progress).await;
        let mut st = self.state();
        st.last_receipt = Some(Receipt {
            at: (self.now)(),
            from: self.current.to_string(),
            to: rel.version.clone(),
            ok: result.is_ok(),
            message: match &result {
                Ok(_) => "installed".into(),
                Err(e) => e.to_string(),
            },
        });
        state::save(&self.dir, &st);
        result
    }

    async fn apply_locked(
        &self,
        rel: &Release,
        opts: &ApplyOptions,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<Applied, UpdateError> {
        if cfg!(windows) {
            return self.apply_windows(rel, opts, busy, progress).await;
        }
        let sel: Selected = select_assets(rel, opts.arch)?;
        let work = self.dir.join("updates");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(io("could not make the download folder"))?;

        verify::check_asset_name(&sel.app.name, &rel.tag)?;
        if let Some(cli) = &sel.cli {
            verify::check_asset_name(&cli.name, &rel.tag)?;
        }
        // 1. The signature on SHA256SUMS, with the key compiled into this app. 2. The archive hash.
        let sums = self.fetch_signed_sums(&sel.sums, &sel.sums_sig, &rel.tag).await?;

        let archive_path = work.join(&sel.app.name);
        self.download(&sel.app.url, &archive_path, progress).await?;
        progress(Progress::Verifying);
        if let Err(e) = verify::verify_file(&archive_path, &sel.app.name, &sums) {
            let _ = std::fs::remove_file(&archive_path);
            return Err(e);
        }

        progress(Progress::Installing);
        let stage = install::staging_path(&opts.app_path);
        let _ = std::fs::remove_dir_all(&stage);
        let kind = sel.archive;
        let (a, s) = (archive_path.clone(), stage.clone());
        let extracted = tokio::task::spawn_blocking(move || install::extract(&a, kind, &s))
            .await
            .map_err(|e| UpdateError::Other(e.to_string()))
            .and_then(|r| r);
        let new_app = match extracted.and_then(|app| install::check_bundle(&app, &rel.version).map(|_| app)) {
            Ok(app) => app,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&stage);
                return Err(e);
            }
        };

        // The last moment to change your mind: a task may have started during the download.
        if busy() {
            let _ = std::fs::remove_dir_all(&stage);
            return Err(UpdateError::Busy);
        }
        let backup = install::backup_path(&opts.app_path);
        let swapped = install::swap(&new_app, &opts.app_path, &backup);
        let _ = std::fs::remove_dir_all(&stage);
        swapped?;
        install::clear_quarantine(&opts.app_path);

        let mut st = self.state();
        st.pending = Some(Pending {
            from: self.current.to_string(),
            to: rel.version.clone(),
            app: opts.app_path.clone(),
            backup: backup.clone(),
            installed_at: (self.now)(),
            name: rel.name.clone(),
            notes: rel.body.clone(),
        });
        st.skipped = None;
        state::save(&self.dir, &st);

        // The command-line tool is a courtesy: if it cannot be updated the app update still stands.
        let cli = match (&opts.cli_path, &sel.cli) {
            (Some(dest), Some(asset)) => Some(self.update_cli(asset, dest, &sums, &work).await.err().map(|e| e.to_string())),
            (Some(_), None) => Some(Some("this release has no command-line download for your Mac".into())),
            _ => None,
        };
        let _ = std::fs::remove_dir_all(&work);
        Ok(Applied { version: rel.version.clone(), app_path: opts.app_path.clone(), backup, cli })
    }

    /// Windows: download the installer, check its SHA-256, then run it (see [`install::run_installer`]).
    /// The installer replaces the app and reopens it, so there is no backup to keep and no
    /// rollback; `backup` in the result is empty.
    async fn apply_windows(
        &self,
        rel: &Release,
        opts: &ApplyOptions,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<Applied, UpdateError> {
        let sel = release::select_windows_assets(rel)?;
        let work = self.dir.join("updates");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(io("could not make the download folder"))?;
        verify::check_asset_name(&sel.installer.name, &rel.tag)?;
        let sums = self.fetch_signed_sums(&sel.sums, &sel.sums_sig, &rel.tag).await?;
        let path = work.join(&sel.installer.name);
        self.download(&sel.installer.url, &path, progress).await?;
        progress(Progress::Verifying);
        if let Err(e) = verify::verify_file(&path, &sel.installer.name, &sums) {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        if busy() {
            return Err(UpdateError::Busy);
        }
        progress(Progress::Installing);
        install::run_installer(&path).map_err(|e| UpdateError::Other(format!("could not start the installer: {e}")))?;
        Ok(Applied { version: rel.version.clone(), app_path: opts.app_path.clone(), backup: PathBuf::new(), cli: None })
    }

    async fn update_cli(
        &self,
        asset: &release::Asset,
        dest: &Path,
        sums: &std::collections::HashMap<String, String>,
        work: &Path,
    ) -> Result<(), UpdateError> {
        let tgz = work.join(&asset.name);
        self.download(&asset.url, &tgz, &|_| {}).await?;
        verify::verify_file(&tgz, &asset.name, sums)?;
        let out = work.join("cli");
        let (t, o) = (tgz.clone(), out.clone());
        let found = tokio::task::spawn_blocking(move || -> Result<PathBuf, UpdateError> {
            std::fs::create_dir_all(&o).map_err(io("cli folder"))?;
            let ok = std::process::Command::new("/usr/bin/tar").arg("-xzf").arg(&t).arg("-C").arg(&o).status();
            if !ok.is_ok_and(|s| s.success()) {
                return Err(UpdateError::BadArchive("could not unpack the command-line tool".into()));
            }
            Ok(o.join("marsmelo"))
        })
        .await
        .map_err(|e| UpdateError::Other(e.to_string()))??;
        if !found.is_file() {
            return Err(UpdateError::BadArchive("the command-line download has no marsmelo inside".into()));
        }
        install::replace_file(&found, dest)
    }

    /// Call once the app has started and its window works. If this is the first launch of a freshly
    /// installed version, the backup is deleted and the one-time "What's new" card is returned.
    pub fn confirm_launch(&self) -> Option<WhatsNew> {
        let mut st = self.state();
        let mut card = None;
        if let Some(p) = st.pending.clone()
            && p.to == self.current.to_string()
        {
            let _ = std::fs::remove_dir_all(&p.backup);
            card = Some(WhatsNew { version: p.to.clone(), name: p.name.clone(), notes: p.notes.clone() });
            st.pending = None;
            st.whats_new = None;
            state::save(&self.dir, &st);
        }
        let _ = std::fs::remove_dir_all(self.dir.join("updates"));
        card
    }

    /// Go back to the version before the last update, while its backup still exists.
    pub fn rollback(&self) -> Result<String, UpdateError> {
        if cfg!(windows) {
            return Err(UpdateError::Other("going back a version is not available on Windows: install the older version from the releases page".into()));
        }
        let mut st = self.state();
        let p = st.pending.clone().ok_or_else(|| UpdateError::Other("there is no previous version kept".into()))?;
        install::restore(&p.app, &p.backup)?;
        install::clear_quarantine(&p.app);
        st.pending = None;
        // Do not offer the version that just failed for you again by itself.
        st.skipped = Some(p.to.clone());
        state::save(&self.dir, &st);
        Ok(p.from)
    }

    /// Leftovers of an update that was interrupted (half-downloaded files, a half-unpacked app).
    pub fn cleanup_stale(&self, app: &Path) {
        let _ = std::fs::remove_dir_all(self.dir.join("updates"));
        let _ = std::fs::remove_dir_all(install::staging_path(app));
    }
}

enum Fetched {
    Unchanged,
    New { release: Option<Release>, etag: Option<String> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_or_loopback_http() {
        for ok in ["https://api.github.com/x", "http://127.0.0.1:8080/a", "http://localhost/a", "http://[::1]:1/a"] {
            assert!(check_transport(ok).is_ok(), "{ok}");
        }
        for bad in ["http://example.com/a", "http://127.0.0.1.evil.com/a", "http://localhost.evil.com/", "ftp://x", "file:///etc/passwd", ""] {
            assert!(check_transport(bad).is_err(), "{bad}");
        }
    }
}
