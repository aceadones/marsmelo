//! The macOS backend: Quartz events (CGEvent) and `open`.

use crate::{MARSMELO_EVENT_TAG, mark_own_esc, mark_posted};
use anyhow::{Result, anyhow};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use crate::Button;
use std::thread::sleep;
use std::time::Duration;

fn source() -> Result<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| anyhow!("no event source"))
}

fn tag(e: &CGEvent) {
    e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MARSMELO_EVENT_TAG);
}

fn post(e: CGEvent) {
    tag(&e);
    e.post(CGEventTapLocation::HID);
    mark_posted();
}

pub fn mouse_location() -> Result<(f64, f64)> {
    let e = CGEvent::new(source()?).map_err(|_| anyhow!("cannot read mouse"))?;
    let p = e.location();
    Ok((p.x, p.y))
}

/// Every display as (x, y, width, height), in the same points the pointer uses.
pub(crate) fn displays() -> Vec<(f64, f64, f64, f64)> {
    use core_graphics::display::CGDisplay;
    let ids = CGDisplay::active_displays().unwrap_or_default();
    ids.into_iter().map(|id| CGDisplay::new(id).bounds()).map(|r| (r.origin.x, r.origin.y, r.size.width, r.size.height)).collect()
}

pub(crate) fn move_pointer(x: f64, y: f64) -> Result<()> {
    let e = CGEvent::new_mouse_event(source()?, CGEventType::MouseMoved, CGPoint::new(x, y), CGMouseButton::Left)
        .map_err(|_| anyhow!("mouse event"))?;
    post(e);
    Ok(())
}

pub fn click(x: f64, y: f64, button: Button, count: u32) -> Result<()> {
    let (down, up, b) = match button {
        Button::Left => (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left),
        Button::Right => (CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGMouseButton::Right),
    };
    let p = CGPoint::new(x, y);
    for n in 1..=count.max(1) {
        let d = CGEvent::new_mouse_event(source()?, down, p, b).map_err(|_| anyhow!("mouse down"))?;
        d.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n as i64);
        post(d);
        sleep(Duration::from_millis(18));
        let u = CGEvent::new_mouse_event(source()?, up, p, b).map_err(|_| anyhow!("mouse up"))?;
        u.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n as i64);
        post(u);
        sleep(Duration::from_millis(30));
    }
    Ok(())
}

pub fn scroll(dx: i32, dy: i32) -> Result<()> {
    let e = CGEvent::new_scroll_event(source()?, ScrollEventUnit::PIXEL, 2, dy, dx, 0)
        .map_err(|_| anyhow!("scroll event"))?;
    post(e);
    Ok(())
}

/// Type text as Unicode, in chunks (works for any keyboard layout).
pub fn type_text(text: &str, chars_per_sec: Option<u32>) -> Result<()> {
    let delay = chars_per_sec.map(|c| Duration::from_micros(1_000_000 / c.max(1) as u64));
    for part in crate::text_pieces(text, if delay.is_some() { 1 } else { 16 }) {
        if part == "\n" {
            key_combo("return")?;
            continue;
        }
        let part: Vec<u16> = part.encode_utf16().collect();
        let down = CGEvent::new_keyboard_event(source()?, 0, true).map_err(|_| anyhow!("key event"))?;
        down.set_string_from_utf16_unchecked(&part);
        post(down);
        let up = CGEvent::new_keyboard_event(source()?, 0, false).map_err(|_| anyhow!("key event"))?;
        up.set_string_from_utf16_unchecked(&part);
        post(up);
        sleep(delay.unwrap_or(Duration::from_millis(4)));
    }
    Ok(())
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
}

/// The app that opens web links ("Safari"), when macOS says.
pub fn default_browser() -> Option<String> {
    use objc2_foundation::{NSString, NSURL};
    let url = NSURL::URLWithString(&NSString::from_str("https://example.com"))?;
    let app = objc2_app_kit::NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url)?.path()?.to_string();
    std::path::Path::new(&app).file_stem()?.to_str().map(String::from)
}

/// Seconds since the keyboard, the mouse or the trackpad was last used by hand.
pub fn idle_seconds() -> f64 {
    // 1 = the hardware itself, so clicks and keys sent to one app do not count; !0 = any kind of event.
    unsafe { CGEventSourceSecondsSinceLastEventType(1, !0) }
}

const ESC: u16 = 0x35;

/// Is the Esc key down right now (any app in front)?
pub(crate) fn escape_down() -> bool {
    // 1 = kCGEventSourceStateHIDSystemState: the keyboard itself, not events posted to one app.
    unsafe { CGEventSourceKeyState(1, ESC) }
}

