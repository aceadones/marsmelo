//! mm-input: synthetic mouse and keyboard, plus "is the user moving the mouse?".
//!
//! Every event Marsmelo posts is tagged with a marker in the event's user-data
//! field, so takeover detection can tell Marsmelo's moves from the person's.

pub mod system;

use anyhow::{Result, anyhow};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Marker written into EVENT_SOURCE_USER_DATA on Marsmelo's own events.
pub const MARSMELO_EVENT_TAG: i64 = 0x4D4152534D454C; // "MARSMEL"

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MouseSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
    Instant,
}

impl MouseSpeed {
    fn glide_ms(self, distance: f64) -> u64 {
        let base = match self {
            MouseSpeed::Slow => 520.0,
            MouseSpeed::Normal => 260.0,
            MouseSpeed::Fast => 110.0,
            MouseSpeed::Instant => 0.0,
        };
        if base == 0.0 { 0 } else { (base * (0.45 + (distance / 1400.0).min(1.0) * 0.55)) as u64 }
    }
}

fn source() -> Result<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| anyhow!("no event source"))
}

fn tag(e: &CGEvent) {
    e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MARSMELO_EVENT_TAG);
}

fn post(e: CGEvent) {
    tag(&e);
    e.post(CGEventTapLocation::HID);
    LAST_POST_MS.store(now_ms(), Ordering::Relaxed);
}

static LAST_POST_MS: AtomicU64 = AtomicU64::new(0);
static LAST_SET_POS: Mutex<Option<(f64, f64)>> = Mutex::new(None);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn mouse_location() -> Result<(f64, f64)> {
    let e = CGEvent::new(source()?).map_err(|_| anyhow!("cannot read mouse"))?;
    let p = e.location();
    Ok((p.x, p.y))
}

fn move_raw(x: f64, y: f64) -> Result<()> {
    let e = CGEvent::new_mouse_event(source()?, CGEventType::MouseMoved, CGPoint::new(x, y), CGMouseButton::Left)
        .map_err(|_| anyhow!("mouse event"))?;
    post(e);
    *LAST_SET_POS.lock().unwrap() = Some((x, y));
    Ok(())
}

/// Ease-in-out glide from the current spot to (x, y). `on_step` gets each
/// intermediate point (used to draw Marsmelo's own cursor in the overlay).
pub fn glide_to(x: f64, y: f64, speed: MouseSpeed, mut on_step: impl FnMut(f64, f64)) -> Result<()> {
    let (sx, sy) = mouse_location().unwrap_or((x, y));
    let dist = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
    let total = speed.glide_ms(dist);
    if total < 16 || dist < 3.0 {
        on_step(x, y);
        return move_raw(x, y);
    }
    let steps = (total / 8).max(4);
    let start = Instant::now();
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        // A slight arc so it reads as a hand, not a teleport.
        let arc = (std::f64::consts::PI * t).sin() * (dist * 0.04).min(28.0);
        let px = sx + (x - sx) * e;
        let py = sy + (y - sy) * e - arc;
        on_step(px, py);
        move_raw(px, py)?;
        let target = Duration::from_millis(total * i / steps);
        if let Some(rest) = target.checked_sub(start.elapsed()) {
            sleep(rest);
        }
    }
    on_step(x, y);
    move_raw(x, y)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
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
    let units: Vec<u16> = text.encode_utf16().collect();
    let chunk = if delay.is_some() { 1 } else { 16 };
    for part in units.chunks(chunk) {
        if part.len() == 1 && (part[0] == b'\n' as u16 || part[0] == b'\r' as u16) {
            key_combo("return")?;
            continue;
        }
        let down = CGEvent::new_keyboard_event(source()?, 0, true).map_err(|_| anyhow!("key event"))?;
        down.set_string_from_utf16_unchecked(part);
        post(down);
        let up = CGEvent::new_keyboard_event(source()?, 0, false).map_err(|_| anyhow!("key event"))?;
        up.set_string_from_utf16_unchecked(part);
        post(up);
        sleep(delay.unwrap_or(Duration::from_millis(4)));
    }
    Ok(())
}

/// Press a shortcut like "cmd+shift+n", "return", "esc", "cmd+space".
pub fn key_combo(combo: &str) -> Result<()> {
    let (flags, code) = parse_combo(combo)?;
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
    let units: Vec<u16> = text.encode_utf16().collect();
    for part in units.chunks(16) {
        if part.len() == 1 && (part[0] == b'\n' as u16 || part[0] == b'\r' as u16) {
            key_combo_to_pid(pid, "return")?;
            continue;
        }
        let down = CGEvent::new_keyboard_event(source()?, 0, true).map_err(|_| anyhow!("key event"))?;
        down.set_string_from_utf16_unchecked(part);
        post_pid(pid, down);
        let up = CGEvent::new_keyboard_event(source()?, 0, false).map_err(|_| anyhow!("key event"))?;
        up.set_string_from_utf16_unchecked(part);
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

/// Detects the person taking over: the real pointer moved away from where
/// Marsmelo last put it, while Marsmelo was not posting.
pub struct TakeoverWatch {
    tolerance: f64,
}

impl Default for TakeoverWatch {
    fn default() -> Self {
        TakeoverWatch { tolerance: 6.0 }
    }
}

impl TakeoverWatch {
    /// Forget the last position (call at the start of a run).
    pub fn reset(&self) {
        *LAST_SET_POS.lock().unwrap() = mouse_location().ok();
    }

    pub fn user_moved(&self) -> bool {
        let since_post = now_ms().saturating_sub(LAST_POST_MS.load(Ordering::Relaxed));
        if since_post < 120 {
            return false;
        }
        let Some((lx, ly)) = *LAST_SET_POS.lock().unwrap() else { return false };
        match mouse_location() {
            Ok((x, y)) => ((x - lx).powi(2) + (y - ly).powi(2)).sqrt() > self.tolerance,
            Err(_) => false,
        }
    }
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

pub fn open_url(url: &str) -> Result<()> {
    let ok = url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:");
    if !ok {
        return Err(anyhow!("only http(s) and mailto links can be opened"));
    }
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
    #[test]
    fn glide_durations() {
        assert_eq!(MouseSpeed::Instant.glide_ms(800.0), 0);
        assert!(MouseSpeed::Slow.glide_ms(800.0) > MouseSpeed::Fast.glide_ms(800.0));
    }
}
