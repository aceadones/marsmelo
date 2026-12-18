//! Restart-safe removal of Marsmelo's local data.

use anyhow::{Context, Result, bail};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MARKER: &str = "reset.pending";
const STORE_LOCK: &str = ".runtime.lock";
const WEBVIEW_ID: &str = "app.marsmelo.desktop";

pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .context("Could not find your home folder")
}

/// Require a real, dedicated Marsmelo directory. In particular, a symlink used
/// as MARSMELO_DATA is never a valid reset target.
pub fn checked_data_dir(data: &Path, home: &Path) -> Result<PathBuf> {
    let data: PathBuf = data.components().collect();
    let resolved = data.canonicalize()?;
    let home = home.canonicalize()?;
    // A home directory with "Marsmelo" in its name does not make every
    // folder under it a Marsmelo data folder.
    let dedicated = resolved.strip_prefix(&home).unwrap_or(&resolved);
    let named = dedicated
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("Marsmelo"))
        || dedicated.file_name().is_some_and(|name| {
            name.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("marsmelo-")
        });
    // Also refuse an install directory even if its name passes the data-folder check.
    let cli = if cfg!(windows) {
        home.join("AppData/Local/Marsmelo/bin/marsmelo.exe")
    } else {
        home.join(".local/bin/marsmelo")
    };
    let contains_program = [std::env::current_exe().ok(), Some(cli)]
        .into_iter()
        .flatten()
        .filter_map(|p| p.canonicalize().ok())
        .any(|p| p.starts_with(&resolved));
    if !fs::symlink_metadata(&data)?.is_dir()
        || resolved.parent().is_none()
        || home.starts_with(&resolved)
        || !named
        || contains_program
    {
        bail!("Refusing to delete data outside a dedicated Marsmelo folder");
    }
    Ok(resolved)
}

fn store_lock(data: &Path) -> Result<File> {
    let path = data.join(STORE_LOCK);
    loop {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => return Ok(File::open(&path)?),
            Ok(_) => bail!("Invalid Marsmelo data lock"),
            Err(e) if e.kind() == ErrorKind::NotFound => match File::create_new(&path) {
                Ok(file) => return Ok(file),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            },
            Err(e) => return Err(e.into()),
        }
    }
}

/// A Runtime holds this shared lock for as long as its SQLite connection lives.
/// The reset marker is checked again under the lock to close the startup race.
pub fn lock_runtime(data: &Path) -> Result<File> {
    let lock = store_lock(data)?;
    lock.lock_shared()?;
    if has_pending(data)? {
        bail!("Marsmelo has a pending reset. Open the desktop app to finish it.");
    }
    Ok(lock)
}

