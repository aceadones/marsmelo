//! The macOS backend: `screencapture` and `sips`.

use crate::Shot;
use anyhow::{Result, anyhow};
use base64::Engine;
use std::process::Command;

pub fn capture_region(x: f64, y: f64, w: f64, h: f64, max_side: u32) -> Result<Shot> {
    let dir = std::env::temp_dir().join("marsmelo");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("shot-{}.jpg", std::process::id()));
    let region = format!("{},{},{},{}", x.round(), y.round(), w.round().max(1.0), h.round().max(1.0));
    let st = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-t", "jpg", "-R", &region])
        .arg(&path)
        .status()?;
    if !st.success() || !path.exists() {
        return Err(anyhow!("screenshot failed (is Screen Recording allowed for Marsmelo?)"));
    }
    let _ = Command::new("/usr/bin/sips")
        .args(["-Z", &max_side.to_string(), "-s", "formatOptions", "70"])
        .arg(&path)
        .output();
    let (px_w, px_h) = image_size(&path).unwrap_or((w as u32, h as u32));
    let bytes = std::fs::read(&path)?;
    let _ = std::fs::remove_file(&path);
    Ok(Shot { jpeg_b64: base64::engine::general_purpose::STANDARD.encode(bytes), x, y, w, h, px_w, px_h })
}

fn image_size(path: &std::path::Path) -> Option<(u32, u32)> {
    let out = Command::new("/usr/bin/sips").args(["-g", "pixelWidth", "-g", "pixelHeight"]).arg(path).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let num = |k: &str| s.lines().find(|l| l.contains(k))?.split(':').nth(1)?.trim().parse::<u32>().ok();
    Some((num("pixelWidth")?, num("pixelHeight")?))
}

/// Main display size in points.
pub fn main_display_size() -> Option<(f64, f64)> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }
    let r = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    (r.w > 0.0).then_some((r.w, r.h))
}

/// Whether Screen Recording is allowed (macOS 10.15+).
pub fn screen_recording_allowed() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Ask macOS to show its Screen Recording prompt.
pub fn request_screen_recording() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    unsafe { CGRequestScreenCaptureAccess() }
}
