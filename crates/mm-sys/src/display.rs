//! Screen scale (Windows). Windows reports pixels; Marsmelo's overlay, screenshots and
//! pointer all speak points = pixels / scale, like the Mac (150% display: 1 point = 1.5 px).
//! The scale of the primary display is used everywhere; a second display with a different
//! scale is a known gap (docs/WINDOWS.md).

use std::sync::OnceLock;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

/// Make this process report real pixels instead of letting Windows lie about them.
/// Tauri already does this; the command-line tool does not. Safe to call twice.
pub fn ensure_dpi_aware() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    });
}

/// Pixels per point (1.0 at 100%, 1.5 at 150%).
pub fn scale() -> f64 {
    ensure_dpi_aware();
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 }
}

/// Points to pixels.
pub fn to_px(v: f64) -> f64 {
    v * scale()
}

/// Pixels to points.
pub fn to_pt(v: f64) -> f64 {
    v / scale()
}

/// The primary display in pixels.
pub fn primary_px() -> (i32, i32) {
    ensure_dpi_aware();
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// The primary display in points.
pub fn primary_pt() -> (f64, f64) {
    let (w, h) = primary_px();
    (to_pt(w as f64), to_pt(h as f64))
}
