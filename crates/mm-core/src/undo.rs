//! Real undo, only where it is true: a file the Finder bridge moved to the Trash can be
//! put back. Nothing else is ever offered an Undo link.

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Untrash {
    pub kind: String,
    /// Where the file lived before.
    pub path: String,
    /// Size in bytes for a file (None for a folder); used to find the right item in the Trash.
    pub size: Option<u64>,
}

/// Is this bridge call "move a file to the Trash"?
pub fn is_trash_call(app: &str, action: &str) -> bool {
    app.eq_ignore_ascii_case("finder") && matches!(action, "trash" | "move_to_trash" | "delete")
}

fn expand(p: &str) -> Option<PathBuf> {
    let p = p.trim();
    let full = if p == "~" {
        std::env::var("HOME").ok()?
    } else if let Some(r) = p.strip_prefix("~/") {
        format!("{}/{r}", std::env::var("HOME").ok()?)
    } else {
        p.to_string()
    };
    full.starts_with('/').then(|| PathBuf::from(full))
}

/// The undo record for trashing `path`, taken just before the move. `None` when the
/// file is not there to be put back later.
pub fn untrash_record(path: &str) -> Option<String> {
    let p = expand(path)?;
    let md = std::fs::symlink_metadata(&p).ok()?;
    let rec = Untrash { kind: "untrash".into(), path: p.to_string_lossy().into(), size: md.is_file().then_some(md.len()) };
    serde_json::to_string(&rec).ok()
}

/// Names the Finder may have given the file inside the Trash: the same name, or the name
/// with a number or time added before the extension when the Trash already had one.
fn trash_name_matches(orig: &str, candidate: &str) -> bool {
    if orig == candidate {
        return true;
    }
    let (stem, ext) = match orig.rfind('.') {
        Some(i) if i > 0 => (&orig[..i], &orig[i..]),
        _ => (orig, ""),
    };
    candidate.len() > stem.len() + ext.len()
        && candidate.starts_with(&format!("{stem} "))
        && candidate.ends_with(ext)
}

/// Put a trashed item back where it was. `trash` is the Trash folder (`~/.Trash`).
/// Returns the restored path. Fails with a plain reason when it cannot be done safely.
pub fn restore(undo_json: &str, trash: &Path) -> Result<String> {
    let rec: Untrash = serde_json::from_str(undo_json).map_err(|_| anyhow!("This step has no undo"))?;
    if rec.kind != "untrash" {
        bail!("This step has no undo");
    }
    let orig = PathBuf::from(&rec.path);
    if !orig.is_absolute() {
        bail!("The original location is not known");
    }
    if std::fs::symlink_metadata(&orig).is_ok() {
        bail!("Something already exists at {}", orig.display());
    }
    let name = orig.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow!("The original name is not known"))?;
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    for e in std::fs::read_dir(trash).map_err(|_| anyhow!("Could not open the Trash"))?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !trash_name_matches(name, &n) {
            continue;
        }
        let Ok(md) = e.metadata() else { continue };
        let size_ok = match rec.size {
            Some(s) => md.is_file() && md.len() == s,
            None => md.is_dir(),
        };
        if size_ok {
            found.push((md.modified().unwrap_or(std::time::UNIX_EPOCH), e.path()));
        }
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    let (_, src) = found.into_iter().next().ok_or_else(|| anyhow!("It is no longer in the Trash"))?;
    if let Some(parent) = orig.parent()
        && !parent.exists()
    {
        bail!("The folder {} no longer exists", parent.display());
    }
    std::fs::rename(&src, &orig).map_err(|e| anyhow!("Could not move it back: {e}"))?;
    Ok(orig.to_string_lossy().into())
}

/// The current user's Trash folder.
pub fn user_trash() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(|h| Path::new(&h).join(".Trash"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-undo-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_finder_trash_is_a_trash_call() {
        assert!(is_trash_call("Finder", "trash"));
        assert!(is_trash_call("finder", "move_to_trash"));
        assert!(!is_trash_call("finder", "open"));
        assert!(!is_trash_call("mail", "trash"));
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
    fn record_needs_the_file_to_exist() {
        let d = tmp("rec");
        assert!(untrash_record(d.join("nope.txt").to_str().unwrap()).is_none());
        assert!(untrash_record("relative/file.txt").is_none());
        let f = d.join("a.txt");
        std::fs::write(&f, b"hello").unwrap();
        let r: Untrash = serde_json::from_str(&untrash_record(f.to_str().unwrap()).unwrap()).unwrap();
        assert_eq!(r.size, Some(5));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
    fn put_back_moves_the_file_home() {
        let d = tmp("back");
        let (home, trash) = (d.join("home"), d.join("trash"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&trash).unwrap();
        let f = home.join("a.txt");
        std::fs::write(&f, b"hello").unwrap();
        let rec = untrash_record(f.to_str().unwrap()).unwrap();
        std::fs::rename(&f, trash.join("a 14.32.05.txt")).unwrap(); // Finder renamed it
        assert_eq!(restore(&rec, &trash).unwrap(), f.to_string_lossy());
        assert_eq!(std::fs::read(&f).unwrap(), b"hello");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
    fn put_back_refuses_unsafe_cases() {
        let d = tmp("refuse");
        let (home, trash) = (d.join("home"), d.join("trash"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&trash).unwrap();
        let f = home.join("a.txt");
        std::fs::write(&f, b"hello").unwrap();
        let rec = untrash_record(f.to_str().unwrap()).unwrap();
        // Still at home: never overwrite.
        assert!(restore(&rec, &trash).unwrap_err().to_string().contains("already exists"));
        // Gone from the Trash.
        std::fs::remove_file(&f).unwrap();
        assert!(restore(&rec, &trash).unwrap_err().to_string().contains("no longer in the Trash"));
        // Same name but a different file (other size) is not ours.
        std::fs::write(trash.join("a.txt"), b"another file entirely").unwrap();
        assert!(restore(&rec, &trash).is_err());
        // Garbage records are not undoable.
        assert!(restore("{}", &trash).is_err());
        assert!(restore(r#"{"kind":"typed","path":"/x","size":null}"#, &trash).is_err());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn trash_names_match_finder_renames() {
        assert!(trash_name_matches("a.txt", "a.txt"));
        assert!(trash_name_matches("a.txt", "a 2.txt"));
        assert!(trash_name_matches("notes", "notes 10.31.07"));
        assert!(!trash_name_matches("a.txt", "ab.txt"));
        assert!(!trash_name_matches("a.txt", "a 2.png"));
    }
}
