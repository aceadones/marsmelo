//! The Windows backend: `SendInput` for the visible pointer and keyboard, window messages
//! for "to one app only" delivery, and the shell for opening things.
//!
//! Every event carries `MARSMELO_EVENT_TAG` in its extra-info field. Coordinates are points
//! (pixels / display scale), converted at the last moment.
//!
//! Not run yet on a real PC: type-checked only. docs/WINDOWS.md lists what to try first.

use crate::winkeys::{self, VK_RETURN, is_extended};
use crate::{Button, MARSMELO_EVENT_TAG, mark_own_esc, mark_posted};
use anyhow::{Result, anyhow, bail};
use mm_sys::{display, proc};
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW, SendInput,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, GetSystemMetrics, GetWindowThreadProcessId, PostMessageW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL, WM_CHAR, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn send(inputs: &[INPUT]) -> Result<()> {
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    mark_posted();
    if (n as usize) != inputs.len() {
        // Windows drops input when another process is blocking it, such as an elevated app
        // in front (UIPI) or the secure desktop.
        bail!("Windows did not accept the input (is an administrator app or the lock screen in front?)");
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: MARSMELO_EVENT_TAG as usize },
        },
    }
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MARSMELO_EVENT_TAG as usize,
            },
        },
    }
}

/// A virtual-key press or release.
pub(crate) fn vk_event(vk: u16, up: bool) -> INPUT {
    let mut f = KEYBD_EVENT_FLAGS(0);
    if up {
        f |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    key(vk, unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16, f)
}

/// Points to the 0..65535 range SendInput wants over the whole virtual desktop.
fn absolute(x: f64, y: f64) -> (i32, i32) {
    let (px, py) = (display::to_px(x), display::to_px(y));
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        )
    };
    let nx = ((px - vx as f64) * 65535.0 / (vw - 1) as f64).round().clamp(0.0, 65535.0);
    let ny = ((py - vy as f64) * 65535.0 / (vh - 1) as f64).round().clamp(0.0, 65535.0);
    (nx as i32, ny as i32)
}

pub fn mouse_location() -> Result<(f64, f64)> {
    display::ensure_dpi_aware();
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.map_err(|_| anyhow!("cannot read the mouse"))?;
    Ok((display::to_pt(p.x as f64), display::to_pt(p.y as f64)))
}

/// Not looked up here: the position is remembered as asked.
pub(crate) fn displays() -> Vec<(f64, f64, f64, f64)> {
    vec![]
}

pub(crate) fn move_pointer(x: f64, y: f64) -> Result<()> {
    let (ax, ay) = absolute(x, y);
    send(&[mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, ax, ay, 0)])
}

pub fn click(x: f64, y: f64, button: Button, count: u32) -> Result<()> {
    let (down, up) = match button {
        Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    };
    let (ax, ay) = absolute(x, y);
    let at = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    for _ in 0..count.max(1) {
        send(&[mouse(at | down, ax, ay, 0)])?;
        sleep(Duration::from_millis(18));
        send(&[mouse(at | up, ax, ay, 0)])?;
        sleep(Duration::from_millis(30));
    }
    Ok(())
}

/// One wheel notch is 120 units and about 100 px of travel, so pixels scale by 1.2.
fn wheel_units(px: i32) -> i32 {
    (px as f64 * 1.2).round() as i32
}