/// Press a shortcut like "cmd+shift+n", "return", "esc", "cmd+space".
pub fn key_combo(combo: &str) -> Result<()> {
    let (flags, code) = parse_combo(combo)?;
    if code == ESC {
        mark_own_esc();
    }
    let down = CGEvent::new_keyboard_event(source()?, code, true).map_err(|_| anyhow!("key event"))?;
    down.set_flags(flags);
    post(down);
    sleep(Duration::from_millis(12));
    let up = CGEvent::new_keyboard_event(source()?, code, false).map_err(|_| anyhow!("key event"))?;
    up.set_flags(flags);
    post(up);
    sleep(Duration::from_millis(20));
    Ok(())
}

// ------------------------------------------------------------ to one app only
//
// These use CGEventPostToPid: the event goes to that process's event queue and
// never touches the visible cursor, the HID state or the front app. Behaviour
// varies by app: some (Electron, games, a few Cocoa apps) ignore mouse events
// while they are not frontmost, and key events need the app's key window.

fn post_pid(pid: i32, e: CGEvent) {
    tag(&e);
    e.post_to_pid(pid);
}

/// Parse "cmd+shift+n" into (flags, virtual key code).
pub fn parse_combo(combo: &str) -> Result<(CGEventFlags, u16)> {
    let mut flags = CGEventFlags::empty();
    let mut key: Option<u16> = None;
    for part in combo.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "cmd" | "command" | "meta" | "super" => flags |= CGEventFlags::CGEventFlagCommand,
            "shift" => flags |= CGEventFlags::CGEventFlagShift,
            "alt" | "option" | "opt" => flags |= CGEventFlags::CGEventFlagAlternate,
            "ctrl" | "control" => flags |= CGEventFlags::CGEventFlagControl,
            "fn" => flags |= CGEventFlags::CGEventFlagSecondaryFn,
            other => key = Some(keycode(other).ok_or_else(|| anyhow!("unknown key '{other}'"))?),
        }
    }
    let code = key.ok_or_else(|| anyhow!("no key in '{combo}'"))?;
    Ok((flags, code))
}

/// A shortcut sent to one app only.
pub fn key_combo_to_pid(pid: i32, combo: &str) -> Result<()> {
    let (flags, code) = parse_combo(combo)?;
    let down = CGEvent::new_keyboard_event(source()?, code, true).map_err(|_| anyhow!("key event"))?;
    down.set_flags(flags);
    post_pid(pid, down);
    sleep(Duration::from_millis(12));
    let up = CGEvent::new_keyboard_event(source()?, code, false).map_err(|_| anyhow!("key event"))?;
    up.set_flags(flags);
    post_pid(pid, up);
    sleep(Duration::from_millis(20));
    Ok(())
}

/// Text typed into one app only.
pub fn type_text_to_pid(pid: i32, text: &str) -> Result<()> {
    for part in crate::text_pieces(text, 16) {
        if part == "\n" {
            key_combo_to_pid(pid, "return")?;
            continue;
        }
        let part: Vec<u16> = part.encode_utf16().collect();
        let down = CGEvent::new_keyboard_event(source()?, 0, true).map_err(|_| anyhow!("key event"))?;
        down.set_string_from_utf16_unchecked(&part);
        post_pid(pid, down);
        let up = CGEvent::new_keyboard_event(source()?, 0, false).map_err(|_| anyhow!("key event"))?;
        up.set_string_from_utf16_unchecked(&part);
        post_pid(pid, up);
        sleep(Duration::from_millis(4));
    }
    Ok(())
}

/// A click at a screen point, delivered to one app only. The visible cursor stays put.
pub fn click_to_pid(pid: i32, x: f64, y: f64, button: Button, count: u32) -> Result<()> {
    let (down, up, b) = match button {
        Button::Left => (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left),
        Button::Right => (CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGMouseButton::Right),
    };
    let p = CGPoint::new(x, y);
    for n in 1..=count.max(1) {
        let d = CGEvent::new_mouse_event(source()?, down, p, b).map_err(|_| anyhow!("mouse down"))?;
        d.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n as i64);
        post_pid(pid, d);
        sleep(Duration::from_millis(18));
        let u = CGEvent::new_mouse_event(source()?, up, p, b).map_err(|_| anyhow!("mouse up"))?;
        u.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n as i64);
        post_pid(pid, u);
        sleep(Duration::from_millis(30));
    }
    Ok(())
}

