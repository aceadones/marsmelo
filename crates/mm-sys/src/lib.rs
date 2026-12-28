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

pub mod clipboard;
pub mod only_copy;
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

/// Ask through the operating system, independently of the webview.
pub fn native_confirm(title: &str, message: &str) -> bool {
    native_confirm_unless(title, message, || false)
}

static CLOSE_CONFIRMS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Marsmelo is closing: take down an open question box (it counts as "no"), so it is not left on the screen
/// with nobody to hear the answer.
pub fn close_confirms() {
    CLOSE_CONFIRMS.store(true, std::sync::atomic::Ordering::SeqCst);
    // The thread that shows the box looks every 50 ms.
    std::thread::sleep(std::time::Duration::from_millis(120));
}

/// [`native_confirm`], with a way out: when `cancelled` turns true (Stop was pressed) the box closes and the
/// answer is no.
pub fn native_confirm_unless(title: &str, message: &str, cancelled: impl Fn() -> bool) -> bool {
    // One box at a time: two questions on top of each other are easy to answer wrongly.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let cancelled = || cancelled() || CLOSE_CONFIRMS.load(std::sync::atomic::Ordering::SeqCst);
    let _one = loop {
        if cancelled() {
            return false;
        }
        match ONE.try_lock() {
            Ok(g) => break g,
            Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    };
    #[cfg(target_os = "macos")]
    {
        let mut c = std::process::Command::new("/usr/bin/osascript");
        c.args(["-e", "on run argv\n display alert (item 1 of argv) message (item 2 of argv) as warning buttons {\"Cancel\", \"Continue\"} default button \"Cancel\" cancel button \"Cancel\"\nend run", title, message]);
        // It prints which button was pressed: that is not for Marsmelo's own output.
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        wait_unless(c, cancelled)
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
            if cancelled() {
                // Press its "No". `#32770` is the window class of every message box.
                unsafe {
                    if let Ok(h) = FindWindowW(w!("#32770"), PCWSTR(title.as_ptr())) {
                        let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(IDNO.0 as usize), LPARAM(0));
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        ask.join().unwrap_or(false) && !cancelled()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    { let _ = (title, message); false }
}

/// Run a program until it ends (true: it succeeded) or until `cancelled`, which ends it.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn wait_unless(mut c: std::process::Command, cancelled: impl Fn() -> bool) -> bool {
    let Ok(mut child) = c.spawn() else { return false };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && !cancelled(),
            Ok(None) if !cancelled() => std::thread::sleep(std::time::Duration::from_millis(50)),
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
    #[test]
    fn a_question_box_closes_when_stop_is_pressed() {
        let sleep = |s: &str| { let mut c = std::process::Command::new("/bin/sleep"); c.arg(s); c };
        let t = std::time::Instant::now();
        assert!(!super::wait_unless(sleep("20"), || t.elapsed().as_millis() > 150));
        assert!(t.elapsed().as_secs() < 3);
        assert!(super::wait_unless(sleep("0"), || false));
        assert!(!super::wait_unless(std::process::Command::new("/usr/bin/false"), || false));
        assert!(!super::wait_unless(std::process::Command::new("/nowhere/at/all"), || false));
        assert!(!super::wait_unless(sleep("0"), || true), "a yes that arrives together with Stop is still a no");
    }
}
