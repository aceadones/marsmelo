//! Update bookkeeping, kept in `<data dir>/update.json`. A broken file is treated as empty.

use crate::release::Release;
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Last successful check (unix seconds).
    pub last_ok: i64,
    /// Last attempt, successful or not.
    pub last_attempt: i64,
    pub etag: Option<String>,
    pub latest: Option<Release>,
    /// The version the person chose to skip.
    pub skipped: Option<String>,
    pub pending: Option<Pending>,
    pub whats_new: Option<WhatsNew>,
    pub last_receipt: Option<Receipt>,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("update.json")
}

pub fn load(dir: &Path) -> State {
    std::fs::read_to_string(path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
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
