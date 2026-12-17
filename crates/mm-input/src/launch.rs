//! Turning "open Spotify" into something the Windows shell can open. Pure lookup (tested on
//! every OS); `win.rs` does the opening.

#![cfg_attr(not(windows), allow(dead_code))]

use mm_sys::startmenu::{self, Shortcut};

/// Built-in apps and settings pages, by the names people say. Things the shell opens directly:
/// a program on the PATH / App Paths, or a URI scheme.
const BUILTIN: &[(&[&str], &str)] = &[
    (&["file explorer", "explorer", "files", "finder", "this pc", "my computer"], "explorer.exe"),
    (&["settings", "system settings", "preferences", "system preferences", "prefs"], "ms-settings:"),
    (&["calculator", "calc"], "calc.exe"),
    (&["notepad", "text edit", "textedit"], "notepad.exe"),
    (&["terminal", "windows terminal", "console"], "wt.exe"),
    (&["command prompt", "cmd"], "cmd.exe"),
    (&["powershell", "windows powershell"], "powershell.exe"),
    (&["task manager", "activity monitor"], "taskmgr.exe"),
    (&["paint"], "mspaint.exe"),
    (&["snipping tool", "screenshot tool"], "snippingtool.exe"),
    (&["control panel"], "control.exe"),
    (&["edge", "microsoft edge"], "msedge.exe"),
    (&["chrome", "google chrome"], "chrome.exe"),
    (&["firefox"], "firefox.exe"),
    (&["brave", "brave browser"], "brave.exe"),
    (&["word", "microsoft word"], "winword.exe"),
    (&["excel", "microsoft excel"], "excel.exe"),
    (&["powerpoint", "microsoft powerpoint"], "powerpnt.exe"),
    (&["outlook", "microsoft outlook"], "outlook.exe"),
    (&["mail", "email", "e mail"], "outlookmail:"),
    (&["calendar", "cal"], "outlookcal:"),
    (&["store", "app store", "microsoft store"], "ms-windows-store:"),
    (&["photos"], "ms-photos:"),
    (&["camera"], "microsoft.windows.camera:"),
    (&["clock", "alarms"], "ms-clock:"),
    (&["maps"], "bingmaps:"),
];

/// What to hand the shell for a built-in name.
pub fn builtin(name: &str) -> Option<&'static str> {
    let q = startmenu::norm(name);
    BUILTIN.iter().find(|(names, _)| names.contains(&q.as_str())).map(|(_, t)| *t)
}

/// The shell target for a name, with the Start menu supplied (so tests need no disk).
pub fn resolve_in(name: &str, menu: &[Shortcut]) -> String {
    let n = name.trim();
    // A program name or path typed as such ("notepad.exe", "C:\\Tools\\x.exe", "ms-settings:") goes straight through.
    if n.contains(['\\', ':']) || n.to_lowercase().ends_with(".exe") {
        return n.to_string();
    }
    if let Some(b) = builtin(n) {
        return b.to_string();
    }
    if let Some(s) = startmenu::best(n, menu) {
        return s.path.to_string_lossy().into_owned();
    }
    n.to_string()
}

/// The shell target for a name, reading this PC's Start menu.
pub fn resolve(name: &str) -> String {
    if builtin(name).is_some() || name.contains(['\\', ':']) {
        return resolve_in(name, &[]);
    }
    resolve_in(name, &startmenu::scan())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sc(n: &str) -> Shortcut {
        Shortcut { name: n.into(), path: PathBuf::from(format!("C:/Start/{n}.lnk")) }
    }

    #[test]
    fn built_in_names() {
        assert_eq!(builtin("Calculator"), Some("calc.exe"));
        assert_eq!(builtin("System Settings"), Some("ms-settings:"));
        assert_eq!(builtin("Finder"), Some("explorer.exe"));
        assert_eq!(builtin("spotify"), None);
    }

    #[test]
    fn the_start_menu_comes_before_guessing() {
        let menu = [sc("Spotify"), sc("Visual Studio Code")];
        assert_eq!(resolve_in("spotify", &menu), "C:/Start/Spotify.lnk");
        assert_eq!(resolve_in("Visual Studio Code", &menu), "C:/Start/Visual Studio Code.lnk");
        // Not installed: let the shell try the name itself (it knows App Paths).
        assert_eq!(resolve_in("zoom", &menu), "zoom");
        assert_eq!(resolve_in("notepad.exe", &menu), "notepad.exe");
        assert_eq!(resolve_in("ms-settings:display", &menu), "ms-settings:display");
    }
}
