//! Turning "open Spotify" into something the Windows shell can open. Pure lookup (tested on
//! every OS); `mm-input` does the opening and `mm-instant` lists the built-in apps.

use crate::startmenu::{self, Shortcut};

/// Built-in apps and settings pages: (name shown, other names people say, what the shell opens).
/// The target is a program on the PATH or in App Paths, or a URI scheme.
const BUILTIN: &[(&str, &[&str], &str)] = &[
    ("File Explorer", &["explorer", "files", "finder", "this pc", "my computer"], "explorer.exe"),
    ("Settings", &["system settings", "preferences", "system preferences", "prefs"], "ms-settings:"),
    ("Calculator", &["calc"], "calc.exe"),
    ("Notepad", &["text edit", "textedit"], "notepad.exe"),
    ("Terminal", &["windows terminal", "console"], "wt.exe"),
    ("Command Prompt", &["cmd"], "cmd.exe"),
    ("PowerShell", &["windows powershell"], "powershell.exe"),
    ("Task Manager", &["activity monitor"], "taskmgr.exe"),
    ("Paint", &[], "mspaint.exe"),
    ("Snipping Tool", &["screenshot tool"], "snippingtool.exe"),
    ("Control Panel", &[], "control.exe"),
    ("Microsoft Edge", &["edge"], "msedge.exe"),
    ("Google Chrome", &["chrome"], "chrome.exe"),
    ("Firefox", &[], "firefox.exe"),
    ("Brave", &["brave browser"], "brave.exe"),
    ("Microsoft Word", &["word"], "winword.exe"),
    ("Microsoft Excel", &["excel"], "excel.exe"),
    ("Microsoft PowerPoint", &["powerpoint"], "powerpnt.exe"),
    ("Microsoft Outlook", &["outlook"], "outlook.exe"),
    ("Mail", &["email", "e mail"], "outlookmail:"),
    ("Calendar", &["cal"], "outlookcal:"),
    ("Microsoft Store", &["store", "app store"], "ms-windows-store:"),
    ("Photos", &[], "ms-photos:"),
    ("Camera", &[], "microsoft.windows.camera:"),
    ("Clock", &["alarms"], "ms-clock:"),
    ("Maps", &[], "bingmaps:"),
];

/// Is this window title one of the app called `name`? Windows programs put their name last
/// ("report - Visual Studio Code") or alone ("Calculator"). A name that only appears somewhere in
/// the title does not count: "Release notes - Google Chrome" is not Notes.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn title_is_of(title: &str, name: &str) -> bool {
    // Edge writes an invisible character inside its own name.
    let plain = |s: &str| startmenu::norm(&s.replace('\u{200b}', ""));
    let q = plain(name);
    let last = plain([" - ", " – ", " — ", " | "].iter().fold(title, |t, s| t.rsplit(s).next().unwrap_or(t)));
    // "Microsoft Word" signs its windows "Word".
    q.len() >= 3 && !last.is_empty() && (last == q || q.strip_prefix("microsoft ").is_some_and(|q| q == last))
}

/// The built-in apps as (name shown, other names, shell target).
pub fn builtin_apps() -> impl Iterator<Item = (&'static str, &'static [&'static str], &'static str)> {
    BUILTIN.iter().copied()
}

/// What to hand the shell for a built-in name.
pub fn builtin(name: &str) -> Option<&'static str> {
    let q = startmenu::norm(name);
    BUILTIN.iter().find(|(shown, others, _)| startmenu::norm(shown) == q || others.contains(&q.as_str())).map(|(_, _, t)| *t)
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
        assert_eq!(builtin("task manager"), Some("taskmgr.exe"));
        assert_eq!(builtin("chrome"), Some("chrome.exe"));
    }

    #[test]
    fn window_titles_name_their_app_last() {
        assert!(title_is_of("Calculator", "calculator"));
        assert!(title_is_of("main.rs - marsmelo - Visual Studio Code", "visual studio code"));
        assert!(title_is_of("Chat | Sam - Lee | Microsoft Teams", "Microsoft Teams"));
        assert!(title_is_of("Document1 - Word", "Microsoft Word"));
        assert!(title_is_of("News - Personal - Microsoft\u{200b} Edge", "microsoft edge"));
        // "quit Notes" closed the browser because of a page's title.
        assert!(!title_is_of("Release notes - Google Chrome", "notes"));
        assert!(!title_is_of("Spotify Wrapped - Mozilla Firefox", "spotify"));
        assert!(!title_is_of("", "x") && !title_is_of("Mail", ""));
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
