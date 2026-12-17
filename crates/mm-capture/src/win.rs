//! The Windows backend: copy the screen with GDI, shrink it and encode a JPEG in process.
//!
//! GDI sees everything a person sees except protected video (DRM) and some exclusive
//! full-screen games, which come out black. Windows Graphics Capture would cover more; it
//! is a possible later upgrade (docs/WINDOWS.md). There is no permission to ask for.

use crate::Shot;
use crate::imgops::{bgra_to_rgb, downscale_rgb, fit};
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use mm_sys::display;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};

pub fn main_display_size() -> Option<(f64, f64)> {
    let (w, h) = display::primary_pt();
    (w > 0.0).then_some((w, h))
}

/// Windows has no screen-recording permission.
pub fn screen_recording_allowed() -> bool {
    true
}

pub fn request_screen_recording() -> bool {
    true
}

/// The pixels of a screen rectangle (physical pixels) as BGRA, top row first.
fn grab(px: i32, py: i32, pw: i32, ph: i32) -> Result<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            bail!("could not reach the screen");
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, pw, ph);
        let old = SelectObject(mem, bmp.into());
        let copied = BitBlt(mem, 0, 0, pw, ph, Some(screen), px, py, SRCCOPY | CAPTUREBLT).is_ok();
        let mut buf = vec![0u8; pw as usize * ph as usize * 4];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pw,
                biHeight: -ph, // negative: rows run top to bottom
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = if copied { GetDIBits(mem, bmp, 0, ph as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) } else { 0 };
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !copied || lines == 0 {
            bail!("the screen copy failed");
        }
        Ok(buf)
    }
}

pub fn capture_region(x: f64, y: f64, w: f64, h: f64, max_side: u32) -> Result<Shot> {
    let (px, py) = (display::to_px(x).round() as i32, display::to_px(y).round() as i32);
    let (pw, ph) = ((display::to_px(w).round() as i32).max(1), (display::to_px(h).round() as i32).max(1));
    let bgra = grab(px, py, pw, ph).map_err(|e| anyhow!("screenshot failed: {e}"))?;
    let rgb = bgra_to_rgb(&bgra);
    let (nw, nh) = fit(pw as u32, ph as u32, max_side);
    let small = downscale_rgb(&rgb, pw as u32, ph as u32, nw, nh);
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 70)
        .encode(&small, nw as u16, nh as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| anyhow!("could not encode the screenshot: {e}"))?;
    Ok(Shot { jpeg_b64: base64::engine::general_purpose::STANDARD.encode(jpeg), x, y, w, h, px_w: nw, px_h: nh, overlay_excluded: false })
}
