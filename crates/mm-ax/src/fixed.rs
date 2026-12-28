//! The parts of the screen that are always there: the items at the right end of the menu bar (clock,
//! battery, Wi-Fi), the Apple menu, the front app's menus and the Dock.

use crate::{Element, Rect};

#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    /// Words to find it by, lower case: "clock", "wifi", "trash".
    pub key: String,
    /// Its name as shown.
    pub name: String,
    pub rect: Rect,
}

/// "com.apple.menuextra.clock" says "clock"; "Wi‑Fi, connected, 3 bars" says "wifi".
pub fn key_of(id: &str, name: &str) -> String {
    let from_id = id.rsplit('.').next().unwrap_or("");
    let first = name.split(',').next().unwrap_or("");
    let text = if from_id.is_empty() { first } else { from_id };
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().to_string()
}

/// Programs that own menu bar items or the Dock, by the name of their executable.
const OWNERS: &[&str] = &["MenuBarAgent", "ControlCenter", "SystemUIServer", "Spotlight", "TextInputMenuAgent", "Dock"];

fn owners() -> Vec<(i32, String)> {
    let Ok(out) = std::process::Command::new("/bin/ps").args(["-axo", "pid=,comm="]).output() else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (pid, path) = l.trim().split_once(' ')?;
            let name = path.trim().rsplit('/').next()?;
            OWNERS.contains(&name).then(|| (pid.parse().unwrap_or(0), name.to_string()))
        })
        .collect()
}

fn item(e: &Element) -> Option<Fixed> {
    let name = ["AXDescription", "AXTitle", "AXValue"].iter().find_map(|a| e.attr_string(a).filter(|s| !s.trim().is_empty())).unwrap_or_default();
    let id = e.attr_string("AXIdentifier").unwrap_or_default();
    let key = key_of(&id, &name);
    let rect = e.frame().filter(|r| r.w > 0.0 && r.h > 0.0)?;
    (!key.is_empty()).then(|| Fixed { key, name: name.split(',').next().unwrap_or("").trim().to_string(), rect })
}

/// Everything found. `screen` is the size of the main display (the menu bar is along its top).
pub fn fixed(front: Option<i32>, screen: (f64, f64)) -> Vec<Fixed> {
    let mut out = vec![];
    for (pid, owner) in owners() {
        let app = Element::application(pid);
        if owner == "Dock" {
            for list in app.attr_elements("AXChildren") {
                if let Some(rect) = list.frame().filter(|r| r.w > 0.0 && r.h > 0.0) {
                    out.push(Fixed { key: "dock".into(), name: "Dock".into(), rect });
                }
                out.extend(list.attr_elements("AXChildren").iter().filter_map(|e| {
                    let name = e.attr_string("AXTitle").filter(|t| !t.is_empty())?;
                    Some(Fixed { key: name.to_lowercase(), name, rect: e.frame().filter(|r| r.w > 0.0)? })
                }));
            }
        } else if let Some(bar) = app.attr_element("AXExtrasMenuBar") {
            out.extend(bar.attr_elements("AXChildren").iter().filter_map(item));
        }
    }
    if let Some(bar) = front.and_then(|pid| Element::application(pid).attr_element("AXMenuBar")) {
        for (i, e) in bar.attr_elements("AXChildren").iter().enumerate() {
            if let (Some(name), Some(rect)) = (e.attr_string("AXTitle"), e.frame().filter(|r| r.w > 0.0)) {
                let key = if i == 0 { "apple".to_string() } else { format!("{} menu", name.to_lowercase()) };
                out.push(Fixed { key, name: if i == 0 { "Apple menu".into() } else { format!("{name} menu") }, rect });
            }
        }
    }
    // The clock is always the last thing in the menu bar, whichever program draws it on this macOS.
    if !out.iter().any(|f| f.key.contains("clock")) {
        let at = Element::system_wide().element_at(screen.0 - 40.0, 12.0).and_then(|e| e.frame());
        let rect = at.filter(|r| r.w > 20.0 && r.w < 260.0 && r.h < 60.0 && r.y < 20.0).unwrap_or(Rect { x: screen.0 - 150.0, y: 0.0, w: 142.0, h: 24.0 });
        out.push(Fixed { key: "clock".into(), name: "Clock".into(), rect });
    }
    out
}
