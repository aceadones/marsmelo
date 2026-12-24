//! Where the person's command-line programs are (`npx`, `uvx`, `codex`, `claude`).
//!
//! An app opened from the Dock, the Finder or the Start menu does not get the terminal's PATH: on
//! a Mac it is `/usr/bin:/bin:/usr/sbin:/sbin`, so nothing from Homebrew, nvm or npm is found.
//! This looks in the usual places as well, and gives child programs the same list, because
//! `npx` itself starts `node` by name.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

struct Places {
    path: Option<OsString>,
    home: Option<PathBuf>,
    /// `%APPDATA%`, `%LOCALAPPDATA%`, `%ProgramFiles%` (Windows).
    roaming: Option<PathBuf>,
    local: Option<PathBuf>,
    program_files: Option<PathBuf>,
}

impl Places {
    fn here() -> Places {
        let dir = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        Places {
            path: std::env::var_os("PATH"),
            home: crate::data_reset::home().ok(),
            roaming: dir("APPDATA"),
            local: dir("LOCALAPPDATA"),
            program_files: dir("ProgramFiles"),
        }
    }
}

/// PATH first, in its own order, then the usual install places that exist.
fn dirs(p: &Places, windows: bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = p.path.as_ref().map(|v| std::env::split_paths(v).collect()).unwrap_or_default();
    let mut more: Vec<PathBuf> = vec![];
    if windows {
        more.extend(p.roaming.iter().map(|d| d.join("npm")));
        more.extend(p.program_files.iter().map(|d| d.join("nodejs")));
        more.extend(p.local.iter().map(|d| d.join("Programs").join("nodejs")));
        more.extend(p.local.iter().map(|d| d.join("Microsoft").join("WinGet").join("Links")));
    } else {
        more.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
    }
    if let Some(h) = &p.home {
        for d in [
            ".local/bin", ".claude/local", ".npm-global/bin", ".volta/bin", ".bun/bin", ".cargo/bin", ".asdf/shims", ".local/share/mise/shims", "Library/pnpm", "n/bin",
            ".local/share/fnm/aliases/default/bin", "Library/Application Support/fnm/aliases/default/bin",
        ] {
            more.push(h.join(d));
        }
        more.extend(newest_nvm(&h.join(".nvm/versions/node")));
    }
    more.retain(|d| d.is_dir());
    for d in more {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// nvm keeps one folder per Node version (`v22.11.0`): the newest one's programs.
fn newest_nvm(versions: &Path) -> Option<PathBuf> {
    let number = |name: &str| -> Option<Vec<u32>> { name.strip_prefix('v')?.split('.').map(|n| n.parse().ok()).collect() };
    std::fs::read_dir(versions)
        .ok()?
        .flatten()
        .filter_map(|e| Some((number(&e.file_name().to_string_lossy())?, e.path().join("bin"))))
        .filter(|(_, bin)| bin.is_dir())
        .max()
        .map(|(_, bin)| bin)
}

#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(p: &Path) -> bool {
    p.is_file()
}

fn find_in(name: &str, dirs: &[PathBuf], windows: bool) -> Option<PathBuf> {
    // On Windows `npx` is `npx.cmd`, and the file without an ending is a script for another system.
    let has_ending = Path::new(name).extension().is_some_and(|e| ["exe", "cmd", "bat", "com"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    let names: Vec<String> = if windows && !has_ending { ["exe", "cmd", "bat"].iter().map(|e| format!("{name}.{e}")).collect() } else { vec![name.to_string()] };
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| runnable(p))
}

/// Find a program by its bare name.
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(name, &dirs(&Places::here(), cfg!(windows)), cfg!(windows))
}

/// Where this program is, written so that other programs can start it. Windows answers
/// `\\?\C:\...` for a resolved path, which a command prompt and many tools do not take.
pub fn own_path() -> std::io::Result<PathBuf> {
    Ok(plain(std::env::current_exe()?.canonicalize()?))
}

fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => p,
    }
}

/// The PATH to give a program we start.
pub fn child_path() -> Option<OsString> {
    std::env::join_paths(dirs(&Places::here(), cfg!(windows))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn places(home: &Path, path: &str) -> Places {
        Places { path: Some(path.into()), home: Some(home.into()), roaming: Some(home.join("AppData/Roaming")), local: None, program_files: None }
    }

    #[cfg(unix)] // the PATH below is written the Mac way
    #[test]
    fn programs_outside_the_dock_apps_path_are_found() {
        let t = tempfile::tempdir().unwrap();
        // What an app opened from the Dock gets.
        let p = places(t.path(), "/usr/bin:/bin:/usr/sbin:/sbin");
        assert_eq!(find_in("marsmelo-test-npx", &dirs(&p, false), false), None);
        for v in ["v9.11.2", "v22.11.0", "v20.1.0", "system"] {
            program(&t.path().join(".nvm/versions/node").join(v).join("bin"), "marsmelo-test-npx");
        }
        let d = dirs(&p, false);
        assert_eq!(find_in("marsmelo-test-npx", &d, false).unwrap(), t.path().join(".nvm/versions/node/v22.11.0/bin/marsmelo-test-npx"), "the newest, by number");
        assert_eq!(d[0], Path::new("/usr/bin"), "PATH keeps its order and comes first");
        program(&t.path().join(".local/bin"), "marsmelo-test-uvx");
        assert!(find_in("marsmelo-test-uvx", &dirs(&p, false), false).is_some());
    }

    #[test]
    fn a_resolved_windows_path_is_written_the_usual_way() {
        assert_eq!(plain(r"\\?\C:\Apps\marsmelo.exe".into()), Path::new(r"C:\Apps\marsmelo.exe"));
        // Network and device paths mean something else without it.
        assert_eq!(plain(r"\\?\UNC\pc\share\x.exe".into()), Path::new(r"\\?\UNC\pc\share\x.exe"));
        assert_eq!(plain("/usr/local/bin/marsmelo".into()), Path::new("/usr/local/bin/marsmelo"));
    }

    #[test]
    fn windows_names_get_their_endings() {
        let t = tempfile::tempdir().unwrap();
        let npm = t.path().join("AppData/Roaming/npm");
        program(&npm, "codex"); // the script npm leaves for other systems
        program(&npm, "codex.cmd");
        let d = dirs(&places(t.path(), ""), true);
        assert_eq!(find_in("codex", &d, true).unwrap(), npm.join("codex.cmd"));
        assert_eq!(find_in("codex.cmd", &d, true).unwrap(), npm.join("codex.cmd"));
        assert!(find_in("claude", &d, true).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_run_is_not_a_program() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("tool"), "x").unwrap();
        assert!(find_in("tool", &[t.path().into()], false).is_none());
    }
}
