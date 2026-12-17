//! mm-capture: screenshots of a screen region, only when the Accessibility
//! tree has nothing useful. Uses the system `screencapture` tool (needs the
//! Screen Recording permission) and `sips` to shrink the image. When Marsmelo's
//! own overlay is on screen, the window server draws the picture instead, with
//! those windows left out.

use anyhow::{Result, anyhow};
use base64::Engine;
use serde::Serialize;
use std::process::Command;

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

/// One on-screen window, as the window server lists it (no permission needed for these fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinInfo {
    pub id: u32,
    pub pid: i32,
    pub owner: String,
    /// 0 is an ordinary window; floating panels and overlays sit above it.
    pub layer: i32,
}

/// Every window currently on screen, front to back.
pub fn on_screen_windows() -> Vec<WinInfo> {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::window as cgw;
    let Some(list) = cgw::copy_window_info(cgw::kCGWindowListOptionOnScreenOnly, cgw::kCGNullWindowID) else {
        return vec![];
    };
    let (k_id, k_pid, k_owner, k_layer) = (
        CFString::from_static_string("kCGWindowNumber"),
        CFString::from_static_string("kCGWindowOwnerPID"),
        CFString::from_static_string("kCGWindowOwnerName"),
        CFString::from_static_string("kCGWindowLayer"),
    );
    let mut out = vec![];
    for item in list.iter() {
        let dict: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(*item as CFDictionaryRef) };
        let num = |k: &CFString| dict.find(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64());
        let Some(id) = num(&k_id).and_then(|n| u32::try_from(n).ok()) else { continue };
        let owner = dict.find(&k_owner).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default();
        out.push(WinInfo { id, pid: num(&k_pid).unwrap_or(0) as i32, owner, layer: num(&k_layer).unwrap_or(0) as i32 });
    }
    out
}

/// Windows that belong to Marsmelo's own overlay: the cursor layer, the countdown pill, the
/// Island, the command bar. They are Marsmelo-owned and float above ordinary windows (layer
/// above 0), which keeps the app's main window (layer 0) out of this list. Pure, so it is tested.
pub fn overlay_window_ids(wins: &[WinInfo], own_pid: i32) -> Vec<u32> {
    wins.iter()
        .filter(|w| w.layer != 0 && (w.pid == own_pid || w.owner.to_lowercase().starts_with("marsmelo")))
        .map(|w| w.id)
        .collect()
}

/// Draw every on-screen window except `hidden` into a JPEG at `path`.
fn capture_without(wins: &[WinInfo], hidden: &[u32], rect: (f64, f64, f64, f64), path: &std::path::Path) -> Result<()> {
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;
    use core_foundation::url::CFURL;
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use core_graphics::window as cgw;
    use foreign_types::ForeignType;
    use std::ffi::c_void;

    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(url: *const c_void, uti: *const c_void, count: usize, options: *const c_void) -> *mut c_void;
        fn CGImageDestinationAddImage(dest: *mut c_void, image: *const c_void, properties: *const c_void);
        fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
    }

    let ids: Vec<*const c_void> = wins.iter().filter(|w| !hidden.contains(&w.id)).map(|w| w.id as usize as *const c_void).collect();
    if ids.is_empty() {
        return Err(anyhow!("no windows to capture"));
    }
    let array: CFArray<*const c_void> = CFArray::from_copyable(&ids);
    let (x, y, w, h) = rect;
    let bounds = CGRect::new(&CGPoint::new(x, y), &CGSize::new(w.max(1.0), h.max(1.0)));
    let image = cgw::create_image_from_array(bounds, array, cgw::kCGWindowImageNominalResolution | cgw::kCGWindowImageShouldBeOpaque)
        .ok_or_else(|| anyhow!("the window server returned no image"))?;
    let url = CFURL::from_path(path, false).ok_or_else(|| anyhow!("bad screenshot path"))?;
    let uti = CFString::from_static_string("public.jpeg");
    unsafe {
        let dest = CGImageDestinationCreateWithURL(url.as_concrete_TypeRef() as *const c_void, uti.as_concrete_TypeRef() as *const c_void, 1, std::ptr::null());
        if dest.is_null() {
            return Err(anyhow!("could not write the screenshot"));
        }
        CGImageDestinationAddImage(dest, image.as_ptr() as *const c_void, std::ptr::null());
        let ok = CGImageDestinationFinalize(dest);
        core_foundation::base::CFRelease(dest as *const c_void);
        if !ok {
            return Err(anyhow!("could not write the screenshot"));
        }
    }
    Ok(())
}

