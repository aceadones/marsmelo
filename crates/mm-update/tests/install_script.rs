//! scripts/install.sh against a local file:// "release". Everything installs into temp folders;
//! the real /Applications and ~/.local/bin are never touched, and nothing uses the network.
#![cfg(target_os = "macos")]

use mm_update::sign::sign_for_tests;
use mm_update::verify::sha256_bytes;
use std::path::{Path, PathBuf};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/install.sh")
}

const SEED: [u8; 32] = [42; 32];

fn test_pub() -> String {
    sign_for_tests(SEED, b"").0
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
    /// A fake GitHub "list releases" answer: (tag, draft, prerelease), newest first as GitHub sends it.
    fn write_list(&self, entries: &[(&str, bool, bool)]) -> PathBuf {
        let items: Vec<String> = entries
            .iter()
            .map(|(t, d, p)| {
                format!(
                    "{{\n  \"url\": \"x\",\n  \"tag_name\": \"{t}\",\n  \"name\": \"{t}\",\n  \"draft\": {d},\n  \"prerelease\": {p},\n  \"assets\": [{{\"name\": \"SHA256SUMS\"}}]\n}}"
                )
            })
            .collect();
        let path = self.root.join("list.json");
        std::fs::write(&path, format!("[{}]", items.join(","))).unwrap();
        path
    }
    fn fake_path(&self) -> std::ffi::OsString {
        std::env::join_paths(std::iter::once(self.root.join("fake-bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap()
    }
    // Exercise the closing helper with explicit states, while every installer process still
    // inherits MARSMELO_NO_OPEN=1. open and launchctl resolve to our stubs.
    fn next_steps(&self, dry_run: &str, no_open: &str, open_status: &str) -> Output {
        let src = std::fs::read_to_string(script()).unwrap();
        let definitions = src.strip_suffix("main \"$@\"\n").unwrap();
        let code = format!("{definitions}\nDRY_RUN=$1; NO_OPEN=$2; APP_DIR=$3; next_steps \"$APP_DIR/Marsmelo.app\"");
        Command::new("/bin/sh")
            .arg("-c")
            .arg(code)
            .arg("next-steps")
            .args([dry_run, no_open])
            .arg(self.apps().join("Custom Apps"))
            .env("MARSMELO_NO_OPEN", "1")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_TTY")
            .env("PATH", self.fake_path())
            .env("OPEN_LOG", self.root.join("open.log"))
            .env("FAKE_OPEN_STATUS", open_status)
            .output()
            .unwrap()
    }
    fn test_script(&self) -> PathBuf {
        let src = std::fs::read_to_string(script()).unwrap();
        let pubkey = test_pub();
        let fingerprint = mm_update::sign::TrustedKey::parse(&pubkey).unwrap().fingerprint();
        let text = src.lines().map(|line| {
            if line.starts_with("RELEASE_PUBKEY=") { format!("RELEASE_PUBKEY=\"{pubkey}\"") }
            else if line.starts_with("RELEASE_FINGERPRINT=") { format!("RELEASE_FINGERPRINT=\"{fingerprint}\"") }
            else { line.to_string() }
        }).collect::<Vec<_>>().join("\n") + "\n";
        let path = self.root.join("fixture-install.sh");
        std::fs::write(&path, text).unwrap();
        path
    }
    fn run_env(&self, args: &[&str], list: &Path) -> Output {
        Command::new("/bin/sh")
            .arg(self.test_script())
            .args(args)
            .env("MARSMELO_DL_BASE", format!("file://{}", self.dl().display()))
            .env("MARSMELO_LIST_URL", format!("file://{}", list.display()))
            .env("MARSMELO_APP_DIR", self.apps())
            .env("MARSMELO_BIN_DIR", self.bin())
            .env_remove("MARSMELO_RELEASE_PUBKEY")
            .env("MARSMELO_NO_TTY", "1")
            .env("MARSMELO_NO_OPEN", "1")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_TTY")
            .env("PATH", self.fake_path())
            .env("OPEN_LOG", self.root.join("open.log"))
            .env("TMPDIR", &self.root)
            .output()
            .unwrap()
    }
    /// Like `run` but with the key left as the script ships it (a placeholder), or another key.
    fn run_with_key(&self, args: &[&str], key: Option<&str>) -> Output {
        let mut c = Command::new("/bin/sh");
        c.arg(script())
            .args(args)
            .env("MARSMELO_DL_BASE", format!("file://{}", self.dl().display()))
            .env("MARSMELO_APP_DIR", self.apps())
            .env("MARSMELO_BIN_DIR", self.bin())
            .env("MARSMELO_NO_TTY", "1")
            .env("MARSMELO_NO_OPEN", "1")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_TTY")
            .env("PATH", self.fake_path())
            .env("OPEN_LOG", self.root.join("open.log"))
            .env("TMPDIR", &self.root);
        if let Some(k) = key {
            c.env("MARSMELO_RELEASE_PUBKEY", k);
        }
        c.output().unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new("/bin/sh")
            .arg(self.test_script())
            .args(args)
            .env("MARSMELO_DL_BASE", format!("file://{}", self.dl().display()))
            .env("MARSMELO_APP_DIR", self.apps())
            .env("MARSMELO_BIN_DIR", self.bin())
            .env_remove("MARSMELO_RELEASE_PUBKEY")
            .env("MARSMELO_NO_TTY", "1")
            .env("MARSMELO_NO_OPEN", "1")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_TTY")
            .env("PATH", self.fake_path())
            .env("OPEN_LOG", self.root.join("open.log"))
            .env("TMPDIR", &self.root)
            .output()
            .unwrap()
    }
}

/// A release folder for `v0.2.0` with a real zip of a fake app and a tarball with a fake CLI.
fn fixture(good_sum: bool, marker: &str) -> Fixture {
    fixture_tags(good_sum, marker, &["v0.2.0"])
}

/// Same, with one release folder per tag (all the same fake app).
fn fixture_tags(good_sum: bool, marker: &str, tags: &[&str]) -> Fixture {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let fake_bin = root.join("fake-bin");
    std::fs::create_dir(&fake_bin).unwrap();
    // Neither LaunchServices nor an AppleScript targeting a real Marsmelo may run in a test.
    for (name, body) in [
        ("open", "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$OPEN_LOG\"\nexit \"${FAKE_OPEN_STATUS:-0}\"\n"),
        ("osascript", "#!/bin/sh\nexit 0\n"),
        ("launchctl", "#!/bin/sh\nexit 0\n"),
    ] {
        let path = fake_bin.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    for tag in tags {
        make_release(&root, tag, good_sum, marker);
    }
    Fixture { _t: t, root }
}

fn make_release(root: &Path, tag: &str, good_sum: bool, marker: &str) {
    let rel = root.join(format!("dl/{tag}"));
    std::fs::create_dir_all(&rel).unwrap();
    let app = root.join("built/Marsmelo.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(app.join("Contents/MacOS/marker"), marker).unwrap();
    let zip = rel.join(format!("Marsmelo-{tag}-macos-arm64.app.zip"));
    assert!(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip).status().unwrap().success());
    std::fs::write(root.join("built/marsmelo"), "#!/bin/sh\necho marsmelo 0.2.0\n").unwrap();
    let tgz = rel.join(format!("marsmelo-cli-{tag}-macos-arm64.tar.gz"));
    assert!(Command::new("/usr/bin/tar").arg("-czf").arg(&tgz).arg("-C").arg(root.join("built")).arg("marsmelo").status().unwrap().success());
    let sums = [&zip, &tgz]
        .iter()
        .map(|p| {
            let h = if good_sum { sha256_bytes(&std::fs::read(p).unwrap()) } else { "f".repeat(64) };
            format!("{h}  {}\n", p.file_name().unwrap().to_string_lossy())
        })
        .collect::<String>();
    std::fs::write(rel.join("SHA256SUMS.sig"), sign_for_tests(SEED, sums.as_bytes()).1).unwrap();
    std::fs::write(rel.join("SHA256SUMS"), sums).unwrap();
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
        let o = Command::new(sh).arg("-n").arg(script()).env("MARSMELO_NO_OPEN", "1").output().unwrap();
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
    assert!(!f.root.join("open.log").exists(), "dry run called open");
}

#[test]
fn closing_helper_opens_only_when_allowed_and_handles_failure() {
    let f = fixture(true, "new");
    let log = f.root.join("open.log");
    // Test each suppression independently. No real open can run even in the positive case.
    for (dry, no_open) in [("1", "0"), ("0", "1")] {
        let o = f.next_steps(dry, no_open, "0");
        assert!(o.status.success() && text(&o).contains("Open Marsmelo from"));
        assert!(!log.exists());
    }
    let o = f.next_steps("0", "0", "0");
    assert!(o.status.success() && text(&o).contains("Marsmelo is opening."));
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), f.apps().join("Custom Apps/Marsmelo.app").to_string_lossy());

    let o = f.next_steps("0", "0", "1");
    assert!(o.status.success() && text(&o).contains("Open Marsmelo from"));
}

#[test]
fn no_open_env_installs_without_launching() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(f.apps().join("Marsmelo.app").exists());
    assert!(text(&o).contains("Open Marsmelo from"));
    assert!(!f.root.join("open.log").exists(), "MARSMELO_NO_OPEN called open");
    let o = f.run(&["--version", "v0.2.0", "--yes", "--no-open"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!f.root.join("open.log").exists(), "--no-open called open");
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

#[test]
fn channel_beta_installs_the_newest_release_by_version_and_skips_drafts() {
    if !arm64() {
        return;
    }
    let f = fixture_tags(true, "new", &["v0.2.0", "v0.3.0-beta.2", "v0.3.0-beta.10"]);
    let list = f.write_list(&[
        ("v0.4.0", true, false), // draft: skipped even though it is the highest
        ("v0.3.0-beta.2", false, true),
        ("v0.3.0-beta.10", false, true),
        ("v0.2.0", false, false),
    ]);
    let o = f.run_env(&["--channel", "beta", "--dry-run"], &list);
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("Marsmelo v0.3.0-beta.10 for arm64"), "{t}");
    assert!(t.contains("SHA-256 ok: Marsmelo-v0.3.0-beta.10-macos-arm64.app.zip"), "{t}");
    assert!(!f.apps().join("Marsmelo.app").exists(), "dry run installs nothing");
}

#[test]
fn channel_beta_prefers_a_newer_stable_and_stable_stays_the_default() {
    if !arm64() {
        return;
    }
    let f = fixture_tags(true, "new", &["v0.2.0", "v0.3.0-beta.4", "v0.3.0"]);
    let list = f.write_list(&[("v0.3.0-beta.4", false, true), ("v0.3.0", false, false), ("v0.2.0", false, false)]);
    let o = f.run_env(&["--channel=beta", "--dry-run"], &list);
    assert!(text(&o).contains("Marsmelo v0.3.0 for arm64"), "{}", text(&o));
    // --channel stable does not read the list at all: with no redirect available it asks the latest URL.
    let o = f.run_env(&["--channel", "stable", "--version", "v0.2.0", "--dry-run"], &list);
    assert!(text(&o).contains("Marsmelo v0.2.0 for arm64"), "{}", text(&o));
}

#[test]
fn bad_channel_fails_clearly() {
    let f = fixture(true, "new");
    let o = f.run(&["--channel", "nightly"]);
    assert!(!o.status.success() && text(&o).contains("Unknown channel"), "{}", text(&o));
    let o = f.run(&["--channel"]);
    assert!(!o.status.success() && text(&o).contains("needs a value"), "{}", text(&o));
    let list = f.write_list(&[("v0.4.0", true, false)]);
    let o = f.run_env(&["--channel", "beta", "--dry-run"], &list);
    assert!(!o.status.success() && text(&o).contains("No release found"), "{}", text(&o));
}


fn tag_dir(f: &Fixture) -> PathBuf {
    f.dl().join("v0.2.0")
}

fn assert_nothing_installed(f: &Fixture) {
    assert!(!f.apps().join("Marsmelo.app").exists(), "no app");
    assert!(!f.bin().join("marsmelo").exists(), "no command");
}

#[test]
fn a_good_signature_is_checked_with_ssh_keygen_before_the_hashes() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let o = f.run(&["--version", "v0.2.0", "--dry-run"]);
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    let (sig, hash) = (t.find("Signature ok").expect("signature checked"), t.find("SHA-256 ok").unwrap());
    assert!(sig < hash, "signature before hashes: {t}");
    assert!(t.contains("SHA256:") && t.contains("marsmelo's own signature check agrees"), "{t}");
    assert!(t.contains("Pinned release key:"), "the pin is printed: {t}");
}

#[test]
fn an_unsigned_release_installs_nothing() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    std::fs::remove_file(tag_dir(&f).join("SHA256SUMS.sig")).unwrap();
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(!o.status.success() && text(&o).contains("not a signed Marsmelo release"), "{}", text(&o));
    assert_nothing_installed(&f);
}

