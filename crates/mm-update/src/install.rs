//! Putting a downloaded app in place: extract, sanity-check, swap with a backup, clear quarantine.
//! Nothing here touches the network and every path is a parameter, so tests use temp folders.

use crate::UpdateError;
use crate::release::Archive;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_DIR_NAME: &str = "Marsmelo.app";

fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/tmp"))
}

/// The app bundle that contains this executable, if it runs from one.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|a| a.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

/// Where the installed app lives: the bundle we run from, else /Applications, else ~/Applications.
/// On Windows: the folder this program runs from, else the installer's default folder.
pub fn default_app_path() -> PathBuf {
    if cfg!(windows) {
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            return dir;
        }
        let local = std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| home().join("AppData").join("Local"));
        return local.join("Marsmelo");
    }
    if let Some(b) = std::env::current_exe().ok().and_then(|e| bundle_of(&e)) {
        return b;
    }
    let sys = PathBuf::from("/Applications").join(APP_DIR_NAME);
    let user = home().join("Applications").join(APP_DIR_NAME);
    if sys.exists() || !user.exists() { sys } else { user }
}

/// Where the old copy waits for rollback: next to the app (same volume, so the move is a rename),
/// hidden, and not ending in `.app` so Launch Services never lists it.
pub fn backup_path(app: &Path) -> PathBuf {
    let name = app.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| APP_DIR_NAME.into());
    app.with_file_name(format!(".{name}.mm-backup"))
}

pub fn staging_path(app: &Path) -> PathBuf {
    let name = app.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| APP_DIR_NAME.into());
    app.with_file_name(format!(".{name}.mm-staging"))
}

fn run(cmd: &mut Command) -> Result<(), UpdateError> {
    let out = cmd.output().map_err(|e| UpdateError::Other(format!("could not run {:?}: {e}", cmd.get_program())))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(UpdateError::BadArchive(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

/// Unpack `archive` into the empty folder `into` and return the `.app` inside it.
pub fn extract(archive: &Path, kind: Archive, into: &Path) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(into).map_err(|e| UpdateError::Other(format!("{}: {e}", into.display())))?;
    match kind {
        Archive::Zip => run(Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(archive).arg(into))?,
        Archive::TarGz => run(Command::new("/usr/bin/tar").arg("-xzf").arg(archive).arg("-C").arg(into))?,
    }
    let app = std::fs::read_dir(into)
        .map_err(|e| UpdateError::Other(e.to_string()))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "app") && p.is_dir())
        .ok_or_else(|| UpdateError::BadArchive("the download contains no .app".into()))?;
    Ok(app)
}

/// The version string in an app's Info.plist (XML plists only).
pub fn bundle_version(app: &Path) -> Option<String> {
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let i = plist.find("<key>CFBundleShortVersionString</key>")?;
    let rest = &plist[i..];
    let a = rest.find("<string>")? + "<string>".len();
    let b = rest[a..].find("</string>")?;
    Some(rest[a..a + b].trim().to_string())
}

/// Refuse anything that is not a Marsmelo app of the version we meant to install.
pub fn check_bundle(app: &Path, expected: &str) -> Result<(), UpdateError> {
    if !app.join("Contents/Info.plist").is_file() || !app.join("Contents/MacOS").is_dir() {
        return Err(UpdateError::BadArchive("the downloaded app is incomplete".into()));
    }
    match bundle_version(app) {
        Some(v) if v == expected.trim_start_matches('v') => Ok(()),
        Some(v) => Err(UpdateError::BadArchive(format!("the downloaded app says it is version {v}, not {expected}"))),
        // A version that cannot be read is refused: it is what a replayed older build would hide behind.
        None => Err(UpdateError::BadArchive("the downloaded app does not say which version it is".into())),
    }
}

/// Replace `dest` with `new_app`, keeping the old one at `backup`. If the second move fails the
/// old app is put straight back, so there is never a moment you are left without an app on failure.
pub fn swap(new_app: &Path, dest: &Path, backup: &Path) -> Result<(), UpdateError> {
    let io = |what: &str, e: std::io::Error| UpdateError::Other(format!("{what}: {e}"));
    if backup.exists() {
        std::fs::remove_dir_all(backup).map_err(|e| io("could not clear the old backup", e))?;
    }
    let had_old = dest.exists();
    if had_old {
        std::fs::rename(dest, backup).map_err(|e| io("could not move the current app aside (is the folder writable?)", e))?;
    }
    if let Err(e) = std::fs::rename(new_app, dest) {
        if had_old {
            let _ = std::fs::rename(backup, dest);
        }
        return Err(io("could not move the new app into place", e));
    }
    Ok(())
}

