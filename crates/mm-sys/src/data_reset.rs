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

const SENTINEL: &str = ".marsmelo-data";

pub fn random_nonce() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(value: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn private_create(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

/// Enroll only an empty, dedicated directory. Existing profiles continue to work,
/// but destructive operations require explicit migration to an enrolled directory.
pub fn initialize_data_dir(data: &Path) -> Result<()> {
    if !data.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(data)?;
    }
    if !fs::symlink_metadata(data)?.is_dir() {
        bail!("Invalid Marsmelo data directory");
    }
    if fs::read_dir(data)?.next().is_none() {
        crate::fsperm::private_dir(data)?;
        use std::io::Write;
        match private_create(&data.join(SENTINEL)) {
            Ok(mut file) => { file.write_all(random_nonce().as_bytes())?; file.sync_all()?; }
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::AlreadyExists) => (),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn valid_nonce(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn open_private(path: &Path, write: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() { bail!("Invalid Marsmelo identity file"); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
            bail!("Insecure Marsmelo identity file");
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { bail!("Invalid Marsmelo reparse point"); }
    }
    Ok(file)
}

fn read_small(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = open_private(path, false)?;
    let mut value = String::new();
    file.take(129).read_to_string(&mut value)?;
    Ok(value)
}

pub fn data_identity(data: &Path) -> Result<String> {
    let identity = read_small(&data.join(SENTINEL))?;
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(data)?;
        format!("{identity}:{}:{}", meta.dev(), meta.ino())
    };
    if !valid_nonce(identity.split(':').next().unwrap_or_default()) { bail!("Unrecognized Marsmelo data directory"); }
    Ok(identity)
}

fn reset_digest(data: &Path, nonce: &str) -> Result<String> {
    Ok(digest(&format!("{}:{nonce}", data_identity(data)?)))
}

/// Verify a marker's open file identity before removing it.
fn remove_marker(data: &Path, marker: &File, lock: &File) -> Result<()> {
    recheck_lock(data, lock)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let actual = rustix::fs::statat(lock, MARKER, rustix::fs::AtFlags::SYMLINK_NOFOLLOW)?;
        let held = marker.metadata()?;
        if actual.st_ino as u64 != held.ino() || actual.st_dev as u64 != held.dev() { bail!("Reset marker was replaced"); }
        rustix::fs::unlinkat(lock, MARKER, rustix::fs::AtFlags::empty())?;
    }
    #[cfg(not(unix))]
    { let _ = marker; fs::remove_file(data.join(MARKER))?; }
    Ok(())
}

/// Require an enrolled, real data directory, never a directory name alone.
fn checked_root(data: &Path, home: &Path) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        let absolute = if data.is_absolute() { data.to_path_buf() } else { std::env::current_dir()?.join(data) };
        for ancestor in absolute.ancestors() {
            if fs::symlink_metadata(ancestor)?.file_type().is_symlink() {
                #[cfg(target_os = "macos")]
                if matches!(ancestor.to_str(), Some("/var" | "/tmp")) && ancestor.canonicalize()? == Path::new("/private").join(ancestor.file_name().unwrap()) { continue; }
                bail!("Refusing a redirected Marsmelo data directory");
            }
        }
        if absolute.components().any(|c| matches!(c, std::path::Component::ParentDir)) { bail!("Invalid parent component in Marsmelo data path"); }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let absolute = if data.is_absolute() { data.to_path_buf() } else { std::env::current_dir()?.join(data) };
        for ancestor in absolute.ancestors() {
            if fs::symlink_metadata(ancestor)?.file_attributes() & 0x400 != 0 { bail!("Refusing a redirected Marsmelo data directory"); }
        }
    }
    let resolved = data.canonicalize()?;
    let home = home.canonicalize()?;
    let contains_program = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).is_some_and(|p| p.starts_with(&resolved));
    if !fs::symlink_metadata(data)?.is_dir() || resolved.parent().is_none() || home.starts_with(&resolved) || contains_program {
        bail!("Refusing to delete data outside a dedicated Marsmelo folder");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&resolved)?;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
            bail!("Marsmelo data directory must be private");
        }
    }
    Ok(resolved)
}

pub fn checked_data_dir(data: &Path, home: &Path) -> Result<PathBuf> {
    let resolved = checked_root(data, home)?;
    if !valid_nonce(&read_small(&resolved.join(SENTINEL))?) { bail!("Unrecognized Marsmelo data directory"); }
    Ok(resolved)
}

