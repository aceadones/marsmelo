//! mm-sys: the few system services whose API differs between macOS and Windows and that
//! several crates need. Everything else platform-specific lives next to its feature
//! (`mm-ax`, `mm-input`, `mm-capture`).
//!
//! * [`secrets`]: keys and tokens in the system store (Keychain on a Mac, Credential
//!   Manager on Windows).
//! * [`redact`]: hide key-like text before it is shown or stored.
//! * [`fsperm`]: the data folder and its database files are private to the signed-in user.
//! * [`launch`]: "open Spotify" to something the Windows shell opens (built-in apps, then the Start menu).
//! * [`startmenu`]: the Windows Start menu as an app list (plain file reading, tested everywhere).
//! * [`display`]: Windows only. Marsmelo's coordinates are "points" on every OS; on Windows a
//!   point is a physical pixel divided by the display scale, so one unit means the same
//!   thing to the window overlay, the screenshots and the pointer.
//! * [`com`]: Windows only. Per-thread COM start-up.
//! * [`proc`]: Windows only. Which processes and windows exist, by name and id (the Mac has
//!   `lsappinfo` and NSWorkspace for this).

pub mod data_reset;
pub mod fsperm;
pub mod launch;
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
    // One box at a time: two questions on top of each other are easy to answer wrongly.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/osascript")
            .args(["-e", "on run argv\n display alert (item 1 of argv) message (item 2 of argv) as warning buttons {\"Cancel\", \"Continue\"} default button \"Cancel\" cancel button \"Cancel\"\nend run", title, message])
            .status().is_ok_and(|status| status.success())
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_DEFBUTTON2, MB_ICONWARNING, IDYES};
        use windows::core::PCWSTR;
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let message: Vec<u16> = message.encode_utf16().chain([0]).collect();
        unsafe { MessageBoxW(None, PCWSTR(message.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING) == IDYES }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    { let _ = (title, message); false }
}
