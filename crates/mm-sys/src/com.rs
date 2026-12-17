//! COM start-up for the current thread (Windows). UI Automation, the audio endpoint and the
//! shell all need it, and Marsmelo calls them from tokio worker threads, so every entry
//! point calls [`ensure`] first. It is cheap after the first call on a thread.

use std::cell::Cell;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

thread_local! {
    static READY: Cell<bool> = const { Cell::new(false) };
}

/// Join the multithreaded apartment on this thread (once). An already-initialised thread
/// (for example Tauri's UI thread, which is single-threaded) is fine: COM just says so.
pub fn ensure() {
    READY.with(|r| {
        if !r.get() {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            r.set(true);
        }
    });
}