pub fn scroll(dx: i32, dy: i32) -> Result<()> {
    let mut v = Vec::new();
    if dy != 0 {
        v.push(mouse(MOUSEEVENTF_WHEEL, 0, 0, wheel_units(dy)));
    }
    if dx != 0 {
        v.push(mouse(MOUSEEVENTF_HWHEEL, 0, 0, wheel_units(dx)));
    }
    if v.is_empty() { Ok(()) } else { send(&v) }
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
        let mut v = Vec::with_capacity(part.len() * 2);
        for &u in part {
            // A line break inside a chunk is a Return key, not a character.
            if u == b'\n' as u16 || u == b'\r' as u16 {
                v.push(vk_event(VK_RETURN, false));
                v.push(vk_event(VK_RETURN, true));
            } else {
                v.push(key(0, u, KEYEVENTF_UNICODE));
                v.push(key(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
        send(&v)?;
        sleep(delay.unwrap_or(Duration::from_millis(4)));
    }
    Ok(())
}

/// Is the Esc key down right now (any app in front)?
pub(crate) fn escape_down() -> bool {
    unsafe { GetAsyncKeyState(ESC as i32) < 0 }
}

const ESC: u16 = 0x1B;

/// Press a shortcut like "cmd+shift+n" (Ctrl+Shift+N here), "return", "esc", "win+l".
pub fn key_combo(combo: &str) -> Result<()> {
    let (mods, vk) = winkeys::parse_combo(combo)?;
    if vk == ESC {
        mark_own_esc();
    }
    let held = mods.keys();
    let mut v: Vec<INPUT> = held.iter().map(|k| vk_event(*k, false)).collect();
    v.push(vk_event(vk, false));
    v.push(vk_event(vk, true));
    v.extend(held.iter().rev().map(|k| vk_event(*k, true)));
    send(&v)?;
    sleep(Duration::from_millis(20));
    Ok(())
}

// ------------------------------------------------------------ to one app only
//
// Window messages go to one process's queue and never touch the visible cursor or the
// front window. This is far less dependable than the Mac's equivalent: classic Win32
// controls obey it, but many modern apps (browsers, Electron, UWP) read the real
// keyboard state and ignore posted keys. Shortcuts with modifiers are the weakest. When a
// task needs those, Visual mode is the reliable choice.

/// The window of `pid` that should receive keys: its focused control, else its top window.
fn key_target(pid: i32) -> Result<HWND> {
    let top = proc::top_windows().into_iter().find(|w| w.pid == pid as u32).ok_or_else(|| anyhow!("that app has no window"))?;
    let top = HWND(top.hwnd as *mut _);
    let tid = unsafe { GetWindowThreadProcessId(top, None) };
    let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    if unsafe { GetGUIThreadInfo(tid, &mut gi) }.is_ok() && !gi.hwndFocus.0.is_null() {
        return Ok(gi.hwndFocus);
    }
    Ok(top)
}

fn post(h: HWND, msg: u32, w: usize, l: isize) {
    let _ = unsafe { PostMessageW(Some(h), msg, WPARAM(w), LPARAM(l)) };
    mark_posted();
}

fn key_lparam(vk: u16, up: bool) -> isize {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as isize;
    let mut l: isize = 1 | (scan << 16);
    if is_extended(vk) {
        l |= 1 << 24;
    }
    if up {
        l |= (1 << 30) | (1 << 31);
    }
    l
}

pub fn key_combo_to_pid(pid: i32, combo: &str) -> Result<()> {
    let (mods, vk) = winkeys::parse_combo(combo)?;
    let h = key_target(pid)?;
    let held = mods.keys();
    for k in &held {
        post(h, WM_KEYDOWN, *k as usize, key_lparam(*k, false));
    }
    post(h, WM_KEYDOWN, vk as usize, key_lparam(vk, false));
    sleep(Duration::from_millis(12));
    post(h, WM_KEYUP, vk as usize, key_lparam(vk, true));
    for k in held.iter().rev() {
        post(h, WM_KEYUP, *k as usize, key_lparam(*k, true));
    }
    sleep(Duration::from_millis(20));
    Ok(())
}

pub fn type_text_to_pid(pid: i32, text: &str) -> Result<()> {
    let h = key_target(pid)?;
    for u in text.encode_utf16() {
        if u == b'\n' as u16 || u == b'\r' as u16 {
            post(h, WM_KEYDOWN, VK_RETURN as usize, key_lparam(VK_RETURN, false));
            post(h, WM_CHAR, b'\r' as usize, 1);
            post(h, WM_KEYUP, VK_RETURN as usize, key_lparam(VK_RETURN, true));
        } else {
            post(h, WM_CHAR, u as usize, 1);
        }
        sleep(Duration::from_millis(3));
    }
    Ok(())
}

/// The window under a screen point if it belongs to `pid`.
fn window_at(pid: i32, px: POINT) -> Result<HWND> {
    let h = unsafe { WindowFromPoint(px) };
    if h.0.is_null() {
        bail!("no window there");
    }
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
    if owner as i32 != pid {
        bail!("that spot belongs to another app (it is covered by a window)");
    }
    Ok(h)
}

fn point_px(x: f64, y: f64) -> POINT {
    POINT { x: display::to_px(x).round() as i32, y: display::to_px(y).round() as i32 }
}

fn pack(x: i32, y: i32) -> isize {
    ((y as u32 as isize & 0xFFFF) << 16) | (x as u32 as isize & 0xFFFF)
}

pub fn click_to_pid(pid: i32, x: f64, y: f64, button: Button, count: u32) -> Result<()> {
    let p = point_px(x, y);
    let h = window_at(pid, p)?;
    let mut c = p;
    let _ = unsafe { ScreenToClient(h, &mut c) };
    let (down, up, held) = match button {
        Button::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001usize),
        Button::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, 0x0002usize),
    };
    for _ in 0..count.max(1) {
        post(h, down, held, pack(c.x, c.y));
        sleep(Duration::from_millis(18));
        post(h, up, 0, pack(c.x, c.y));
        sleep(Duration::from_millis(30));
    }
    Ok(())
}

pub fn scroll_to_pid(pid: i32, x: f64, y: f64, _dx: i32, dy: i32) -> Result<()> {
    let p = point_px(x, y);
    let h = window_at(pid, p)?;
    let delta = wheel_units(dy) as i16 as u16 as usize;
    post(h, WM_MOUSEWHEEL, delta << 16, pack(p.x, p.y));
    Ok(())
}

// ------------------------------------------------------------ opening things

/// Ask the shell to open something: a link, a file, a program or a Start-menu shortcut.
fn shell_open(target: &str, show: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) -> Result<()> {
    mm_sys::com::ensure();
    let t = wide(target);
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR::null(), PCWSTR::null(), show) };
    // ShellExecute reports success with a value above 32.
    if (r.0 as isize) > 32 { Ok(()) } else { Err(anyhow!("could not open {target} (Windows error {})", r.0 as isize)) }
}

