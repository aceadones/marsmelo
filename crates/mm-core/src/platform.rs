//! Mac wording on a PC. The prompts and tool descriptions are written for a Mac ("this Mac",
//! "Finder", "cmd+n"); on Windows this module rewrites them so the model and the person see the
//! right words. `adapt_for` takes the system as a parameter so both sides are tested on any OS.

/// Rewrite Mac wording for the chosen system (`windows == false` returns the text unchanged).
pub fn adapt_for(text: &str, windows: bool) -> String {
    if !windows {
        return text.to_string();
    }
    // Longest phrases first, so "System Settings" wins over a shorter overlap.
    const MAP: &[(&str, &str)] = &[
        ("operates this Mac", "operates this PC"),
        ("on this Mac", "on this PC"),
        ("this Mac", "this PC"),
        ("your Mac", "your PC"),
        ("the Mac", "the PC"),
        ("System Settings", "Settings"),
        ("System Events, ", ""),
        ("Finder", "File Explorer"),
        ("Safari", "Edge"),
        ("menu bar", "system tray"),
        ("Keychain", "Credential Manager"),
        ("macOS", "Windows"),
        ("cmd+", "ctrl+"),
        ("⌘", "Ctrl+"),
        ("⌥Space", "Ctrl+Alt+Space"),
        ("Command", "Ctrl"),
        ("Option", "Alt"),
    ];
    MAP.iter().fold(text.to_string(), |s, (from, to)| s.replace(from, to))
}

/// [`adapt_for`] for the system this build runs on.
pub fn adapt(text: &str) -> String {
    adapt_for(text, cfg!(windows))
}

/// Shortcut rules for the model on Windows (empty on a Mac).
pub fn shortcut_note(windows: bool) -> &'static str {
    if windows {
        "\nThis is a Windows PC. Write shortcuts with ctrl (\"ctrl+n\", \"ctrl+shift+t\"); \"cmd\" is accepted and also means ctrl. \
\"win\" is the Windows key and \"alt\" is Alt. Open apps with open_app or the Start menu (win+s), switch with alt+tab, close with alt+f4.\n"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_is_left_alone() {
        let t = "You operate this Mac. Press cmd+n in Finder.";
        assert_eq!(adapt_for(t, false), t);
    }

    #[test]
    fn windows_gets_pc_words() {
        let t = adapt_for("operates this Mac; open Finder, System Settings or Safari; press cmd+shift+t; see the menu bar. Keychain on macOS", true);
        assert_eq!(t, "operates this PC; open File Explorer, Settings or Edge; press ctrl+shift+t; see the system tray. Credential Manager on Windows");
        assert_eq!(adapt_for("⌥Space and ⌘D", true), "Ctrl+Alt+Space and Ctrl+D");
        assert!(shortcut_note(true).contains("Windows key") && shortcut_note(false).is_empty());
    }
}