/// Upgrade a legacy profile only at the exact, built-in data path, with its original
/// SQLite database and coordination file. Custom nonempty roots require migration.
pub fn enroll_legacy_default(data: &Path, home: &Path, lock: &DataLock) -> Result<()> {
    use std::io::{Read, Write};
    if data != home.join("Library/Application Support/Marsmelo") || data.join(SENTINEL).exists() { return Ok(()); }
    let data = checked_root(data, home)?;
    recheck_lock(&data, lock)?;
    let mut header = [0u8; 16];
    let db = data.join("marsmelo.db");
    if !fs::symlink_metadata(&db)?.is_file() { bail!("Invalid legacy Marsmelo database"); }
    File::open(db)?.read_exact(&mut header)?;
    if &header != b"SQLite format 3\0" { bail!("Unrecognized legacy Marsmelo database"); }
    match private_create(&data.join(SENTINEL)) {
        Ok(mut file) => { file.write_all(random_nonce().as_bytes())?; file.sync_all()?; }
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::AlreadyExists) => (),
        Err(e) => return Err(e),
    }
    Ok(())
}

pub struct DataLock {
    root: File,
    #[cfg(unix)]
    _legacy: File,
    first: bool,
}

impl DataLock {
    /// True when no other Marsmelo process had this data open at the moment it was opened.
    pub fn is_first(&self) -> bool { self.first }
}

impl std::ops::Deref for DataLock {
    type Target = File;
    fn deref(&self) -> &File { &self.root }
}

fn store_lock(data: &Path) -> Result<File> {
    // On Unix the directory inode is the coordination object: unlinking a
    // lock file cannot create a second independent lock on the same tree.
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, open, openat};
        let absolute = data.canonicalize()?;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW;
        let mut dir = open("/", flags, Mode::empty())?;
        for component in absolute.components() {
            if let std::path::Component::Normal(name) = component { dir = openat(&dir, name, flags, Mode::empty())?; }
        }
        Ok(File::from(dir))
    }
    #[cfg(not(unix))]
    {
        let path = data.join(STORE_LOCK);
        match private_create(&path) {
            Ok(file) => Ok(file),
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::AlreadyExists) => {
                if !fs::symlink_metadata(&path)?.is_file() { bail!("Invalid Marsmelo data lock"); }
                Ok(OpenOptions::new().read(true).write(true).open(path)?)
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(unix)]
fn legacy_lock(data: &Path) -> Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, MetadataExt};
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32).open(data.join(STORE_LOCK))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != rustix::process::geteuid().as_raw() || meta.nlink() != 1 { bail!("Invalid legacy Marsmelo lock"); }
    Ok(file)
}

/// Whether nobody holds `file`. The exclusive lock is let go at once: turning it
/// into a shared one in place is not defined on every system.
fn unheld(file: &File) -> bool {
    file.try_lock().is_ok() && file.unlock().is_ok()
}

pub fn lock_runtime(data: &Path) -> Result<DataLock> {
    let root = store_lock(data)?;
    let mut first = unheld(&root);
    root.lock_shared()?;
    recheck_lock(data, &root)?;
    #[cfg(unix)]
    let legacy = { let file = legacy_lock(data)?; first &= unheld(&file); file.lock_shared()?; file };
    #[cfg(not(unix))]
    { first &= true; }
    if has_pending(data)? { bail!("Marsmelo has a pending reset. Open the desktop app to finish it."); }
    Ok(DataLock { root, #[cfg(unix)] _legacy: legacy, first })
}

pub fn recheck_lock(data: &Path, lock: &File) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (current, held) = (fs::symlink_metadata(data)?, lock.metadata()?);
        if !current.is_dir() || (current.dev(), current.ino()) != (held.dev(), held.ino()) { bail!("Marsmelo data directory changed"); }
    }
    #[cfg(not(unix))]
    { let _ = (data, lock); }
    Ok(())
}

fn exclusive_lock(file: &File) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < std::time::Duration::from_secs(3) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(fs::TryLockError::WouldBlock) => bail!("Another Marsmelo process is using the data. Quit it and retry"),
            Err(e) => return Err(e.into()),
        }
    }
}

