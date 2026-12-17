//! mm-capture: screenshots of a screen region, only when the accessibility
//! tree has nothing useful.
//!
//! macOS: the system `screencapture` tool (needs the Screen Recording permission) and `sips`
//! to shrink the image. Windows: a GDI copy of the screen, shrunk and JPEG-encoded in
//! process (no permission exists or is needed). Regions are in points on both.

mod imgops;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use win as platform;
#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("mm-capture supports macOS and Windows only");

pub use platform::{main_display_size, request_screen_recording, screen_recording_allowed};

use anyhow::Result;
use base64::Engine;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Shot {
    /// JPEG, base64.
    pub jpeg_b64: String,
    /// Screen points covered by the image.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Pixel size of the image after shrinking.
    pub px_w: u32,
    pub px_h: u32,
    /// True when Marsmelo's own overlay windows are known to be absent from the picture.
    pub overlay_excluded: bool,
}

impl Shot {
    /// Map a pixel in the image back to screen points.
    pub fn to_screen(&self, px: f64, py: f64) -> (f64, f64) {
        (self.x + px * self.w / self.px_w.max(1) as f64, self.y + py * self.h / self.px_h.max(1) as f64)
    }
    /// The JPEG itself (not base64).
    pub fn jpeg_bytes(&self) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(&self.jpeg_b64).unwrap_or_default()
    }
    pub fn data_url(&self) -> String {
        format!("data:image/jpeg;base64,{}", self.jpeg_b64)
    }
}

/// Capture a region (screen points). `max_side` shrinks the longest side.
pub fn capture_region(x: f64, y: f64, w: f64, h: f64, max_side: u32) -> Result<Shot> {
    platform::capture_region(x, y, w, h, max_side)
}

/// Capture the main display.
pub fn capture_screen(max_side: u32) -> Result<Shot> {
    let (w, h) = main_display_size().unwrap_or((1512.0, 982.0));
    capture_region(0.0, 0.0, w, h, max_side)
}
