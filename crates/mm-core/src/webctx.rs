//! Reading the address of the front browser tab, for website rules.
//!
//! First through Accessibility (the address bar), which needs no extra permission.
//! If that finds nothing on a Mac, Safari and the Chromium browsers can be asked with AppleScript
//! (this needs the Automation permission, and macOS asks the first time). Windows has no
//! second way, so a browser that hides its address bar from UI Automation is read as "unknown".

use mm_ax::Element;
use std::collections::VecDeque;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Bundle ids of browsers whose front tab we can read.
const BROWSERS: &[&str] = &[
    "com.apple.safari",
    "com.apple.safaritechnologypreview",
    "com.google.chrome",
    "com.google.chrome.canary",
    "com.brave.browser",
    "com.microsoft.edgemac",
    "company.thebrowser.browser",
    "org.mozilla.firefox",
    "com.operasoftware.opera",
    "com.vivaldi.vivaldi",
    "org.chromium.chromium",
    // Windows: the program's file name stands in for the bundle id.
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "chromium.exe",
    "arc.exe",
];

pub fn is_browser(bundle: &str) -> bool {
    BROWSERS.iter().any(|b| b.eq_ignore_ascii_case(bundle))
}

fn looks_like_address_bar(label: &str) -> bool {
    let l = label.to_lowercase();
    ["address", "url", "location", "smart search", "search or enter", "search with", "enter address"].iter().any(|k| l.contains(k))
}

/// The address bar's text, found by walking the window's top-level toolbar controls.
pub fn address_bar_value(pid: i32) -> Option<String> {
    let app = Element::application(pid);
    let win = app.attr_element("AXFocusedWindow").or_else(|| app.attr_element("AXMainWindow"))?;
    let mut queue = VecDeque::from([(win, 0u8)]);
    let mut seen = 0;
    while let Some((el, depth)) = queue.pop_front() {
        seen += 1;
        if seen > 500 {
            break;
        }
        let role = el.attr_string("AXRole").unwrap_or_default();
        if matches!(role.as_str(), "AXTextField" | "AXComboBox") {
            let label = el.attr_string("AXDescription").or_else(|| el.attr_string("AXTitle")).unwrap_or_default();
            if looks_like_address_bar(&label)
                && let Some(v) = el.attr_string("AXValue").filter(|v| !v.trim().is_empty())
            {
                return Some(v);
            }
        }
        // The page itself is huge and holds no address bar.
        if depth < 7 && role != "AXWebArea" {
            for c in el.attr_elements("AXChildren") {
                queue.push_back((c, depth + 1));
            }
        }
    }
    None
}

/// Ask the browser itself. Only for apps we know the script for; never launches anything.
pub fn applescript_url(app_name: &str, bundle: &str) -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    let script = match bundle.to_lowercase().as_str() {
        "com.apple.safari" | "com.apple.safaritechnologypreview" => {
            format!("tell application \"{app_name}\" to get URL of front document")
        }
        "com.google.chrome" | "com.google.chrome.canary" | "com.brave.browser" | "com.microsoft.edgemac" | "company.thebrowser.browser" | "com.vivaldi.vivaldi"
        | "org.chromium.chromium" => format!("tell application \"{app_name}\" to get URL of active tab of front window"),
        _ => return None,
    };
    if app_name.contains('"') || app_name.contains('\\') {
        return None;
    }
    let mut child = Command::new("/usr/bin/osascript").args(["-e", &script]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(st) if st.success() => break,
            Some(_) => return None,
            None if start.elapsed() > Duration::from_millis(2500) => {
                let _ = child.kill();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// The URL of the front tab of a browser process, if it can be read.
pub fn browser_url(pid: i32, app_name: &str, bundle: &str) -> Option<String> {
    if !is_browser(bundle) {
        return None;
    }
    address_bar_value(pid).or_else(|| applescript_url(app_name, bundle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_and_address_labels() {
        assert!(is_browser("com.google.Chrome"));
        assert!(is_browser("com.apple.Safari"));
        assert!(!is_browser("com.apple.Terminal"));
        assert!(looks_like_address_bar("Address and search bar"));
        assert!(looks_like_address_bar("Smart Search field"));
        assert!(!looks_like_address_bar("Subject"));
    }

    #[test]
    fn unknown_browsers_have_no_script() {
        assert_eq!(applescript_url("Firefox", "org.mozilla.firefox"), None);
        assert_eq!(applescript_url("Evil\" & quit", "com.apple.Safari"), None);
    }
}