pub fn lock_for_wipe(data: &Path) -> Result<DataLock> {
    let root = store_lock(data)?;
    exclusive_lock(&root)?;
    recheck_lock(data, &root)?;
    #[cfg(unix)]
    let legacy = { let file = legacy_lock(data)?; exclusive_lock(&file)?; file };
    recheck_lock(data, &root)?;
    Ok(DataLock { root, #[cfg(unix)] _legacy: legacy, first: true })
}

pub struct ResetIntent {
    pub marker: File,
    pub nonce: String,
}

/// Persist only a digest; the random authorization stays with the launching process.
pub fn prepare(confirm: &str, data: &Path, home: &Path) -> Result<ResetIntent> {
    use std::io::Write;
    if !confirm.trim().eq_ignore_ascii_case("delete") { bail!("Type delete to confirm"); }
    let data = checked_data_dir(data, home)?;
    let nonce = random_nonce();
    let mut marker = private_create(&data.join(MARKER))?;
    marker.lock()?;
    marker.write_all(reset_digest(&data, &nonce)?.as_bytes())?;
    marker.sync_all()?;
    Ok(ResetIntent { marker, nonce })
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

/// A failed start must be visible in a Windows GUI launch before the WebView exists.
#[cfg(windows)]
pub fn startup_alert(title: &str, message: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    use windows::core::PCWSTR;
    let message: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = title
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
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

/// Delete only entries within the locked directory. Keep enrollment and the
/// coordination inode so a waiting runtime cannot acquire a stale lock.
pub fn wipe_data(data: &Path, lock: &File) -> Result<()> {
    recheck_lock(data, lock)?;
    #[cfg(unix)]
    {
        use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat, unlinkat};
        fn remove_children(dir: &File, root: bool, device: u64) -> Result<()> {
            for entry in Dir::read_from(dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let bytes = name.to_bytes();
                if bytes == b"." || bytes == b".." || (root && [SENTINEL.as_bytes(), STORE_LOCK.as_bytes(), MARKER.as_bytes()].contains(&bytes)) { continue; }
                let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
                if stat.st_dev as u64 != device { bail!("Refusing to cross filesystem boundary"); }
                if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
                    let child = File::from(openat(dir, name, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW, Mode::empty())?);
                    use std::os::unix::fs::MetadataExt;
                    let metadata = child.metadata()?;
                    if metadata.dev() != device || metadata.ino() != stat.st_ino as u64 { bail!("Data entry changed during reset"); }
                    remove_children(&child, false, device)?;
                    let current = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    if current.st_ino != stat.st_ino || current.st_dev != stat.st_dev { bail!("Data entry changed during reset"); }
                    unlinkat(dir, name, AtFlags::REMOVEDIR)?;
                } else {
                    unlinkat(dir, name, AtFlags::empty())?;
                }
            }
            Ok(())
        }
        use std::os::unix::fs::MetadataExt;
        remove_children(lock, true, lock.metadata()?.dev())?;
    }
    #[cfg(not(unix))]
    for entry in fs::read_dir(data)? {
        let entry = entry?;
        if ![SENTINEL, STORE_LOCK, MARKER].iter().any(|n| entry.file_name() == *n) { remove_entry(&entry.path())?; }
    }
    Ok(())
}

pub fn finish_pending(
    data: &Path,
    home: &Path,
    nonce: &str,
    confirm: impl FnOnce(&Path) -> bool,
    wipe_secrets: impl FnOnce() -> Result<()>,
    wipe_webview: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    if !has_pending(data)? { return Ok(false); }
    let data = checked_data_dir(data, home)?;
    if !valid_nonce(nonce) || read_small(&data.join(MARKER))? != reset_digest(&data, nonce)? { bail!("Reset has no authenticated intent"); }
    let marker = open_private(&data.join(MARKER), true)?;
    marker.lock()?;
    let lock = lock_for_wipe(&data)?;
    let identity = data_identity(&data)?;
    let approved = confirm(&data);
    recheck_lock(&data, &lock)?;
    if data_identity(&data)? != identity || read_small(&data.join(MARKER))? != reset_digest(&data, nonce)? { bail!("Reset intent changed"); }
    if !approved { remove_marker(&data, &marker, &lock)?; return Ok(false); }
    wipe_secrets().context("Could not remove saved keys and tokens")?;
    wipe_webview().context("Could not remove webview data")?;
    wipe_data(&data, &lock)?;
    remove_marker(&data, &marker, &lock)?;
    Ok(true)
}

/// Discard an interrupted or unauthenticated reset after native consent; no data is wiped.
pub fn discard_pending(data: &Path, home: &Path, confirm: impl FnOnce(&Path) -> bool) -> Result<()> {
    let data = checked_data_dir(data, home)?;
    let marker = open_private(&data.join(MARKER), true)?;
    marker.lock()?;
    let lock = lock_for_wipe(&data)?;
    if !confirm(&data) { bail!("Pending reset was left in place"); }
    remove_marker(&data, &marker, &lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planted_marker_and_unenrolled_directory_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Marsmelo");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("keep"), "keep").unwrap();
        assert!(checked_data_dir(&data, temp.path()).is_err());
        let enrolled = temp.path().join("profile");
        initialize_data_dir(&enrolled).unwrap();
        fs::write(enrolled.join(MARKER), "planted").unwrap();
        assert!(finish_pending(&enrolled, temp.path(), "", |_| panic!(), || panic!(), || panic!()).is_err());
        assert!(data.join("keep").exists());
    }

    #[test]
    fn authenticated_reset_requires_confirmation_and_rechecks_identity() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        initialize_data_dir(&data).unwrap();
        fs::write(data.join("marsmelo.db"), "db").unwrap();
        let intent = prepare("delete", &data, temp.path()).unwrap();
        let nonce = intent.nonce;
        drop(intent.marker);
        assert!(!finish_pending(&data, temp.path(), &nonce, |_| false, || panic!(), || panic!()).unwrap());
        assert!(data.join("marsmelo.db").exists());
        let intent = prepare("delete", &data, temp.path()).unwrap();
        let nonce = intent.nonce;
        drop(intent.marker);
        assert!(finish_pending(&data, temp.path(), &nonce, |_| true, || Ok(()), || Ok(())).unwrap());
        assert!(!data.join("marsmelo.db").exists());
        assert!(data.join(SENTINEL).exists());
    }

    #[cfg(unix)]
    #[test]
    fn swapping_the_root_after_confirmation_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        let moved = temp.path().join("moved");
        initialize_data_dir(&data).unwrap();
        fs::write(data.join("keep"), "original").unwrap();
        let intent = prepare("delete", &data, temp.path()).unwrap();
        let nonce = intent.nonce;
        drop(intent.marker);
        let result = finish_pending(&data, temp.path(), &nonce, |_| {
            fs::rename(&data, &moved).unwrap();
            initialize_data_dir(&data).unwrap();
            fs::write(data.join("keep"), "replacement").unwrap();
            true
        }, || panic!("secrets must stay"), || panic!("webview must stay"));
        assert!(result.is_err());
        assert!(data.join("keep").exists());
        assert!(moved.join("keep").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_copied_intent_and_redirected_ancestor_are_refused() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("parent");
        let original = parent.join("profile");
        let other = temp.path().join("other");
        initialize_data_dir(&original).unwrap();
        initialize_data_dir(&other).unwrap();
        let intent = prepare("delete", &original, temp.path()).unwrap();
        let nonce = intent.nonce;
        drop(intent.marker);
        fs::copy(original.join(SENTINEL), other.join(SENTINEL)).unwrap();
        fs::copy(original.join(MARKER), other.join(MARKER)).unwrap();
        assert!(finish_pending(&other, temp.path(), &nonce, |_| panic!(), || panic!(), || panic!()).is_err());
        let redirect = temp.path().join("redirect");
        symlink(&parent, &redirect).unwrap();
        assert!(checked_data_dir(&redirect.join("profile"), temp.path()).is_err());
    }

    #[test]
    fn legacy_default_profile_can_be_enrolled_without_enrolling_other_folders() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Library/Application Support/Marsmelo");
        crate::fsperm::private_dir(&data).unwrap();
        fs::write(data.join("marsmelo.db"), b"SQLite format 3\0").unwrap();
        let lock = lock_runtime(&data).unwrap();
        enroll_legacy_default(&data, temp.path(), &lock).unwrap();
        assert!(checked_data_dir(&data, temp.path()).is_ok());
        let other = temp.path().join("other/Marsmelo");
        crate::fsperm::private_dir(&other).unwrap();
        fs::write(other.join("marsmelo.db"), b"SQLite format 3\0").unwrap();
        let lock = lock_runtime(&other).unwrap();
        enroll_legacy_default(&other, temp.path(), &lock).unwrap();
        assert!(checked_data_dir(&other, temp.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_legacy_runtime_lock_also_blocks_wipe() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        initialize_data_dir(&data).unwrap();
        let lock = legacy_lock(&data).unwrap();
        lock.lock_shared().unwrap();
        assert!(lock_for_wipe(&data).is_err());
        drop(lock);
        assert!(lock_for_wipe(&data).is_ok());
    }

    #[test]
    fn runtime_lock_excludes_wipe() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        initialize_data_dir(&data).unwrap();
        let runtime = lock_runtime(&data).unwrap();
        assert!(lock_for_wipe(&data).is_err());
        drop(runtime);
        assert!(lock_for_wipe(&data).is_ok());
    }

    #[test]
    fn only_the_first_runtime_on_a_folder_says_it_is_first() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("profile");
        initialize_data_dir(&data).unwrap();
        let app = lock_runtime(&data).unwrap();
        assert!(app.is_first());
        let cli = lock_runtime(&data).unwrap();
        assert!(!cli.is_first(), "the app still has the data open");
        drop(app);
        assert!(!lock_runtime(&data).unwrap().is_first(), "the command line still has it open");
        drop(cli);
        assert!(lock_runtime(&data).unwrap().is_first(), "everybody is gone");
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
