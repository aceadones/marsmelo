//! Private files: the data folder is for the signed-in person only.
//!
//! On a Mac the folder is `0700` and the database, its journal files and any logs are `0600`, so
//! other accounts on the same Mac cannot read chats or step text. Windows already keeps
//! `AppData` per user, so these do nothing there.

use anyhow::Result;
use std::path::Path;

/// Make `dir` (created if missing) readable by this user only.
pub fn private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    imp::set(dir, 0o700)
}

/// Make one file readable and writable by this user only. A missing file is not an error.
pub fn private_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    imp::set(path, 0o600)
}

/// Create an empty private file if there is none, so a later writer (SQLite) inherits its mode.
pub fn create_private_file(path: &Path) -> Result<()> {
    imp::create(path)?;
    private_file(path)
}

/// `dir` itself `0700`, then every plain file inside it (one level) `0600` when its name says
/// it holds data: databases, journals and logs. Never follows symlinks.
pub fn private_data_folder(dir: &Path) -> Result<()> {
    private_dir(dir)?;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if is_data_file(&name) {
            private_file(&path)?;
        }
    }
    Ok(())
}

fn is_data_file(name: &str) -> bool {
    [".db", ".db-wal", ".db-shm", ".db-journal", ".sqlite", ".log", ".txt", ".json", ".jsonl"].iter().any(|e| name.ends_with(e))
}

/// The permission bits of a path, for tests and diagnostics (`None` where there are none).
pub fn mode_of(path: &Path) -> Option<u32> {
    imp::mode(path)
}

#[cfg(unix)]
mod imp {
    use anyhow::{Context, Result};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    pub fn set(path: &Path, mode: u32) -> Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).with_context(|| format!("setting permissions on {}", path.display()))
    }
    pub fn create(path: &Path) -> Result<()> {
        if path.exists() {
            return Ok(());
        }
        std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(path).with_context(|| format!("creating {}", path.display()))?;
        Ok(())
    }
    pub fn mode(path: &Path) -> Option<u32> {
        std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777)
    }
}

#[cfg(not(unix))]
mod imp {
    use anyhow::Result;
    use std::path::Path;

    pub fn set(_: &Path, _: u32) -> Result<()> {
        Ok(())
    }
    pub fn create(path: &Path) -> Result<()> {
        if !path.exists() {
            std::fs::File::create(path)?;
        }
        Ok(())
    }
    pub fn mode(_: &Path) -> Option<u32> {
        None
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mm-fsperm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_folder_is_private_and_data_files_too() {
        let d = tmp("a");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("marsmelo.db"), b"x").unwrap();
        std::fs::write(d.join("marsmelo.db-wal"), b"x").unwrap();
        std::fs::write(d.join("run.log"), b"x").unwrap();
        std::fs::write(d.join("logo.png"), b"x").unwrap();
        private_data_folder(&d).unwrap();
        assert_eq!(mode_of(&d), Some(0o700));
        assert_eq!(mode_of(&d.join("marsmelo.db")), Some(0o600));
        assert_eq!(mode_of(&d.join("marsmelo.db-wal")), Some(0o600));
        assert_eq!(mode_of(&d.join("run.log")), Some(0o600));
        assert_ne!(mode_of(&d.join("logo.png")), Some(0o600), "only data files are touched");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_new_private_file_is_created_0600_and_symlinks_are_left_alone() {
        let d = tmp("b");
        private_dir(&d).unwrap();
        create_private_file(&d.join("new.db")).unwrap();
        assert_eq!(mode_of(&d.join("new.db")), Some(0o600));
        let target = d.join("target.log");
        std::fs::write(&target, b"x").unwrap();
        std::os::unix::fs::symlink(&target, d.join("link.log")).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode_for_test(0o644)).unwrap();
        private_data_folder(&d).unwrap();
        assert_eq!(mode_of(&target), Some(0o600), "the real file is handled as a file");
        assert!(private_file(&d.join("missing.db")).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    trait FromModeForTest {
        fn from_mode_for_test(mode: u32) -> std::fs::Permissions;
    }
    impl FromModeForTest for std::fs::Permissions {
        fn from_mode_for_test(mode: u32) -> std::fs::Permissions {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(mode)
        }
    }
}