#[test]
fn a_signature_from_another_key_installs_nothing() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let sums = std::fs::read(tag_dir(&f).join("SHA256SUMS")).unwrap();
    std::fs::write(tag_dir(&f).join("SHA256SUMS.sig"), sign_for_tests([9; 32], &sums).1).unwrap();
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(!o.status.success() && text(&o).contains("signature on SHA256SUMS is not valid"), "{}", text(&o));
    assert_nothing_installed(&f);
}

#[test]
fn swapped_files_with_matching_hashes_but_no_new_signature_install_nothing() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    // The attacker replaces the zip and rewrites SHA256SUMS to match, but cannot sign it.
    let dir = tag_dir(&f);
    std::fs::write(dir.join("Marsmelo-v0.2.0-macos-arm64.app.zip"), b"evil").unwrap();
    let mut sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
    sums.push_str(&format!("{}  Marsmelo-v0.2.0-macos-arm64.app.zip\n", sha256_bytes(b"evil")));
    std::fs::write(dir.join("SHA256SUMS"), sums).unwrap();
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(!o.status.success() && text(&o).contains("signature on SHA256SUMS is not valid"), "{}", text(&o));
    assert_nothing_installed(&f);
}

#[test]
fn the_key_shipped_in_the_script_does_not_trust_the_test_signature() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    let o = f.run_with_key(&["--version", "v0.2.0", "--yes"], None);
    // The shipped key is a placeholder (refused as such) or the owner's real key (signature not valid).
    let t = text(&o);
    assert!(!o.status.success() && (t.contains("no release signing key set") || t.contains("signature on SHA256SUMS is not valid")), "{t}");
    assert_nothing_installed(&f);
}

