//! mm-sys: the few system services whose API differs between macOS and Windows and that
//! several crates need. Everything else platform-specific lives next to its feature
//! (`mm-ax`, `mm-input`, `mm-capture`).
//!
//! * [`secrets`]: keys and tokens in the system store (Keychain on a Mac, Credential
//!   Manager on Windows).
//! * [`redact`]: hide key-like text before it is shown or stored.
//! * [`fsperm`]: the data folder and its database files are private to the signed-in user.
//! * [`launch`]: "open Spotify" to something the Windows shell opens (built-in apps, then the Start menu).
//! * [`programs`]: find `npx`, `codex` and friends from an app that has no terminal PATH.
//! * [`startmenu`]: the Windows Start menu as an app list (plain file reading, tested everywhere).
//! * [`display`]: Windows only. Marsmelo's coordinates are "points" on every OS; on Windows a
//!   point is a physical pixel divided by the display scale, so one unit means the same
//!   thing to the window overlay, the screenshots and the pointer.
//! * [`com`]: Windows only. Per-thread COM start-up.
//! * [`proc`]: Windows only. Which processes and windows exist, by name and id (the Mac has
//!   `lsappinfo` and NSWorkspace for this).
//! * [`single`]: Windows only. Opening Marsmelo twice shows the copy that is running.

pub mod data_reset;
pub mod fsperm;
pub mod launch;
pub mod programs;
pub mod redact;
pub mod secrets;
pub mod startmenu;

#[cfg(windows)]
pub mod com;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod proc;
#[cfg(windows)]
pub mod single;

/// Ask through the operating system, independently of the webview.
pub fn native_confirm(title: &str, message: &str) -> bool {
    native_confirm_until(title, message, || false)
}

/// [`native_confirm`] that closes the question by itself, as a "no", once `stop` says so
/// (the person pressed Stop, or whoever asked has gone).
pub fn native_confirm_until(title: &str, message: &str, stop: impl Fn() -> bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut ask = std::process::Command::new("/usr/bin/osascript");
        ask.args(["-e", "on run argv\n display alert (item 1 of argv) message (item 2 of argv) as warning buttons {\"Cancel\", \"Continue\"} default button \"Cancel\" cancel button \"Cancel\"\nend run", title, message]);
        confirm_child(ask, stop)
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IDNO, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW, PostMessageW, WM_COMMAND};
        use windows::core::{PCWSTR, w};
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
        let (title, message) = (wide(title), wide(message));
        // On top: the task works in another app, and a question that opens behind it looks like a hang.
        let style = MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        let title2 = title.clone();
        let ask = std::thread::spawn(move || unsafe { MessageBoxW(None, PCWSTR(message.as_ptr()), PCWSTR(title2.as_ptr()), style) == IDYES });
        while !ask.is_finished() {
            if stop() {
                // Press its "No". `#32770` is the window class of every message box.
                unsafe {
                    if let Ok(h) = FindWindowW(w!("#32770"), PCWSTR(title.as_ptr())) {
                        let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(IDNO.0 as usize), LPARAM(0));
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        ask.join().unwrap_or(false) && !stop()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    { let _ = (title, message, stop); false }
}

/// Run a question as a child process: its success is a yes. `stop` ends it as a no.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn confirm_child(mut ask: std::process::Command, stop: impl Fn() -> bool) -> bool {
    let Ok(mut child) = ask.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() else { return false };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && !stop(),
            Ok(None) if !stop() => std::thread::sleep(std::time::Duration::from_millis(50)),
            // Stopped, or its state cannot be read: close it, and take that as a no.
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(all(test, unix))]
mod confirm_tests {
    use super::confirm_child;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn the_answer_is_the_exit_status() {
        assert!(confirm_child(sh("exit 0"), || false));
        assert!(!confirm_child(sh("exit 1"), || false));
        assert!(!confirm_child(Command::new("/nowhere/at/all"), || false));
    }

    #[test]
    fn stop_closes_an_open_question_as_a_no() {
        let t0 = Instant::now();
        assert!(!confirm_child(sh("exec sleep 20"), || t0.elapsed() > Duration::from_millis(200)));
        assert!(t0.elapsed() < Duration::from_secs(5), "it must not wait for an answer after Stop");
        // A yes that arrives together with Stop is still a no.
        assert!(!confirm_child(sh("exit 0"), || true));
    }
}