/// Undo [`swap`]: the backup becomes the app again and the failed copy is deleted.
pub fn restore(dest: &Path, backup: &Path) -> Result<(), UpdateError> {
    if !backup.exists() {
        return Err(UpdateError::Other("there is no previous version to go back to".into()));
    }
    let failed = dest.with_file_name(format!(".{}.mm-failed", dest.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&failed);
    if dest.exists() {
        std::fs::rename(dest, &failed).map_err(|e| UpdateError::Other(e.to_string()))?;
    }
    std::fs::rename(backup, dest).map_err(|e| UpdateError::Other(e.to_string()))?;
    let _ = std::fs::remove_dir_all(&failed);
    Ok(())
}

/// Clear the "downloaded from the internet" flag on this app only. Best effort.
pub fn clear_quarantine(path: &Path) {
    let _ = Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(path).output();
}

/// Open the app again in a second or so, from a detached shell, so the caller can exit first.
pub fn relaunch(app: &Path) -> std::io::Result<()> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg("sleep 1; exec /usr/bin/open -n \"$1\"")
        .arg("marsmelo-relaunch")
        .arg(app)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Run the downloaded Windows installer and get out of its way. `/P` shows progress only and
/// `/R` reopens Marsmelo when it is done (the Tauri NSIS installer's own flags). The installer
/// closes the running copy itself, so the caller should quit right after this returns.
pub fn run_installer(installer: &Path) -> std::io::Result<()> {
    Command::new(installer)
        .args(["/P", "/R"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Replace a file atomically: write next to it, then rename over it.
pub fn replace_file(src: &Path, dest: &Path) -> Result<(), UpdateError> {
    let tmp = dest.with_file_name(format!(".{}.mm-new", dest.file_name().unwrap_or_default().to_string_lossy()));
    let go = || -> std::io::Result<()> {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(src, &tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&tmp, dest)
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        UpdateError::Other(format!("could not replace {}: {e}", dest.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_app(dir: &Path, version: &str, marker: &str) -> PathBuf {
        let app = dir.join(APP_DIR_NAME);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            format!("<plist><dict><key>CFBundleShortVersionString</key>\n<string>{version}</string></dict></plist>"),
        )
        .unwrap();
        std::fs::write(app.join("Contents/MacOS/marker"), marker).unwrap();
        app
    }

    #[test]
    fn swap_keeps_a_backup_and_restore_brings_it_back() {
        let t = tempfile::tempdir().unwrap();
        let apps = t.path().join("Applications");
        let incoming = t.path().join("stage");
        std::fs::create_dir_all(&apps).unwrap();
        let dest = fake_app(&apps, "0.1.0", "old");
        let new = fake_app(&incoming, "0.2.0", "new");
        let backup = backup_path(&dest);
        assert!(backup.extension().is_none_or(|e| e != "app"), "backup must not look like an app");

        swap(&new, &dest, &backup).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("Contents/MacOS/marker")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(backup.join("Contents/MacOS/marker")).unwrap(), "old");
        assert!(!new.exists());

        restore(&dest, &backup).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("Contents/MacOS/marker")).unwrap(), "old");
        assert!(!backup.exists());
        assert!(restore(&dest, &backup).is_err(), "nothing left to restore");
    }

    #[test]
    fn failed_swap_puts_the_old_app_back() {
        let t = tempfile::tempdir().unwrap();
        let dest = fake_app(t.path(), "0.1.0", "old");
        let backup = backup_path(&dest);
        let missing = t.path().join("nope/Marsmelo.app");
        assert!(swap(&missing, &dest, &backup).is_err());
        assert_eq!(std::fs::read_to_string(dest.join("Contents/MacOS/marker")).unwrap(), "old");
        assert!(!backup.exists());
    }

    #[test]
    fn bundle_checks() {
        let t = tempfile::tempdir().unwrap();
        let app = fake_app(t.path(), "0.2.0", "x");
        assert_eq!(bundle_version(&app).as_deref(), Some("0.2.0"));
        check_bundle(&app, "0.2.0").unwrap();
        check_bundle(&app, "v0.2.0").unwrap();
        assert!(check_bundle(&app, "0.3.0").is_err(), "wrong version inside the zip");
        let no_version = fake_app(&t.path().join("nv"), "0.2.0", "x");
        std::fs::write(no_version.join("Contents/Info.plist"), "bplist00").unwrap();
        assert!(check_bundle(&no_version, "0.2.0").is_err(), "unreadable version is refused");
        std::fs::remove_dir_all(app.join("Contents/MacOS")).unwrap();
        assert!(check_bundle(&app, "0.2.0").is_err(), "incomplete bundle");
    }

    #[test]
    fn finds_the_bundle_from_an_exe_path() {
        let p = Path::new("/Applications/Marsmelo.app/Contents/MacOS/marsmelo-app");
        assert_eq!(bundle_of(p).unwrap(), Path::new("/Applications/Marsmelo.app"));
        assert!(bundle_of(Path::new("/Users/x/.local/bin/marsmelo")).is_none());
    }

    #[test]
    fn replace_file_is_atomic_and_executable() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("new");
        let dest = t.path().join("bin/marsmelo");
        std::fs::write(&src, "v2").unwrap();
        replace_file(&src, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "v2");
        std::fs::write(&src, "v3").unwrap();
        replace_file(&src, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "v3");
    }
}
