//! System helpers for instant commands: media keys, quitting and hiding apps,
//! volume, opening a web page in a chosen browser.
//!
//! The types and names are shared; each OS does the work in `mac.rs` or `win.rs`.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use win as platform;

pub use platform::{hide_app, media_key, open_url_in, quit_app, running_apps, set_dark, set_muted, set_volume};
#[cfg(target_os = "macos")]
pub use mac::{frontmost_pid, installed_bundle_path, running_bundle_path};
#[cfg(windows)]
pub use win::{empty_recycle_bin, find_pid, toggle_zoom};

/// A key on the top row of a keyboard that is not a normal key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    VolumeUp,
    VolumeDown,
    BrightnessUp,
    BrightnessDown,
    Mute,
    PlayPause,
    Next,
    Previous,
}

impl MediaKey {
    pub fn from_name(n: &str) -> Option<MediaKey> {
        Some(match n {
            "volume_up" => MediaKey::VolumeUp,
            "volume_down" => MediaKey::VolumeDown,
            "brightness_up" => MediaKey::BrightnessUp,
            "brightness_down" => MediaKey::BrightnessDown,
            "mute" => MediaKey::Mute,
            "play_pause" => MediaKey::PlayPause,
            "next" => MediaKey::Next,
            "previous" => MediaKey::Previous,
            _ => return None,
        })
    }
}

/// An app with a Dock icon (Mac) or a taskbar window (Windows) that is running now.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RunningApp {
    pub name: String,
    /// The Mac bundle id; on Windows the program's file name ("spotify.exe").
    pub bundle_id: Option<String>,
    pub pid: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_words() {
        assert_eq!(MediaKey::from_name("play_pause"), Some(MediaKey::PlayPause));
        assert!(MediaKey::from_name("nope").is_none());
    }
}
