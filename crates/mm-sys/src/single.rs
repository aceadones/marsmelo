//! One Marsmelo at a time (Windows). A Mac brings the running app forward by itself; Windows starts
//! a second copy, which would share the data folder and fight over the shortcuts.
//!
//! The first copy owns a named event and waits on it. A later copy finds the event, sets it ("show
//! yourself") and leaves. Windows removes the event when the first copy ends, however it ends.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::w;

/// Held by the running copy.
pub struct Running(Option<HANDLE>);

// A kernel handle: any thread may wait on it.
unsafe impl Send for Running {}

/// `None` when Marsmelo is already running: it has been asked to come forward, and this copy should end.
pub fn claim() -> Option<Running> {
    unsafe {
        let Ok(h) = CreateEventW(None, false, false, w!("Local\\Marsmelo.show")) else { return Some(Running(None)) };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
            return None;
        }
        Some(Running(Some(h)))
    }
}

impl Running {
    /// Blocks until another copy asks this one to come forward. False when that can never happen.
    pub fn wait(&self) -> bool {
        self.0.is_some_and(|h| unsafe { WaitForSingleObject(h, INFINITE) } == WAIT_OBJECT_0)
    }
}
