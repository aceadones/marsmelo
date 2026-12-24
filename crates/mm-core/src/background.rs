//! Background mode: work inside one app without moving the person's pointer or
//! taking focus. Everything here is written against small traits so it can be
//! tested with fakes; `desktop.rs` plugs in the real Accessibility and
//! per-process event code.
//!
//! Order of preference, always: Accessibility action, then events posted to
//! the target process only, then a clear error the model can act on.

use anyhow::{Result, bail};

/// How an action was carried out (reported in logs and tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// A direct Accessibility action or attribute write.
    Ax,
    /// Events posted to the target app's process.
    PostToPid,
    /// Select-all then typing, with the selection verified.
    KeysVerified,
    /// Select-all then typing, but the app does not report its selection.
    KeysUnverified,
}

/// Try the Accessibility way first, then (if there is a click point) a click
/// posted to the target process, else say why nothing worked.
pub fn dispatch(
    ax: impl FnOnce() -> Result<bool>,
    click: Option<impl FnOnce() -> Result<()>>,
) -> Result<Via> {
    let ax_err = match ax() {
        Ok(true) => return Ok(Via::Ax),
        Ok(false) => None,
        Err(e) => Some(e),
    };
    match click {
        Some(c) => {
            c()?;
            Ok(Via::PostToPid)
        }
        None => match ax_err {
            Some(e) => Err(e.context("the element has no on-screen position to click as a fallback")),
            None => bail!("this element has no accessibility action and no position to click; try another element or a keyboard shortcut"),
        },
    }
}

/// Shortcuts that act on the whole Mac, not on one app. They would also leave
/// the target app, so Background mode refuses them.
pub fn check_shortcut(combo: &str) -> Result<()> {
    check_shortcut_for(combo, cfg!(windows))
}

/// `check_shortcut` for a chosen system (so the Windows list is tested on a Mac too).
fn check_shortcut_for(combo: &str, windows: bool) -> Result<()> {
    let norm = normalize_combo(combo);
    let (mods, key) = split_combo(&norm);
    let has = |m: &str| mods.iter().any(|x| x == m);
    let global = if windows {
        match key.as_str() {
            _ if has("win") || has("meta") || has("super") => Some("the Windows key shortcuts"),
            "tab" if has("alt") => Some("the app switcher"),
            "f4" if has("alt") => Some("closing the whole app"),
            "esc" if has("ctrl") && has("shift") => Some("Task Manager"),
            "delete" | "del" if has("ctrl") && has("alt") => Some("the security screen"),
            _ => None,
        }
    } else {
        match key.as_str() {
        "space" if has("cmd") || has("ctrl") => Some("Spotlight / input switching"),
        "tab" if has("cmd") => Some("the app switcher"),
        "q" if has("cmd") => Some("quitting an app"),
        "left" | "right" | "up" | "down" if has("ctrl") && !has("cmd") && !has("alt") => Some("Spaces / Mission Control"),
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "0" if has("ctrl") && mods.len() == 1 => Some("switching Spaces"),
        "3" | "4" | "5" if has("cmd") && has("shift") => Some("the screenshot tool"),
        "esc" | "escape" if has("cmd") && has("alt") => Some("Force Quit"),
        "q" if has("ctrl") && has("cmd") => Some("locking the screen"),
        "h" if has("cmd") && has("alt") => Some("hiding other apps"),
        "f3" | "f11" | "f1" | "f2" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f12"
            if has("fn") || has("ctrl") || has("cmd") =>
        {
            Some("a system function key")
        }
        _ => None,
        }
    };
    if let Some(what) = global {
        bail!(
            "Background mode does not allow {combo}: it controls {what}, not the app you are working in. \
Use element ids (press, set_text) or an app shortcut, or ask the person to switch to Visual mode."
        );
    }
    Ok(())
}

