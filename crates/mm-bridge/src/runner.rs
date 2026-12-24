//! Running an [`Invocation`]: real (`osascript`, `shortcuts`) or mocked in tests.

use crate::{BridgeError, Invocation};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub trait Runner: Send + Sync {
    /// Run to completion; return trimmed stdout. Must stop early when `cancelled()` is true.
    fn run(&self, inv: &Invocation, timeout_secs: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<String, BridgeError>;
}

/// The real runner.
#[derive(Default)]
pub struct OsaRunner;

const MAX_OUTPUT: usize = 20_000;

impl Runner for OsaRunner {
    fn run(&self, inv: &Invocation, timeout_secs: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<String, BridgeError> {
        if cfg!(windows) {
            let _ = (inv, timeout_secs, cancelled);
            return Err(BridgeError::new("unavailable", "App bridges (Mail, Notes, Calendar and so on) only exist on a Mac. Use the click-based way instead."));
        }
        // Optional input for a shortcut goes through a temp file, never the command line.
        let mut temp: Option<std::path::PathBuf> = None;
        let (prog, mut args) = inv.command();
        if let Invocation::Shortcuts { input: Some(text), .. } = inv {
            let p = std::env::temp_dir().join(format!("marsmelo-shortcut-{}-{}.txt", std::process::id(), nanos()));
            std::fs::write(&p, text).map_err(|e| BridgeError::new("spawn_failed", format!("cannot write shortcut input: {e}")))?;
            args.push("--input-path".into());
            args.push(p.to_string_lossy().into_owned());
            temp = Some(p);
        }
        let result = spawn_and_wait(prog, &args, timeout_secs, cancelled);
        if let Some(p) = temp {
            let _ = std::fs::remove_file(p);
        }
        result
    }
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// The first [`MAX_OUTPUT`] bytes. The rest is read and dropped: closing the pipe early would end the
/// program with an error, and a long note or mail would come back as a failure.
fn read_start(pipe: Option<impl Read>) -> Vec<u8> {
    let mut b = Vec::new();
    if let Some(mut s) = pipe {
        let _ = s.by_ref().take(MAX_OUTPUT as u64).read_to_end(&mut b);
        let _ = std::io::copy(&mut s, &mut std::io::sink());
    }
    b
}

fn spawn_and_wait(prog: &str, args: &[String], timeout_secs: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<String, BridgeError> {
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| BridgeError::new("spawn_failed", format!("cannot start {prog}: {e}")))?;
    let so = child.stdout.take();
    let se = child.stderr.take();
    let out_t = std::thread::spawn(move || read_start(so));
    let err_t = std::thread::spawn(move || read_start(se));
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {}
            Err(e) => return Err(BridgeError::new("spawn_failed", e.to_string())),
        }
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BridgeError::new("cancelled", "stopped"));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BridgeError::new("timeout", format!("{prog} took longer than {timeout_secs} seconds")));
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    let stdout = String::from_utf8_lossy(&out_t.join().unwrap_or_default()).trim().to_string();
    let stderr = String::from_utf8_lossy(&err_t.join().unwrap_or_default()).trim().to_string();
    if status.success() {
        Ok(stdout)
    } else {
        Err(classify_failure(&stderr))
    }
}

/// Turn an osascript / shortcuts error message into a stable code and a friendly message.
pub fn classify_failure(stderr: &str) -> BridgeError {
    let s = stderr.trim();
    let low = s.to_lowercase();
    if s.contains("-1743") || low.contains("not authorized to send apple events") {
        return BridgeError::new("automation_denied", "macOS blocked Marsmelo from controlling that app (error -1743). Allow it under Automation in Privacy & Security.");
    }
    if low.contains("allow javascript from apple events") || low.contains("javascript from apple events") {
        return BridgeError::new("js_disabled", "The browser blocks JavaScript from Apple Events. Safari: Develop > Allow JavaScript from Apple Events. Chrome: View > Developer > Allow JavaScript from Apple Events.");
    }
    if s.contains("(9001)") {
        return BridgeError::new("not_found", brief(s));
    }
    if s.contains("(-43)") || s.contains("(-1728)") || low.contains("can't get") && low.contains("file") {
        return BridgeError::new("not_found", format!("Not found: {}", brief(s)));
    }
    if s.contains("(-600)") || low.contains("application isn't running") {
        return BridgeError::new("app_not_running", format!("The app is not running: {}", brief(s)));
    }
    if s.contains("(-1712)") || low.contains("timed out") {
        return BridgeError::new("timeout", format!("The app did not answer in time: {}", brief(s)));
    }
    BridgeError::new("script_error", brief(s))
}

fn brief(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 400 { format!("{}…", one.chars().take(400).collect::<String>()) } else { one }
}

/// A runner for tests: records invocations and returns canned output.
#[derive(Default)]
pub struct MockRunner {
    pub calls: std::sync::Mutex<Vec<Invocation>>,
    pub reply: std::sync::Mutex<Option<Result<String, BridgeError>>>,
}

impl MockRunner {
    pub fn replying(r: Result<String, BridgeError>) -> Self {
        MockRunner { calls: Default::default(), reply: std::sync::Mutex::new(Some(r)) }
    }
    pub fn calls(&self) -> Vec<Invocation> {
        self.calls.lock().unwrap().clone()
    }
}

impl Runner for MockRunner {
    fn run(&self, inv: &Invocation, _t: u64, _c: &(dyn Fn() -> bool + Sync)) -> Result<String, BridgeError> {
        self.calls.lock().unwrap().push(inv.clone());
        self.reply.lock().unwrap().clone().unwrap_or_else(|| Ok(String::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_error_codes() {
        let e = classify_failure("execution error: Not authorized to send Apple events to Mail. (-1743)");
        assert_eq!(e.code, "automation_denied");
        assert_eq!(classify_failure("execution error: Safari got an error: Allow JavaScript from Apple Events in the Develop menu. (12)").code, "js_disabled");
        assert_eq!(classify_failure("execution error: Finder got an error: Can't get alias \"x\". (-1728)").code, "not_found");
        assert_eq!(classify_failure("execution error: No match. (9001)").code, "not_found");
        assert_eq!(classify_failure("Application isn't running. (-600)").code, "app_not_running");
        assert_eq!(classify_failure("AppleEvent timed out. (-1712)").code, "timeout");
        assert_eq!(classify_failure("syntax error").code, "script_error");
    }

    #[test]
    #[cfg(unix)]
    fn a_long_answer_is_cut_not_failed() {
        let args = ["-c".to_string(), "head -c 300000 /dev/zero | tr '\\0' x".to_string()];
        let out = spawn_and_wait("/bin/bash", &["-o".into(), "pipefail".into(), args[0].clone(), args[1].clone()], 20, &|| false).unwrap();
        assert_eq!(out.len(), MAX_OUTPUT);
    }

    /// The one smoke test that touches the real binary: read-only, changes nothing.
    #[test]
    #[cfg(target_os = "macos")]
    fn osascript_smoke() {
        let out = OsaRunner.run(&Invocation::AppleScript("return 1".into()), 20, &|| false).unwrap();
        assert_eq!(out, "1");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn cancel_kills_the_child() {
        let r = OsaRunner.run(&Invocation::AppleScript("delay 30".into()), 60, &|| true);
        assert_eq!(r.unwrap_err().code, "cancelled");
    }
}
