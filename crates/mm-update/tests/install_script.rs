//! scripts/install.sh against a local file:// "release". Everything installs into temp folders;
//! the real /Applications and ~/.local/bin are never touched, and nothing uses the network.
#![cfg(target_os = "macos")]

use mm_update::verify::sha256_bytes;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/install.sh")
}

struct Fixture {
    _t: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn dl(&self) -> PathBuf {
        self.root.join("dl")
    }
    fn apps(&self) -> PathBuf {
        self.root.join("Applications")
    }
    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new("/bin/sh")
            .arg(script())
            .args(args)
            .env("MARSMELO_DL_BASE", format!("file://{}", self.dl().display()))
            .env("MARSMELO_APP_DIR", self.apps())
            .env("MARSMELO_BIN_DIR", self.bin())
            .env("MARSMELO_NO_TTY", "1")
            .env("TMPDIR", &self.root)
            .output()
            .unwrap()
    }
}

/// A release folder for `v0.2.0` with a real zip of a fake app and a tarball with a fake CLI.
fn fixture(good_sum: bool, marker: &str) -> Fixture {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let rel = root.join("dl/v0.2.0");
    std::fs::create_dir_all(&rel).unwrap();
    let app = root.join("built/Marsmelo.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(app.join("Contents/MacOS/marker"), marker).unwrap();
    let zip = rel.join("Marsmelo-v0.2.0-macos-arm64.app.zip");
    assert!(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip).status().unwrap().success());
    std::fs::write(root.join("built/marsmelo"), "#!/bin/sh\necho marsmelo 0.2.0\n").unwrap();
    let tgz = rel.join("marsmelo-cli-v0.2.0-macos-arm64.tar.gz");
    assert!(Command::new("/usr/bin/tar").arg("-czf").arg(&tgz).arg("-C").arg(root.join("built")).arg("marsmelo").status().unwrap().success());
    let sums = [&zip, &tgz]
        .iter()
        .map(|p| {
            let h = if good_sum { sha256_bytes(&std::fs::read(p).unwrap()) } else { "f".repeat(64) };
            format!("{h}  {}\n", p.file_name().unwrap().to_string_lossy())
        })
        .collect::<String>();
    std::fs::write(rel.join("SHA256SUMS"), sums).unwrap();
    Fixture { _t: t, root }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

// The fixtures are arm64. On an Intel Mac the script would ask for the x86_64 files instead.
fn arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

#[test]
fn script_is_valid_shell() {
    for sh in ["/bin/sh", "/bin/bash"] {
        let o = Command::new(sh).arg("-n").arg(script()).output().unwrap();
        assert!(o.status.success(), "{sh} -n: {}", text(&o));
    }
    let src = std::fs::read_to_string(script()).unwrap();
    assert!(src.starts_with("#!/bin/sh"), "must run under plain sh: curl | sh");
    assert!(src.contains("\nmain \"$@\"\n"), "everything runs from main(), called last");
    assert!(!src.contains("sudo "), "no sudo");
}

#[test]
fn dry_run_downloads_and_verifies_but_installs_nothing() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let o = f.run(&["--version", "v0.2.0", "--dry-run"]);
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("SHA-256 ok: Marsmelo-v0.2.0-macos-arm64.app.zip"), "{t}");
    assert!(t.contains("Dry run: nothing installed"), "{t}");
    assert!(!f.apps().join("Marsmelo.app").exists());
    assert!(!f.bin().join("marsmelo").exists());
}

#[test]
fn installs_app_and_command_and_replaces_only_when_allowed() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let o = f.run(&["--version", "0.2.0", "--yes"]); // "0.2.0" without the v works too
    assert!(o.status.success(), "{}", text(&o));
    let app = f.apps().join("Marsmelo.app");
    assert_eq!(std::fs::read_to_string(app.join("Contents/MacOS/marker")).unwrap(), "new");
    let cli = f.bin().join("marsmelo");
    let run = Command::new(&cli).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "marsmelo 0.2.0");
    assert!(text(&o).contains("add it to your PATH"), "PATH advice when the bin dir is not on PATH");
    let names: Vec<_> = std::fs::read_dir(f.apps()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names.len(), 1, "no staging or backup left behind: {names:?}");

    // Replacing: without --yes and without a terminal the answer is no and nothing changes.
    std::fs::write(app.join("Contents/MacOS/marker"), "edited").unwrap();
    let o = f.run(&["--version", "v0.2.0"]);
    assert!(o.status.success());
    assert!(text(&o).contains("Left the existing app alone"), "{}", text(&o));
    assert_eq!(std::fs::read_to_string(app.join("Contents/MacOS/marker")).unwrap(), "edited");
    // With --yes it is replaced.
    assert!(f.run(&["--version", "v0.2.0", "--yes"]).status.success());
    assert_eq!(std::fs::read_to_string(app.join("Contents/MacOS/marker")).unwrap(), "new");
}

#[test]
fn checksum_mismatch_installs_nothing() {
    if !arm64() {
        return;
    }
    let f = fixture(false, "new");
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("Checksum mismatch"), "{}", text(&o));
    assert!(!f.apps().join("Marsmelo.app").exists());
    assert!(!f.bin().join("marsmelo").exists());
}

#[test]
fn bad_options_and_missing_release_fail_clearly() {
    let f = fixture(true, "new");
    let o = f.run(&["--bogus"]);
    assert!(!o.status.success() && text(&o).contains("Unknown option"));
    let o = f.run(&["--version"]);
    assert!(!o.status.success() && text(&o).contains("needs a value"));
    let o = f.run(&["--version", "v9.9.9", "--dry-run"]);
    assert!(!o.status.success() && text(&o).contains("Could not download"), "{}", text(&o));
}
