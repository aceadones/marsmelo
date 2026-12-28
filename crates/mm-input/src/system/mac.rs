//! macOS system helpers: media keys, quitting and hiding apps, volume, a web page in a chosen browser.

use super::{MediaKey, RunningApp};
use crate::MARSMELO_EVENT_TAG;
use anyhow::{Result, anyhow, bail};
use objc2_app_kit::{NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSEventType, NSWorkspace};
use objc2_foundation::NSPoint;
use std::ffi::c_void;

impl MediaKey {
    /// NX_KEYTYPE_* from IOKit's ev_keymap.h.
    pub fn nx_code(self) -> i64 {
        match self {
            MediaKey::VolumeUp => 0,
            MediaKey::VolumeDown => 1,
            MediaKey::BrightnessUp => 2,
            MediaKey::BrightnessDown => 3,
            MediaKey::Mute => 7,
            MediaKey::PlayPause => 16,
            MediaKey::Next => 17,
            MediaKey::Previous => 18,
        }
    }
}


/// The `data1` word of a system-defined key event: key code in the high half,
/// 0xA00 for key down and 0xB00 for key up in the low half.
pub(crate) fn media_data1(code: i64, down: bool) -> i64 {
    (code << 16) | if down { 0xA00 } else { 0xB00 }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
}

const HID_EVENT_TAP: u32 = 0;
const EVENT_SOURCE_USER_DATA: u32 = 42;

fn post_media(code: i64, down: bool) -> Result<()> {
    let data1 = media_data1(code, down);
    let flags = NSEventModifierFlags::from_bits_retain(if down { 0xA00 } else { 0xB00 });
    // NSEventTypeSystemDefined with subtype 8 is how the OS describes media keys.
    let ev = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::SystemDefined,
        NSPoint::new(0.0, 0.0),
        flags,
        0.0,
        0,
        None,
        8,
        data1 as isize,
        -1,
    )
    .ok_or_else(|| anyhow!("could not build the media key event"))?;
    let cg: *mut c_void = unsafe { objc2::msg_send![&*ev, CGEvent] };
    if cg.is_null() {
        bail!("media key event has no CGEvent");
    }
    unsafe {
        CGEventSetIntegerValueField(cg, EVENT_SOURCE_USER_DATA, MARSMELO_EVENT_TAG);
        CGEventPost(HID_EVENT_TAP, cg);
    }
    Ok(())
}

/// Press and release a media key (volume, brightness, play/pause, ...).
pub fn media_key(key: MediaKey) -> Result<()> {
    post_media(key.nx_code(), true)?;
    std::thread::sleep(std::time::Duration::from_millis(15));
    post_media(key.nx_code(), false)
}

fn osascript(script: &str) -> Result<String> {
    let out = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output()?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Output volume 0 to 100.
pub fn set_volume(level: u8) -> Result<()> {
    osascript(&format!("set volume output volume {}", level.min(100)))?;
    Ok(())
}

pub fn set_muted(muted: bool) -> Result<()> {
    osascript(&format!("set volume output muted {muted}"))?;
    Ok(())
}

/// Dark or light appearance for the whole Mac, at once.
pub fn set_dark(dark: bool) -> Result<()> {
    type Get = unsafe extern "C" fn() -> bool;
    type Set = unsafe extern "C" fn(bool);
    unsafe extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut c_void;
        fn dlsym(lib: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }
    // The call behind the switch in System Settings: no permission needed and nothing to wait for. It is not
    // a documented one, so it is looked up by name and checked afterwards.
    let done = unsafe {
        let lib = dlopen(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(), 1);
        let (get, set) = if lib.is_null() {
            (std::ptr::null_mut(), std::ptr::null_mut())
        } else {
            (dlsym(lib, c"SLSGetAppearanceThemeLegacy".as_ptr()), dlsym(lib, c"SLSSetAppearanceThemeLegacy".as_ptr()))
        };
        !get.is_null() && !set.is_null() && {
            std::mem::transmute::<*mut c_void, Set>(set)(dark);
            std::mem::transmute::<*mut c_void, Get>(get)() == dark
        }
    };
    if !done {
        osascript(&format!("tell application \"System Events\" to tell appearance preferences to set dark mode to {dark}"))?;
    }
    Ok(())
}

fn running(target: &str) -> Vec<objc2::rc::Retained<objc2_app_kit::NSRunningApplication>> {
    let want = target.to_lowercase();
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| {
            a.bundleIdentifier().is_some_and(|b| b.to_string().to_lowercase() == want)
                || a.localizedName().is_some_and(|n| n.to_string().to_lowercase() == want)
        })
        .collect()
}

/// Where an application is installed, whether or not it is running.
pub fn installed_bundle_path(bundle_id: &str) -> Option<std::path::PathBuf> {
    let id = objc2_foundation::NSString::from_str(bundle_id);
    let url = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&id)?;
    Some(std::path::PathBuf::from(url.path()?.to_string()))
}

/// Bundle path of a running application, including tray-only apps.
pub fn running_bundle_path(bundle_id: &str) -> Option<std::path::PathBuf> {
    running(bundle_id).into_iter().find_map(|app| {
        if app.bundleIdentifier()?.to_string() != bundle_id { return None; }
        Some(std::path::PathBuf::from(app.bundleURL()?.path()?.to_string()))
    })
}

/// Regular (Dock) apps that are running, without this process. Names only, no windows.
/// Pid of the app macOS has in front (the one whose menu bar shows), even when none of its
/// windows has keyboard focus: an empty desktop, Stage Manager, right after a Space switch.
pub fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier())
}

pub fn running_apps() -> Vec<RunningApp> {
    let me = std::process::id() as i32;
    let mut out: Vec<RunningApp> = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular && a.processIdentifier() != me)
        .filter_map(|a| {
            Some(RunningApp {
                name: a.localizedName()?.to_string(),
                bundle_id: a.bundleIdentifier().map(|b| b.to_string()),
                pid: a.processIdentifier(),
            })
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Ask an app (bundle id or name) to quit, like Cmd+Q: it may still ask to save.
pub fn quit_app(target: &str) -> Result<()> {
    let apps = running(target);
    if apps.is_empty() {
        bail!("{target} is not running");
    }
    for a in &apps {
        a.terminate();
    }
    Ok(())
}

pub fn hide_app(target: &str) -> Result<()> {
    let apps = running(target);
    if apps.is_empty() {
        bail!("{target} is not running");
    }
    for a in &apps {
        a.hide();
    }
    Ok(())
}

/// Open a web page in a specific app (a browser).
pub fn open_url_in(app: &str, url: &str) -> Result<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        bail!("only http(s) links can be opened");
    }
    let arg = if app.contains('.') && !app.contains(' ') { "-b" } else { "-a" };
    let out = std::process::Command::new("/usr/bin/open").arg(arg).arg(app).arg(url).output()?;
    if !out.status.success() {
        bail!("could not open {url} in {app}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_words() {
        assert_eq!(media_data1(16, true), 0x10_0A00);
        assert_eq!(media_data1(16, false), 0x10_0B00);
        assert_eq!(MediaKey::from_name("volume_up").unwrap().nx_code(), 0);
        assert_eq!(MediaKey::PlayPause.nx_code(), 16);
    }
}