/// No Runtime may still be using the database when it is removed.
pub fn lock_for_wipe(data: &Path) -> Result<File> {
    let lock = store_lock(data)?;
    let start = std::time::Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock)
                if start.elapsed() < std::time::Duration::from_secs(1) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(fs::TryLockError::WouldBlock) => {
                bail!("Another Marsmelo process is using the data. Quit it and retry")
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Create the marker without opening an existing file or following a link.
/// Keep the returned handle locked until the old process exits, since the
/// restart may launch the successor before the old process has fully exited.
pub fn prepare(confirm: &str, data: &Path, home: &Path) -> Result<File> {
    if !confirm.trim().eq_ignore_ascii_case("delete") {
        bail!("Type delete to confirm");
    }
    let data = checked_data_dir(data, home)?;
    let path = data.join(MARKER);
    let marker = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    let sync = || -> std::io::Result<()> {
        marker.lock()?;
        marker.sync_all()?;
        #[cfg(unix)]
        File::open(&data)?.sync_all()?;
        Ok(())
    };
    if let Err(e) = sync() {
        drop(marker);
        fs::remove_file(path).context("Could not cancel the reset marker")?;
        return Err(e.into());
    }
    Ok(marker)
}

/// Remove an entry itself. remove_dir_all does not traverse symlinks.
fn remove_entry(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        #[cfg(windows)]
        Ok(meta) if std::os::windows::fs::FileTypeExt::is_symlink_dir(&meta.file_type()) => {
            fs::remove_dir(path)?
        }
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
        Ok(_) => fs::remove_file(path)?,
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

/// Only delete the app's own WebView directories, never follow a redirected
/// ancestor. A symlink at the final entry is unlinked instead.
fn remove_webview_at(base: &Path, relative: &Path) -> Result<()> {
    let mut current = base.canonicalize()?;
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        if parts.peek().is_none() {
            return remove_entry(&current);
        }
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => (),
            Ok(_) => bail!("Refusing to follow a redirected webview folder"),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub fn wipe_webview(home: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"));
        if local.exists() {
            remove_webview_at(&local, Path::new(WEBVIEW_ID))?;
        }
    }
    #[cfg(not(windows))]
    {
        remove_webview_at(home, &Path::new("Library/WebKit").join(WEBVIEW_ID))?;
        remove_webview_at(home, &Path::new("Library/Caches").join(WEBVIEW_ID))?;
    }
    Ok(())
}

/// A failed reset must be visible in a Windows GUI launch before the WebView exists.
#[cfg(windows)]
pub fn report_startup_error(message: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;
    let message: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "Reset incomplete"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// A marker may be absent even when the data folder is new.
pub fn has_pending(data: &Path) -> Result<bool> {
    match fs::symlink_metadata(data.join(MARKER)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => bail!("Invalid reset marker"),
        Err(e) => Err(e.into()),
    }
}

/// Run before opening SQLite or constructing a WebView. The marker is removed
/// only when every step succeeds, so an interrupted reset can be retried.
pub fn finish_pending(
    data: &Path,
    home: &Path,
    wipe_secrets: impl FnOnce() -> Result<()>,
    wipe_webview: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    if !has_pending(data)? {
        return Ok(false);
    }
    let data = checked_data_dir(data, home)?;
    let marker = match OpenOptions::new()
        .read(true)
        .write(true)
        .open(data.join(MARKER))
    {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    marker.lock()?;
    // Another launch may have finished while we waited for the lock.
    if !data.join(MARKER).try_exists()? {
        return Ok(false);
    }
    let _store_lock = lock_for_wipe(&data)?;
    wipe_secrets().context("Could not remove saved keys and tokens")?;
    wipe_webview().context("Could not remove webview data")?;
    for entry in fs::read_dir(&data)? {
        let entry = entry?;
        // The empty coordination file also exists in a brand-new installation.
        // Keep its inode so a waiting process cannot acquire a stale lock.
        if entry.file_name() != MARKER && entry.file_name() != STORE_LOCK {
            remove_entry(&entry.path())
                .with_context(|| format!("Could not remove {}", entry.path().display()))?;
        }
    }
    #[cfg(unix)]
    File::open(&data)?.sync_all()?;
    fs::remove_file(data.join(MARKER))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_and_retry() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let data = home.join("Marsmelo");
        let other = home.join("other");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(data.join("marsmelo.db"), "db").unwrap();
        fs::write(other.join("keep"), "keep").unwrap();
        assert!(prepare("yes", &data, home).is_err());
        assert!(data.join("marsmelo.db").exists());
        assert!(!data.join(MARKER).exists());
        assert!(checked_data_dir(home, home).is_err());
        assert!(checked_data_dir(Path::new("/"), home).is_err());
        assert!(checked_data_dir(&other, home).is_err());
        let worktree = home.join("Marsmelo-wt/beta");
        fs::create_dir_all(&worktree).unwrap();
        assert!(checked_data_dir(&worktree, home).is_err());
        let named_home = home.join("Marsmelo-home");
        fs::create_dir_all(named_home.join("Documents")).unwrap();
        assert!(checked_data_dir(&named_home.join("Documents"), &named_home).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, data.join("link")).unwrap();
            std::os::unix::fs::symlink(&data, home.join("redirect")).unwrap();
            assert!(checked_data_dir(&home.join("redirect"), home).is_err());
        }
        drop(prepare(" DELETE ", &data, home).unwrap());
        assert!(finish_pending(&data, home, || bail!("fake failure"), || Ok(())).is_err());
        assert!(data.join(MARKER).exists());
        assert!(data.join("marsmelo.db").exists());
        assert!(finish_pending(&data, home, || Ok(()), || bail!("fake cache failure")).is_err());
        assert!(data.join(MARKER).exists());
        fs::remove_file(data.join("marsmelo.db")).unwrap(); // simulate an interrupted partial wipe
        fs::create_dir(data.join("skills")).unwrap();
        fs::write(data.join("skills/custom.md"), "custom").unwrap();
        assert!(finish_pending(&data, home, || Ok(()), || Ok(())).unwrap());
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
        assert_eq!(fs::metadata(data.join(STORE_LOCK)).unwrap().len(), 0);
        assert!(other.join("keep").exists());
        assert!(!finish_pending(&data, home, || panic!(), || panic!()).unwrap());
    }

    #[test]
    fn a_live_store_blocks_the_wipe() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Marsmelo");
        fs::create_dir(&data).unwrap();
        let store = lock_runtime(&data).unwrap();
        fs::write(data.join("marsmelo.db"), "db").unwrap();
        drop(prepare("delete", &data, temp.path()).unwrap());
        assert!(
            finish_pending(
                &data,
                temp.path(),
                || panic!("secrets must stay"),
                || panic!("cache must stay")
            )
            .is_err()
        );
        assert!(data.join("marsmelo.db").exists());
        assert!(has_pending(&data).unwrap());
        drop(store);
        assert!(finish_pending(&data, temp.path(), || Ok(()), || Ok(())).unwrap());
        assert!(!data.join("marsmelo.db").exists());
        assert!(lock_runtime(&data).is_ok());
    }

    #[test]
    fn pending_reset_waits_for_previous_process_lock() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Marsmelo");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("marsmelo.db"), "db").unwrap();
        let marker = prepare("delete", &data, temp.path()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let data_copy = data.clone();
        let home = temp.path().to_owned();
        let worker = std::thread::spawn(move || {
            finish_pending(
                &data_copy,
                &home,
                || {
                    tx.send(()).unwrap();
                    Ok(())
                },
                || Ok(()),
            )
            .unwrap()
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(50))
                .is_err()
        );
        assert!(data.join("marsmelo.db").exists());
        drop(marker);
        assert!(worker.join().unwrap());
        assert!(!data.join("marsmelo.db").exists());
    }

    #[test]
    fn webview_wipe_is_scoped() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let webkit = home.join("Library/WebKit");
        fs::create_dir_all(webkit.join(WEBVIEW_ID)).unwrap();
        fs::create_dir_all(webkit.join("other-app")).unwrap();
        remove_webview_at(home, &Path::new("Library/WebKit").join(WEBVIEW_ID)).unwrap();
        assert!(!webkit.join(WEBVIEW_ID).exists());
        assert!(webkit.join("other-app").exists());
    }
}
