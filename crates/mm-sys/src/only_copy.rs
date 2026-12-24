//! One running app per data folder.
//!
//! The first copy holds a lock file. A second one (a click on the icon while Marsmelo sits in the tray, or
//! the copy still on the disk image) asks the first to show its window and then closes, instead of putting a
//! second island, a second tray icon and a second set of shortcuts on the screen.
//!
//! The files live in the temporary folder of this user, not in the data folder, so they never get in the way
//! of "Delete all data". If anything about them fails the app simply opens, as it always did.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Held by the running app for as long as it lives.
pub struct OnlyCopy {
    _lock: Option<File>,
    show: PathBuf,
}

impl OnlyCopy {
    /// Did another copy ask for our window since the last call? Taking the request also answers it.
    pub fn asked_to_show(&self) -> bool {
        std::fs::remove_file(&self.show).is_ok()
    }
}

/// How long a second copy waits: long enough for one that is closing (an update, a restart) to be gone.
pub const PATIENCE: Duration = Duration::from_secs(8);
/// After the answer "here is my window": the one who gave it may have been on its way out.
const LAST_LOOK: Duration = Duration::from_millis(1500);

/// The lock when this is the only copy, or None when another one is open and was asked to show itself.
pub fn claim(data: &Path, patience: Duration) -> Option<OnlyCopy> {
    claim_in(&std::env::temp_dir(), data, patience, LAST_LOOK)
}

fn claim_in(dir: &Path, data: &Path, patience: Duration, last_look: Duration) -> Option<OnlyCopy> {
    let data = data.canonicalize().unwrap_or_else(|_| data.to_path_buf());
    let id: String = Sha256::digest(data.to_string_lossy().as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let show = dir.join(format!("marsmelo-{id}.show"));
    let Ok(lock) = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join(format!("marsmelo-{id}.lock"))) else {
        return Some(OnlyCopy { _lock: None, show });
    };
    let mine = |lock: File| {
        let _ = std::fs::remove_file(&show);
        Some(OnlyCopy { _lock: Some(lock), show: show.clone() })
    };
    let mut until = Instant::now() + patience;
    let mut asked = false;
    loop {
        match lock.try_lock() {
            Ok(()) => return mine(lock),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(_) => return Some(OnlyCopy { _lock: None, show }),
        }
        if !asked {
            // Windows lets only the program the person just used bring a window to the front: pass that on.
            #[cfg(windows)]
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            asked = std::fs::write(&show, b"").is_ok();
        } else if !show.exists() {
            until = until.min(Instant::now() + last_look);
        }
        if Instant::now() >= until {
            let _ = std::fs::remove_file(&show);
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mm-only-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    const SHORT: Duration = Duration::from_millis(400);
    const LOOK: Duration = Duration::from_millis(100);

    #[test]
    fn a_second_copy_asks_the_first_for_its_window_and_closes() {
        let d = dir("second");
        let first = claim_in(&d, &d.join("data"), SHORT, LOOK).unwrap();
        assert!(!first.asked_to_show());
        let d2 = d.clone();
        let second = std::thread::spawn(move || {
            let t = Instant::now();
            (claim_in(&d2, &d2.join("data"), Duration::from_secs(20), LOOK).is_none(), t.elapsed())
        });
        while !first.asked_to_show() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (closed, took) = second.join().unwrap();
        assert!(closed && took < Duration::from_secs(5), "it closes soon after the answer: {took:?}");
        // Another data folder is another Marsmelo.
        assert!(claim_in(&d, &d.join("other"), SHORT, LOOK).is_some());
        // Nobody answers (the first one hangs): it still gives up.
        assert!(claim_in(&d, &d.join("data"), SHORT, LOOK).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_copy_that_replaces_a_closing_one_opens() {
        let d = dir("update");
        let old = claim_in(&d, &d.join("data"), SHORT, LOOK).unwrap();
        let t = std::thread::spawn(move || {
            // On its way out, and it even answers the request first.
            std::thread::sleep(Duration::from_millis(120));
            let _ = old.asked_to_show();
            std::thread::sleep(Duration::from_millis(60));
        });
        let new = claim_in(&d, &d.join("data"), Duration::from_secs(5), Duration::from_millis(1000));
        assert!(new.is_some(), "after an update there must be one app, not none");
        t.join().unwrap();
        assert!(!new.unwrap().asked_to_show(), "its own request is not left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_a_usable_folder_the_app_just_opens() {
        assert!(claim_in(Path::new("/no/such/folder"), Path::new("/data"), SHORT, LOOK).is_some());
    }
}