/// Capture a region (screen points). `max_side` shrinks the longest side.
/// Marsmelo's own overlay windows (cursor, pill, Island, bar) are left out of the picture,
/// so a model never sees the HUD it is steering by. If the window server cannot draw
/// without them, the plain capture is used and `Shot::overlay_excluded` says so.
pub fn capture_region(x: f64, y: f64, w: f64, h: f64, max_side: u32) -> Result<Shot> {
    let dir = std::env::temp_dir().join("marsmelo");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("shot-{}.jpg", std::process::id()));
    let wins = on_screen_windows();
    let hidden = overlay_window_ids(&wins, std::process::id() as i32);
    let mut overlay_excluded = true;
    let mut done = false;
    if !hidden.is_empty() {
        match capture_without(&wins, &hidden, (x, y, w, h), &path) {
            Ok(()) => done = true,
            Err(_) => overlay_excluded = false,
        }
    }
    if !done {
        let region = format!("{},{},{},{}", x.round(), y.round(), w.round().max(1.0), h.round().max(1.0));
        let st = Command::new("/usr/sbin/screencapture").args(["-x", "-t", "jpg", "-R", &region]).arg(&path).status()?;
        if !st.success() || !path.exists() {
            return Err(anyhow!("screenshot failed (is Screen Recording allowed for Marsmelo?)"));
        }
    }
    let _ = Command::new("/usr/bin/sips")
        .args(["-Z", &max_side.to_string(), "-s", "formatOptions", "70"])
        .arg(&path)
        .output();
    let (px_w, px_h) = image_size(&path).unwrap_or((w as u32, h as u32));
    let bytes = std::fs::read(&path)?;
    let _ = std::fs::remove_file(&path);
    Ok(Shot { jpeg_b64: base64::engine::general_purpose::STANDARD.encode(bytes), x, y, w, h, px_w, px_h, overlay_excluded })
}

/// Capture the main display.
pub fn capture_screen(max_side: u32) -> Result<Shot> {
    let (w, h) = main_display_size().unwrap_or((1512.0, 982.0));
    capture_region(0.0, 0.0, w, h, max_side)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u32, pid: i32, owner: &str, layer: i32) -> WinInfo {
        WinInfo { id, pid, owner: owner.into(), layer }
    }

    #[test]
    fn only_floating_marsmelo_windows_are_overlay() {
        let wins = vec![
            win(1, 100, "Marsmelo", 3),      // overlay, pill, Island, bar
            win(2, 100, "Marsmelo", 0),      // the app's main window: an ordinary window, kept
            win(3, 200, "Safari", 0),
            win(4, 201, "Dock", 20),         // someone else's floating window: kept
            win(5, 300, "marsmelo-app", 25), // a dev build of the app
            win(6, 400, "Other", 5),
        ];
        assert_eq!(overlay_window_ids(&wins, 999), vec![1, 5]);
        // A floating window of our own process counts too.
        assert_eq!(overlay_window_ids(&wins, 400), vec![1, 5, 6]);
        assert!(overlay_window_ids(&[], 1).is_empty());
    }

    #[test]
    fn shot_maps_pixels_back_to_points() {
        let s = Shot { jpeg_b64: String::new(), x: 100.0, y: 50.0, w: 200.0, h: 100.0, px_w: 400, px_h: 200, overlay_excluded: true };
        assert_eq!(s.to_screen(200.0, 100.0), (200.0, 100.0));
    }

    #[test]
    fn drawing_from_a_window_list_writes_a_jpeg() {
        let wins = on_screen_windows();
        if wins.is_empty() {
            return; // no window server in this session
        }
        let path = std::env::temp_dir().join(format!("mm-capture-test-{}.jpg", std::process::id()));
        capture_without(&wins, &[], (0.0, 0.0, 120.0, 80.0), &path).expect("capture from the window list");
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF], "a JPEG starts with FF D8 FF");
        // Leaving every window out is an error, never an empty picture.
        let all: Vec<u32> = wins.iter().map(|w| w.id).collect();
        assert!(capture_without(&wins, &all, (0.0, 0.0, 10.0, 10.0), &path).is_err());
    }

    #[test]
    fn listing_windows_does_not_crash() {
        // The window server answers in a normal Mac session; a headless one just returns nothing.
        let _ = on_screen_windows();
    }
}
