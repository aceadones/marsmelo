//! Real macOS glass behind MarsMelo's small floating windows.
//!
//! On macOS 26 and later it is the system's own Liquid Glass (`NSGlassEffectView`); before that, an
//! always-active vibrancy layer (`NSVisualEffectView`). The glass is one native view that sits behind
//! the web page, and the page draws no background of its own. That is what makes a pill grow and shrink
//! smoothly: macOS animates the glass while the page's text stays still, and the window never resizes.
//!
//! On Windows there is no such view: the pages draw their own soft background instead.

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::AppHandle;

/// A rectangle inside a window, in points from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// True once a window has a native glass layer (the pages then draw no background).
static NATIVE: AtomicBool = AtomicBool::new(false);

/// Whether the pill pages sit on native glass.
#[tauri::command]
pub fn bar_glass() -> bool {
    NATIVE.load(Ordering::SeqCst)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{NATIVE, Shape};
    use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;
    use tauri::{AppHandle, Manager};

    /// The glass view of each window. Only ever used on the main thread; the windows live as long as the app.
    static VIEWS: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);

    unsafe extern "C" {
        fn objc_msgSend();
    }

    fn view(label: &str) -> Option<*mut AnyObject> {
        VIEWS.lock().unwrap().as_ref()?.get(label).map(|v| *v as *mut AnyObject)
    }

    fn on_main(app: &AppHandle, label: &str, f: impl FnOnce(*mut AnyObject, *mut AnyObject) + Send + 'static) {
        let Some(w) = app.get_webview_window(label) else { return };
        let Ok(ns) = w.ns_window() else { return };
        let ns = ns as usize;
        let _ = w.run_on_main_thread(move || unsafe {
            let win = ns as *mut AnyObject;
            if win.is_null() {
                return;
            }
            let content: *mut AnyObject = msg_send![win, contentView];
            if !content.is_null() {
                f(win, content);
            }
        });
    }

    unsafe fn rect_in(content: *mut AnyObject, s: Shape) -> NSRect {
        let b: NSRect = unsafe { msg_send![content, bounds] };
        let flipped: Bool = unsafe { msg_send![content, isFlipped] };
        let y = if flipped.as_bool() { s.y } else { b.size.height - s.y - s.h };
        NSRect::new(NSPoint::new(b.origin.x + s.x, b.origin.y + y), NSSize::new(s.w.max(1.0), s.h.max(1.0)))
    }

    unsafe fn string(s: &str) -> *mut AnyObject {
        let c = std::ffi::CString::new(s).unwrap_or_default();
        AnyClass::get(c"NSString").map_or(std::ptr::null_mut(), |k| unsafe { msg_send![k, stringWithUTF8String: c.as_ptr()] })
    }

    /// Run `f` inside an animation of `ms` with the same curve the pages use (`--ease` in island.css).
    unsafe fn animate(ms: u32, f: impl FnOnce()) {
        let (Some(ctx), Some(timing)) = (AnyClass::get(c"NSAnimationContext"), AnyClass::get(c"CAMediaTimingFunction")) else { return f() };
        unsafe {
            let _: () = msg_send![ctx, beginGrouping];
            let now: *mut AnyObject = msg_send![ctx, currentContext];
            let _: () = msg_send![now, setDuration: f64::from(ms) / 1000.0];
            // +functionWithControlPoints:::: has unnamed arguments, so it is sent by hand.
            let send: unsafe extern "C" fn(*const AnyClass, Sel, f32, f32, f32, f32) -> *mut AnyObject = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let curve = send(timing, sel!(functionWithControlPoints::::), 0.22, 0.9, 0.24, 1.0);
            let _: () = msg_send![now, setTimingFunction: curve];
            f();
            let _: () = msg_send![ctx, endGrouping];
        }
    }

    /// Put glass behind the page of `label`. `follow`: it keeps its margins when the window resizes.
    pub fn attach(app: &AppHandle, label: &str, at: Shape, radius: f64, follow: bool) {
        let name = label.to_string();
        on_main(app, label, move |_, content| unsafe {
            let liquid = AnyClass::get(c"NSGlassEffectView");
            let Some(cls) = liquid.or_else(|| AnyClass::get(c"NSVisualEffectView")) else { return };
            let v: *mut AnyObject = msg_send![cls, alloc];
            let v: *mut AnyObject = msg_send![v, initWithFrame: rect_in(content, at)];
            if v.is_null() {
                return;
            }
            if liquid.is_some() {
                let _: () = msg_send![v, setCornerRadius: radius];
            } else {
                let _: () = msg_send![v, setMaterial: 6isize]; // popover: follows light and dark
                let _: () = msg_send![v, setBlendingMode: 0isize]; // behind the window
                let _: () = msg_send![v, setState: 1isize]; // always active: never dims in the background
                let _: () = msg_send![v, setWantsLayer: true];
                let layer: *mut AnyObject = msg_send![v, layer];
                if !layer.is_null() {
                    let _: () = msg_send![layer, setCornerRadius: radius];
                    let _: () = msg_send![layer, setMasksToBounds: true];
                }
            }
            // Follow the window (width and height), or keep still under its top edge.
            let flipped: Bool = msg_send![content, isFlipped];
            let mask = if follow { 18usize } else if flipped.as_bool() { 32 } else { 8 };
            let _: () = msg_send![v, setAutoresizingMask: mask];
            let _: () = msg_send![content, addSubview: v, positioned: -1isize, relativeTo: std::ptr::null_mut::<AnyObject>()];
            VIEWS.lock().unwrap().get_or_insert_default().insert(name, v as usize);
            NATIVE.store(true, Ordering::SeqCst);
        });
    }

    /// Grow, shrink or move the glass. `ms` 0 does it at once.
    pub fn shape(app: &AppHandle, label: &str, to: Shape, ms: u32) {
        let name = label.to_string();
        on_main(app, label, move |_, content| unsafe {
            let Some(v) = view(&name) else { return };
            let r = rect_in(content, to);
            if ms == 0 {
                let _: () = msg_send![v, setFrame: r];
            } else {
                animate(ms, || {
                    let a: *mut AnyObject = msg_send![v, animator];
                    let _: () = msg_send![a, setFrame: r];
                });
            }
        });
    }

    /// Light, dark, or whatever the Mac is set to.
    pub fn theme(app: &AppHandle, label: &str, theme: &str) {
        let name = match theme {
            "light" => Some("NSAppearanceNameAqua"),
            "dark" => Some("NSAppearanceNameDarkAqua"),
            _ => None,
        };
        on_main(app, label, move |win, _| unsafe {
            let look: *mut AnyObject = match (name, AnyClass::get(c"NSAppearance")) {
                (Some(n), Some(k)) => msg_send![k, appearanceNamed: string(n)],
                _ => std::ptr::null_mut(),
            };
            let _: () = msg_send![win, setAppearance: look];
        });
    }

    /// Tint the glass ("make the pill red"), or clear glass again with `None`.
    pub fn tint(app: &AppHandle, label: &str, rgb: Option<(f64, f64, f64)>) {
        let name = label.to_string();
        on_main(app, label, move |_, _| unsafe {
            let (Some(v), Some(k)) = (view(&name), AnyClass::get(c"NSColor")) else { return };
            let can: Bool = msg_send![v, respondsToSelector: sel!(setTintColor:)];
            if !can.as_bool() {
                return;
            }
            let c: *mut AnyObject = match rgb {
                Some((r, g, b)) => msg_send![k, colorWithSRGBRed: r, green: g, blue: b, alpha: 0.72f64],
                None => std::ptr::null_mut(),
            };
            let _: () = msg_send![v, setTintColor: c];
        });
    }

    /// Fade the whole window (glass and page together).
    pub fn fade(app: &AppHandle, label: &str, to: f64, ms: u32) {
        on_main(app, label, move |win, _| unsafe {
            if ms == 0 {
                let _: () = msg_send![win, setAlphaValue: to];
            } else {
                animate(ms, || {
                    let a: *mut AnyObject = msg_send![win, animator];
                    let _: () = msg_send![a, setAlphaValue: to];
                });
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub use mac::{attach, fade, shape, theme, tint};

#[cfg(not(target_os = "macos"))]
mod other {
    use super::Shape;
    use tauri::AppHandle;
    pub fn attach(_: &AppHandle, _: &str, _: Shape, _: f64, _: bool) {}
    pub fn shape(_: &AppHandle, _: &str, _: Shape, _: u32) {}
    pub fn theme(_: &AppHandle, _: &str, _: &str) {}
    pub fn tint(_: &AppHandle, _: &str, _: Option<(f64, f64, f64)>) {}
    pub fn fade(_: &AppHandle, _: &str, _: f64, _: u32) {}
}
#[cfg(not(target_os = "macos"))]
pub use other::{attach, fade, shape, theme, tint};

/// "#rrggbb" as numbers from 0 to 1.
pub fn rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let part = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| f64::from(v) / 255.0);
    Some((part(0)?, part(2)?, part(4)?))
}

/// The pills follow MarsMelo's theme and the pill colour.
pub fn dress(app: &AppHandle, s: &mm_core::Settings) {
    for w in ["island", "barpill", "callpill", "bar"] {
        theme(app, w, &s.theme);
    }
    for w in ["island", "barpill", "callpill"] {
        tint(app, w, rgb(&s.pill_color));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn colours() {
        assert_eq!(super::rgb("#ff0000"), Some((1.0, 0.0, 0.0)));
        assert_eq!(super::rgb(""), None);
        assert_eq!(super::rgb("#zzzzzz"), None);
    }
}