fn normalize_combo(combo: &str) -> String {
    combo
        .to_lowercase()
        .split('+')
        .map(|p| match p.trim() {
            "command" | "meta" | "super" => "cmd",
            "option" | "opt" => "alt",
            "control" => "ctrl",
            "escape" => "esc",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn split_combo(norm: &str) -> (Vec<String>, String) {
    let mut parts: Vec<String> = norm.split('+').map(String::from).collect();
    let key = parts.pop().unwrap_or_default();
    (parts, key)
}

/// A text field as Accessibility sees it. Selection is (location, length) in
/// UTF-16 units, like AXSelectedTextRange.
pub trait TextField {
    fn value(&self) -> Option<String>;
    fn selection(&self) -> Option<(usize, usize)>;
    /// False when the value is not settable.
    fn set_value(&self, text: &str) -> Result<bool>;
    fn set_selection(&self, location: usize, length: usize) -> Result<()>;
    fn focus(&self) -> Result<()>;
}

/// Keyboard input delivered somewhere (the target process in Background mode).
pub trait KeyInput {
    fn key(&self, combo: &str) -> Result<()>;
    fn type_text(&self, text: &str) -> Result<()>;
}

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Does the selection cover the whole value? (An empty value counts: there is
/// nothing to leave behind.)
pub fn selection_covers_all(value: &str, selection: Option<(usize, usize)>) -> bool {
    match selection {
        Some((loc, len)) => loc == 0 && len >= utf16_len(value),
        None => value.is_empty(),
    }
}

fn value_is(f: &impl TextField, want: &str) -> bool {
    f.value().unwrap_or_default() == want
}

/// Replace a field's whole content. Sets AXValue directly when allowed and
/// checks it took; otherwise Cmd+A and type, but only after confirming through
/// Accessibility that Cmd+A selected everything (else fall back to AXValue).
pub fn replace_text(field: &impl TextField, keys: &impl KeyInput, text: &str) -> Result<Via> {
    let _ = field.focus();
    if field.set_value(text).unwrap_or(false) && value_is(field, text) {
        return Ok(Via::Ax);
    }
    keys.key("cmd+a")?;
    let current = field.value().unwrap_or_default();
    let selection = field.selection();
    if selection_covers_all(&current, selection) {
        keys.type_text(text)?;
        return Ok(if selection.is_some() { Via::KeysVerified } else { Via::KeysUnverified });
    }
    match selection {
        // The app reports a selection and it is NOT everything: typing would append or splice.
        Some((loc, len)) => {
            if field.set_value(text).unwrap_or(false) && value_is(field, text) {
                return Ok(Via::Ax);
            }
            bail!(
                "Cmd+A selected only part of the field (selection {loc}+{len} of {} characters) and the value cannot be set directly, so I did not type. Try another field or Visual mode.",
                utf16_len(&current)
            )
        }
        // The app gives no selection but has text: we cannot prove Cmd+A worked.
        None => {
            keys.type_text(text)?;
            Ok(Via::KeysUnverified)
        }
    }
}

/// Insert text at the caret (replacing any selection), like typing would. Uses
/// the field's value and selection so nothing is sent as key events; falls
/// back to typing when the field will not take it.
pub fn insert_text(field: &impl TextField, keys: &impl KeyInput, text: &str) -> Result<Via> {
    let current = field.value().unwrap_or_default();
    // Without a reported caret we only know where to insert when the field is empty.
    if let Some((loc, len)) = field.selection().or(current.is_empty().then_some((0, 0))) {
        let units: Vec<u16> = current.encode_utf16().collect();
        let loc = loc.min(units.len());
        let end = (loc + len).min(units.len());
        let mut out: Vec<u16> = units[..loc].to_vec();
        out.extend(text.encode_utf16());
        let caret = out.len();
        out.extend_from_slice(&units[end..]);
        let new = String::from_utf16_lossy(&out);
        if field.set_value(&new).unwrap_or(false) && value_is(field, &new) {
            let _ = field.set_selection(caret, 0);
            return Ok(Via::Ax);
        }
    }
    keys.type_text(text)?;
    Ok(Via::PostToPid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A fake field. `select_all_works` says whether Cmd+A selects everything,
    /// `settable` whether AXValue can be written, `reports_selection` whether
    /// the app exposes AXSelectedTextRange, `sticky` whether writes are ignored.
    struct Fake {
        value: RefCell<String>,
        sel: RefCell<(usize, usize)>,
        settable: bool,
        sticky: bool,
        reports_selection: bool,
        select_all_works: bool,
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(value: &str) -> Fake {
            Fake {
                value: RefCell::new(value.into()),
                sel: RefCell::new((utf16_len(value), 0)),
                settable: true,
                sticky: false,
                reports_selection: true,
                select_all_works: true,
                log: RefCell::default(),
            }
        }
    }

    impl TextField for Fake {
        fn value(&self) -> Option<String> {
            Some(self.value.borrow().clone()).filter(|v| !v.is_empty())
        }
        fn selection(&self) -> Option<(usize, usize)> {
            self.reports_selection.then(|| *self.sel.borrow())
        }
        fn set_value(&self, text: &str) -> Result<bool> {
            if !self.settable {
                return Ok(false);
            }
            if !self.sticky {
                *self.value.borrow_mut() = text.into();
            }
            self.log.borrow_mut().push(format!("set:{text}"));
            Ok(true)
        }
        fn set_selection(&self, l: usize, n: usize) -> Result<()> {
            *self.sel.borrow_mut() = (l, n);
            Ok(())
        }
        fn focus(&self) -> Result<()> {
            Ok(())
        }
    }

    impl KeyInput for Fake {
        fn key(&self, combo: &str) -> Result<()> {
            self.log.borrow_mut().push(format!("key:{combo}"));
            if combo == "cmd+a" {
                let n = utf16_len(&self.value.borrow());
                *self.sel.borrow_mut() = if self.select_all_works { (0, n) } else { (3.min(n), 1) };
            }
            Ok(())
        }
        fn type_text(&self, text: &str) -> Result<()> {
            self.log.borrow_mut().push(format!("type:{text}"));
            let (loc, len) = *self.sel.borrow();
            let units: Vec<u16> = self.value.borrow().encode_utf16().collect();
            let mut out = units[..loc.min(units.len())].to_vec();
            out.extend(text.encode_utf16());
            out.extend_from_slice(&units[(loc + len).min(units.len())..]);
            *self.value.borrow_mut() = String::from_utf16_lossy(&out);
            Ok(())
        }
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with the Mac's apps, keys or folders")]
    fn global_shortcuts_are_refused_in_background() {
        for c in ["cmd+space", "Cmd+Tab", "cmd+shift+tab", "ctrl+left", "ctrl+up", "ctrl+right", "cmd+q", "command+Q", "cmd+alt+esc", "ctrl+2", "cmd+shift+4", "ctrl+cmd+q"] {
            let e = check_shortcut(c).unwrap_err().to_string();
            assert!(e.contains("Background mode"), "{c}: {e}");
        }
    }

    #[test]
    fn windows_global_shortcuts_are_refused_in_background() {
        for c in ["win+d", "alt+tab", "alt+f4", "ctrl+shift+esc", "ctrl+alt+delete", "win+l"] {
            let e = check_shortcut_for(c, true).unwrap_err().to_string();
            assert!(e.contains("Background mode"), "{c}: {e}");
        }
        for c in ["ctrl+c", "ctrl+t", "ctrl+shift+n", "return", "alt+left", "cmd+a"] {
            check_shortcut_for(c, true).unwrap_or_else(|e| panic!("{c}: {e}"));
        }
    }

    #[test]
    fn app_shortcuts_are_allowed_in_background() {
        for c in ["cmd+a", "cmd+c", "cmd+v", "cmd+t", "cmd+w", "cmd+shift+n", "return", "esc", "tab", "cmd+left", "alt+left", "cmd+f", "cmd+n", "space", "shift+tab", "ctrl+a", "cmd+1"] {
            check_shortcut(c).unwrap_or_else(|e| panic!("{c}: {e}"));
        }
    }

    #[test]
    fn selection_check() {
        assert!(selection_covers_all("hello", Some((0, 5))));
        assert!(!selection_covers_all("hello", Some((0, 3))));
        assert!(!selection_covers_all("hello", Some((1, 4))));
        assert!(selection_covers_all("", None));
        assert!(!selection_covers_all("hello", None));
        // Emoji are two UTF-16 units.
        assert!(selection_covers_all("a😀", Some((0, 3))));
        assert!(!selection_covers_all("a😀", Some((0, 2))));
    }

    #[test]
    fn replace_prefers_setting_the_value() {
        let f = Fake::new("old");
        assert_eq!(replace_text(&f, &f, "new").unwrap(), Via::Ax);
        assert_eq!(f.value.borrow().as_str(), "new");
        assert!(!f.log.borrow().iter().any(|l| l.starts_with("key:")));
    }

    #[test]
    fn replace_types_after_a_verified_select_all() {
        let mut f = Fake::new("old text");
        f.settable = false;
        assert_eq!(replace_text(&f, &f, "new").unwrap(), Via::KeysVerified);
        assert_eq!(f.value.borrow().as_str(), "new");
    }

    #[test]
    fn replace_does_not_type_when_select_all_missed() {
        // Value cannot be set and Cmd+A only selected one character: refuse rather than splice.
        let mut f = Fake::new("old text");
        f.settable = false;
        f.select_all_works = false;
        let e = replace_text(&f, &f, "new").unwrap_err().to_string();
        assert!(e.contains("only part"), "{e}");
        assert_eq!(f.value.borrow().as_str(), "old text");
        assert!(!f.log.borrow().iter().any(|l| l.starts_with("type:")));
    }

    #[test]
    fn replace_sets_value_directly_when_select_all_missed_but_value_settable() {
        // The first set is ignored (app reformats), the field then takes it after a failed Cmd+A check.
        struct Stubborn(Fake, RefCell<u32>);
        impl TextField for Stubborn {
            fn value(&self) -> Option<String> { self.0.value() }
            fn selection(&self) -> Option<(usize, usize)> { self.0.selection() }
            fn set_value(&self, t: &str) -> Result<bool> {
                let mut n = self.1.borrow_mut();
                *n += 1;
                if *n == 1 { Ok(true) } else { self.0.set_value(t) }
            }
            fn set_selection(&self, l: usize, n: usize) -> Result<()> { self.0.set_selection(l, n) }
            fn focus(&self) -> Result<()> { Ok(()) }
        }
        let mut f = Fake::new("old text");
        f.select_all_works = false;
        let s = Stubborn(f, RefCell::new(0));
        assert_eq!(replace_text(&s, &s.0, "new").unwrap(), Via::Ax);
        assert_eq!(s.0.value.borrow().as_str(), "new");
    }

    #[test]
    fn replace_without_reported_selection_is_marked_unverified() {
        let mut f = Fake::new("abc");
        f.settable = false;
        f.reports_selection = false;
        assert_eq!(replace_text(&f, &f, "z").unwrap(), Via::KeysUnverified);
    }

    #[test]
    fn ignored_value_writes_fall_back_to_keys() {
        let mut f = Fake::new("abc");
        f.sticky = true; // set_value says yes but nothing changes
        assert_eq!(replace_text(&f, &f, "z").unwrap(), Via::KeysVerified);
        assert_eq!(f.value.borrow().as_str(), "z");
    }

    #[test]
    fn insert_appends_at_the_caret() {
        let f = Fake::new("Hello");
        assert_eq!(insert_text(&f, &f, ", world").unwrap(), Via::Ax);
        assert_eq!(f.value.borrow().as_str(), "Hello, world");
        assert_eq!(*f.sel.borrow(), (12, 0));
        // Insert in the middle, replacing the selection.
        *f.sel.borrow_mut() = (0, 5);
        insert_text(&f, &f, "Bye").unwrap();
        assert_eq!(f.value.borrow().as_str(), "Bye, world");
    }

    #[test]
    fn insert_falls_back_to_typing() {
        let mut f = Fake::new("Hello");
        f.settable = false;
        assert_eq!(insert_text(&f, &f, "!").unwrap(), Via::PostToPid);
        assert!(f.log.borrow().contains(&"type:!".to_string()));
    }

    #[test]
    fn dispatch_prefers_ax_then_post_to_pid_then_errors() {
        let clicked = RefCell::new(false);
        // AX works: no click.
        let v = dispatch(|| Ok(true), Some(|| { *clicked.borrow_mut() = true; Ok(()) })).unwrap();
        assert_eq!(v, Via::Ax);
        assert!(!*clicked.borrow());
        // AX has no action: click is posted.
        let v = dispatch(|| Ok(false), Some(|| { *clicked.borrow_mut() = true; Ok(()) })).unwrap();
        assert_eq!(v, Via::PostToPid);
        assert!(*clicked.borrow());
        // AX errors: still falls back to the click.
        *clicked.borrow_mut() = false;
        let v = dispatch(|| bail!("ax broke"), Some(|| { *clicked.borrow_mut() = true; Ok(()) })).unwrap();
        assert_eq!(v, Via::PostToPid);
        // Nothing works: a clear error.
        let none: Option<fn() -> Result<()>> = None;
        let e = dispatch(|| Ok(false), none).unwrap_err().to_string();
        assert!(e.contains("no accessibility action"), "{e}");
        let none: Option<fn() -> Result<()>> = None;
        let e = format!("{:#}", dispatch(|| bail!("ax broke"), none).unwrap_err());
        assert!(e.contains("ax broke") && e.contains("no on-screen position"), "{e}");
    }

    #[test]
    fn a_failing_click_is_an_error() {
        let e = dispatch(|| Ok(false), Some(|| bail!("event refused"))).unwrap_err().to_string();
        assert!(e.contains("event refused"));
    }
}
