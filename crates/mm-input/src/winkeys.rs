//! Shortcut text ("cmd+shift+n", "return") to Windows virtual-key codes. Pure, so it is
//! tested on every OS; only `win.rs` sends the keys.

#![cfg_attr(not(windows), allow(dead_code))]

use anyhow::{Result, anyhow};

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12; // Alt
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RETURN: u16 = 0x0D;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Mods {
    /// The modifier keys to hold, in press order.
    pub fn keys(self) -> Vec<u16> {
        let mut v = Vec::new();
        if self.win {
            v.push(VK_LWIN);
        }
        if self.ctrl {
            v.push(VK_CONTROL);
        }
        if self.alt {
            v.push(VK_MENU);
        }
        if self.shift {
            v.push(VK_SHIFT);
        }
        v
    }
}

/// "cmd+shift+n" -> (Ctrl+Shift, N). The Mac's Command key is Ctrl here (cmd+c is copy on both),
/// Option is Alt, "meta"/"super"/"win" is the Windows key, and Fn does nothing.
pub fn parse_combo(combo: &str) -> Result<(Mods, u16)> {
    let mut m = Mods::default();
    let mut key = None;
    for part in combo.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "cmd" | "command" | "ctrl" | "control" => m.ctrl = true,
            "alt" | "option" | "opt" => m.alt = true,
            "shift" => m.shift = true,
            "meta" | "super" | "win" | "windows" => m.win = true,
            "fn" => {}
            other => key = Some(vk(other).ok_or_else(|| anyhow!("unknown key '{other}'"))?),
        }
    }
    Ok((m, key.ok_or_else(|| anyhow!("no key in '{combo}'"))?))
}

/// Keys that need the "extended key" flag (the grey keys beside the main block).
pub fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C)
}

/// US-layout virtual-key code for a key name.
pub fn vk(name: &str) -> Option<u16> {
    let b = name.as_bytes();
    if b.len() == 1 {
        let c = b[0];
        match c {
            b'a'..=b'z' => return Some((c - b'a') as u16 + 0x41),
            b'0'..=b'9' => return Some(c as u16),
            _ => {}
        }
    }
    Some(match name {
        "return" | "enter" => VK_RETURN,
        "tab" => 0x09,
        "space" => 0x20,
        "delete" | "backspace" => 0x08,
        "forwarddelete" | "del" => 0x2E,
        "esc" | "escape" => 0x1B,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        f if f.starts_with('f') && f.len() <= 3 => {
            let n: u16 = f[1..].parse().ok()?;
            if (1..=12).contains(&n) { 0x6F + n } else { return None }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_control_on_windows() {
        let (m, k) = parse_combo("cmd+shift+n").unwrap();
        assert_eq!((m.ctrl, m.shift, m.alt, m.win), (true, true, false, false));
        assert_eq!(k, 0x4E);
        assert_eq!(m.keys(), [VK_CONTROL, VK_SHIFT]);
    }

    #[test]
    fn option_is_alt_and_meta_is_the_windows_key() {
        let (m, _) = parse_combo("option+tab").unwrap();
        assert!(m.alt && !m.ctrl);
        let (m, k) = parse_combo("win+l").unwrap();
        assert!(m.win);
        assert_eq!(k, 0x4C);
        assert_eq!(m.keys(), [VK_LWIN]);
    }

    #[test]
    fn plain_keys() {
        assert_eq!(vk("return"), Some(0x0D));
        assert_eq!(vk("5"), Some(0x35));
        assert_eq!(vk("f1"), Some(0x70));
        assert_eq!(vk("f12"), Some(0x7B));
        assert_eq!(vk("f13"), None);
        assert_eq!(vk("left"), Some(0x25));
        assert_eq!(vk("["), Some(0xDB));
    }

    #[test]
    fn bad_combos_are_errors() {
        assert!(parse_combo("cmd+").is_err());
        assert!(parse_combo("nope").is_err());
        assert!(parse_combo("").is_err());
    }

    #[test]
    fn arrows_and_delete_are_extended() {
        assert!(is_extended(0x25) && is_extended(0x2E));
        assert!(!is_extended(0x41));
    }
}
