//! Update bookkeeping, kept in `<data dir>/update.json`. A broken file is treated as empty.

use crate::release::{Channel, Release};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// An installed update whose backup is kept until the new version has launched.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
    pub app: PathBuf,
    pub backup: PathBuf,
    pub installed_at: i64,
    pub name: String,
    pub notes: String,
}

/// The one-time "What's new" card shown after an update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhatsNew {
    pub version: String,
    pub name: String,
    pub notes: String,
}

/// What the last update attempt did, like a receipt: handy when something went wrong.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub at: i64,
    pub from: String,
    pub to: String,
    pub ok: bool,
    pub message: String,
}

/// What the last check of one channel found. Kept apart so Stable's ETag is never sent to the
/// Beta list endpoint (or the other way round).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelCache {
    /// Last successful check of this channel (unix seconds).
    pub last_ok: i64,
    /// Last attempt, successful or not.
    pub last_attempt: i64,
    pub etag: Option<String>,
    pub latest: Option<Release>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Per channel, keyed `stable` / `beta`.
    pub channels: std::collections::BTreeMap<String, ChannelCache>,
    // Before channels existed these three lived at the top level (they were Stable's). Read once, moved
    // into `channels["stable"]` by `load`, never written again.
    #[serde(skip_serializing)]
    last_ok: i64,
    #[serde(skip_serializing)]
    etag: Option<String>,
    #[serde(skip_serializing)]
    latest: Option<Release>,
    /// The version the person chose to skip.
    pub skipped: Option<String>,
    pub pending: Option<Pending>,
    pub whats_new: Option<WhatsNew>,
    pub last_receipt: Option<Receipt>,
}

impl State {
    pub fn cache(&self, ch: Channel) -> ChannelCache {
        self.channels.get(ch.as_str()).cloned().unwrap_or_default()
    }
    pub fn cache_mut(&mut self, ch: Channel) -> &mut ChannelCache {
        self.channels.entry(ch.as_str().to_string()).or_default()
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("update.json")
}

pub fn load(dir: &Path) -> State {
    let mut st: State =
        std::fs::read_to_string(path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if (st.latest.is_some() || st.last_ok != 0) && !st.channels.contains_key("stable") {
        let (ok, etag, latest) = (st.last_ok, st.etag.take(), st.latest.take());
        let c = st.cache_mut(Channel::Stable);
        c.last_ok = ok;
        c.etag = etag;
        c.latest = latest;
    }
    st.last_ok = 0;
    st.etag = None;
    st.latest = None;
    st
}

pub fn save(dir: &Path, st: &State) {
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join("update.json.tmp");
    if let Ok(s) = serde_json::to_string_pretty(st)
        && std::fs::write(&tmp, s).is_ok()
    {
        let _ = std::fs::rename(&tmp, path(dir));
    }
}