#[test]
fn environment_key_override_is_refused() {
    if !arm64() { return; }
    let f = fixture(true, "new");
    let o = f.run_with_key(&["--version", "v0.2.0", "--dry-run"], Some(&test_pub()));
    assert!(!o.status.success() && text(&o).contains("environment overrides are refused"));
    assert_nothing_installed(&f);
}

#[test]
fn a_command_line_tool_that_rejects_the_signature_stops_the_install() {
    if !arm64() {
        return;
    }
    let f = fixture(true, "new");
    // Same release, but the packed `marsmelo` says its built-in key does not match.
    std::fs::write(f.root.join("built/marsmelo"), "#!/bin/sh\n[ \"$1\" = verify-release ] && exit 1\necho x\n").unwrap();
    let dir = tag_dir(&f);
    let tgz = dir.join("marsmelo-cli-v0.2.0-macos-arm64.tar.gz");
    assert!(Command::new("/usr/bin/tar").arg("-czf").arg(&tgz).arg("-C").arg(f.root.join("built")).arg("marsmelo").status().unwrap().success());
    let mut sums: String = std::fs::read_to_string(dir.join("SHA256SUMS"))
        .unwrap()
        .lines()
        .filter(|l| !l.contains("marsmelo-cli"))
        .map(|l| format!("{l}\n"))
        .collect();
    sums.push_str(&format!("{}  marsmelo-cli-v0.2.0-macos-arm64.tar.gz\n", sha256_bytes(&std::fs::read(&tgz).unwrap())));
    std::fs::write(dir.join("SHA256SUMS.sig"), sign_for_tests(SEED, sums.as_bytes()).1).unwrap();
    std::fs::write(dir.join("SHA256SUMS"), sums).unwrap();
    let o = f.run(&["--version", "v0.2.0", "--yes"]);
    assert!(!o.status.success() && text(&o).contains("does not accept the release signature"), "{}", text(&o));
    assert_nothing_installed(&f);
}

#[test]
fn plain_http_downloads_are_refused() {
    let f = fixture(true, "new");
    let o = Command::new("/bin/sh")
        .arg(script())
        .args(["--version", "v0.2.0", "--dry-run"])
        .env("MARSMELO_DL_BASE", "http://example.com/dl")
        .env("MARSMELO_APP_DIR", f.apps())
        .env("MARSMELO_NO_TTY", "1")
        .env("MARSMELO_NO_OPEN", "1")
        .env_remove("SSH_CONNECTION")
        .env_remove("SSH_TTY")
        .env("PATH", f.fake_path())
        .env("OPEN_LOG", f.root.join("open.log"))
        .env("TMPDIR", &f.root)
        .output()
        .unwrap();
    assert!(!o.status.success() && text(&o).contains("must use https"), "{}", text(&o));
    assert_nothing_installed(&f);
}