/// Open or switch to an app by name ("Spotify", "calculator", "File Explorer").
pub fn open_app(name: &str) -> Result<()> {
    shell_open(&mm_sys::launch::resolve(name), SW_SHOWNORMAL)
}

/// Launch an app without taking focus (it starts minimised).
pub fn open_app_quietly(name: &str) -> Result<()> {
    shell_open(&mm_sys::launch::resolve(name), SW_SHOWMINNOACTIVE)
}

/// Not looked up here: the window that takes the link is found by what is in front.
pub fn default_browser() -> Option<String> {
    None
}

/// Seconds since the keyboard or the mouse was last used.
pub fn idle_seconds() -> f64 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    f64::from(now.wrapping_sub(info.dwTime)) / 1000.0
}

/// Hand a link (already checked) to the default handler, behind the window in front.
pub(crate) fn open_target_quietly(url: &str) -> Result<()> {
    shell_open(url, SW_SHOWMINNOACTIVE)
}

/// Hand a link (already checked) to the default handler.
pub(crate) fn open_target(url: &str) -> Result<()> {
    shell_open(url, SW_SHOWNORMAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_scaling() {
        assert_eq!(wheel_units(100), 120);
        assert_eq!(wheel_units(-50), -60);
    }

    #[test]
    fn mouse_words_pack_into_lparam() {
        assert_eq!(pack(10, 20), (20 << 16) | 10);
    }
}