/// Scroll wheel delivered to one app only, at a screen point inside its window.
pub fn scroll_to_pid(pid: i32, x: f64, y: f64, dx: i32, dy: i32) -> Result<()> {
    let e = CGEvent::new_scroll_event(source()?, ScrollEventUnit::PIXEL, 2, dy, dx, 0)
        .map_err(|_| anyhow!("scroll event"))?;
    e.set_location(CGPoint::new(x, y));
    post_pid(pid, e);
    Ok(())
}

/// US-layout virtual key codes.
pub fn keycode(name: &str) -> Option<u16> {
    Some(match name {
        "a" => 0x00, "s" => 0x01, "d" => 0x02, "f" => 0x03, "h" => 0x04, "g" => 0x05, "z" => 0x06,
        "x" => 0x07, "c" => 0x08, "v" => 0x09, "b" => 0x0B, "q" => 0x0C, "w" => 0x0D, "e" => 0x0E,
        "r" => 0x0F, "y" => 0x10, "t" => 0x11, "1" => 0x12, "2" => 0x13, "3" => 0x14, "4" => 0x15,
        "6" => 0x16, "5" => 0x17, "=" => 0x18, "9" => 0x19, "7" => 0x1A, "-" => 0x1B, "8" => 0x1C,
        "0" => 0x1D, "]" => 0x1E, "o" => 0x1F, "u" => 0x20, "[" => 0x21, "i" => 0x22, "p" => 0x23,
        "l" => 0x25, "j" => 0x26, "'" => 0x27, "k" => 0x28, ";" => 0x29, "\\" => 0x2A, "," => 0x2B,
        "/" => 0x2C, "n" => 0x2D, "m" => 0x2E, "." => 0x2F, "`" => 0x32,
        "return" | "enter" => 0x24, "tab" => 0x30, "space" => 0x31, "delete" | "backspace" => 0x33,
        "esc" | "escape" => 0x35, "forwarddelete" => 0x75, "home" => 0x73, "end" => 0x77,
        "pageup" => 0x74, "pagedown" => 0x79, "left" => 0x7B, "right" => 0x7C, "down" => 0x7D,
        "up" => 0x7E, "f1" => 0x7A, "f2" => 0x78, "f3" => 0x63, "f4" => 0x76, "f5" => 0x60,
        "f6" => 0x61, "f7" => 0x62, "f8" => 0x64, "f9" => 0x65, "f10" => 0x6D, "f11" => 0x67,
        "f12" => 0x6F,
        _ => return None,
    })
}


/// Open or switch to an app by name or bundle id.
pub fn open_app(name: &str) -> Result<()> {
    let arg = if name.contains('.') && !name.contains(' ') && !name.ends_with(".app") { "-b" } else { "-a" };
    let out = std::process::Command::new("/usr/bin/open").arg(arg).arg(name).output()?;
    if !out.status.success() {
        return Err(anyhow!("could not open {name}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// Launch an app without bringing it to the front (`open -g`).
pub fn open_app_quietly(name: &str) -> Result<()> {
    let arg = if name.contains('.') && !name.contains(' ') && !name.ends_with(".app") { "-b" } else { "-a" };
    let out = std::process::Command::new("/usr/bin/open").args(["-g", arg]).arg(name).output()?;
    if !out.status.success() {
        return Err(anyhow!("could not open {name}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// Hand a link (already checked) to the default handler, without bringing it to the front.
pub(crate) fn open_target_quietly(url: &str) -> Result<()> {
    let out = std::process::Command::new("/usr/bin/open").args(["-g", url]).output()?;
    if !out.status.success() {
        return Err(anyhow!("could not open {url}"));
    }
    Ok(())
}

/// Hand a link (already checked) to the default handler.
pub(crate) fn open_target(url: &str) -> Result<()> {
    let out = std::process::Command::new("/usr/bin/open").arg(url).output()?;
    if !out.status.success() {
        return Err(anyhow!("could not open {url}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keycodes() {
        assert_eq!(keycode("return"), Some(0x24));
        assert_eq!(keycode("n"), Some(0x2D));
        assert!(keycode("nope").is_none());
    }
    #[test]
    fn combos_parse() {
        let (f, c) = parse_combo("cmd+shift+n").unwrap();
        assert_eq!(c, 0x2D);
        assert!(f.contains(CGEventFlags::CGEventFlagCommand) && f.contains(CGEventFlags::CGEventFlagShift));
        assert!(parse_combo("cmd+").is_err());
        assert!(parse_combo("nope").is_err());
    }
}
