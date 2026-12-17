//! The installed-app index and fuzzy app-name matching.
//!
//! `AppIndex::scan` reads every `.app` in the usual folders on a Mac (name, display
//! name, bundle id from `Info.plist`), or every Start-menu shortcut plus the built-in apps
//! (Settings, Calculator, File Explorer ...) on Windows; `load_or_scan` keeps the result in a
//! small JSON cache that is reused until one of the folders changes.

use crate::text::lev;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct App {
    /// The name shown to people ("Visual Studio Code").
    pub name: String,
    pub bundle_id: Option<String>,
    pub path: Option<String>,
    /// Other names: CFBundleName, file name.
    #[serde(default)]
    pub alt_names: Vec<String>,
}

impl App {
    pub fn new(name: &str, bundle_id: &str) -> App {
        App { name: name.into(), bundle_id: Some(bundle_id.into()), path: None, alt_names: vec![] }
    }
    /// What to hand to `open`: the bundle id when known.
    pub fn open_target(&self) -> &str {
        self.bundle_id.as_deref().unwrap_or(&self.name)
    }
}

/// How sure a match is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score(pub u32);

impl Score {
    /// Name, alias or spelling-without-spaces matched exactly.
    pub const EXACT: Score = Score(100);
}

#[derive(Debug, Default)]
pub struct AppIndex {
    apps: Vec<App>,
    /// Normalised names per app (parallel to `apps`): each name and its no-space form.
    names: Vec<Vec<String>>,
}

/// Folders searched for apps (the Start menu on Windows).
#[cfg(windows)]
pub fn app_dirs() -> Vec<PathBuf> {
    mm_sys::startmenu::dirs()
}

/// Folders searched for apps.
#[cfg(not(windows))]
pub fn app_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities"]
        .iter()
        .map(PathBuf::from)
        .collect();
    if let Ok(h) = std::env::var("HOME") {
        v.push(Path::new(&h).join("Applications"));
    }
    v
}

/// Lowercase letters and digits, single spaces ("Visual Studio Code" -> "visual studio code").
pub fn norm_name(s: &str) -> String {
    let s = s.to_lowercase().replace('&', " and ");
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

/// (alias, candidate names or bundle ids, first one installed wins)
const ALIASES: &[(&str, &[&str])] = &[
    ("chrome", &["Google Chrome", "com.google.Chrome"]),
    ("google chrome", &["Google Chrome"]),
    ("chromium", &["Chromium"]),
    ("vs code", &["Visual Studio Code", "com.microsoft.VSCode"]),
    ("vscode", &["Visual Studio Code", "com.microsoft.VSCode"]),
    ("code", &["Visual Studio Code", "com.microsoft.VSCode"]),
    ("visual studio", &["Visual Studio Code"]),
    ("settings", &["System Settings", "com.apple.systempreferences", "System Preferences", "Settings"]),
    ("system settings", &["System Settings", "com.apple.systempreferences", "Settings"]),
    ("preferences", &["System Settings", "com.apple.systempreferences", "System Preferences", "Settings"]),
    ("system preferences", &["System Settings", "com.apple.systempreferences", "System Preferences"]),
    ("prefs", &["System Settings", "System Preferences"]),
    ("email", &["Mail", "com.apple.mail", "Outlook"]),
    ("e mail", &["Mail", "com.apple.mail"]),
    ("mail", &["Mail", "com.apple.mail"]),
    ("imessage", &["Messages", "com.apple.MobileSMS"]),
    ("texts", &["Messages", "com.apple.MobileSMS"]),
    ("sms", &["Messages", "com.apple.MobileSMS"]),
    ("messages", &["Messages", "com.apple.MobileSMS"]),
    ("facetime", &["FaceTime", "com.apple.FaceTime"]),
    ("face time", &["FaceTime", "com.apple.FaceTime"]),
    ("cal", &["Calendar", "com.apple.iCal"]),
    ("calendar", &["Calendar", "com.apple.iCal"]),
    ("address book", &["Contacts", "com.apple.AddressBook"]),
    ("contacts", &["Contacts", "com.apple.AddressBook"]),
    ("finder", &["Finder", "com.apple.finder", "File Explorer"]),
    ("file explorer", &["File Explorer", "Finder"]),
    ("explorer", &["File Explorer", "Finder"]),
    ("files", &["Finder", "com.apple.finder", "File Explorer"]),
    ("terminal", &["Terminal", "com.apple.Terminal", "Windows Terminal"]),
    ("iterm", &["iTerm", "iTerm2", "com.googlecode.iterm2"]),
    ("iterm2", &["iTerm", "iTerm2", "com.googlecode.iterm2"]),
    ("calculator", &["Calculator", "com.apple.calculator"]),
    ("paint", &["Paint"]),
    ("powershell", &["PowerShell", "Windows PowerShell"]),
    ("command prompt", &["Command Prompt"]),
    ("calc", &["Calculator", "com.apple.calculator"]),
    ("text edit", &["TextEdit", "com.apple.TextEdit"]),
    ("textedit", &["TextEdit", "com.apple.TextEdit", "Notepad"]),
    ("notepad", &["Notepad", "TextEdit"]),
    ("activity monitor", &["Activity Monitor"]),
    ("task manager", &["Activity Monitor", "Task Manager"]),
    ("app store", &["App Store", "com.apple.AppStore"]),
    ("appstore", &["App Store", "com.apple.AppStore"]),
    ("voice memos", &["Voice Memos"]),
    ("whatsapp", &["WhatsApp", "net.whatsapp.WhatsApp", "desktop.WhatsApp"]),
    ("whats app", &["WhatsApp", "net.whatsapp.WhatsApp"]),
    ("zoom", &["zoom.us", "us.zoom.xos"]),
    ("teams", &["Microsoft Teams", "Microsoft Teams (work or school)"]),
    ("word", &["Microsoft Word"]),
    ("excel", &["Microsoft Excel"]),
    ("powerpoint", &["Microsoft PowerPoint"]),
    ("outlook", &["Microsoft Outlook"]),
    ("edge", &["Microsoft Edge"]),
    ("brave", &["Brave Browser", "com.brave.Browser"]),
    ("firefox", &["Firefox", "org.mozilla.firefox"]),
    ("arc", &["Arc", "company.thebrowser.Browser"]),
    ("sublime", &["Sublime Text"]),
    ("claude", &["Claude", "com.anthropic.claudefordesktop"]),
    ("chatgpt", &["ChatGPT", "com.openai.chat"]),
    ("1password", &["1Password", "1Password 7"]),
    ("keychain", &["Keychain Access"]),
    ("disk utility", &["Disk Utility"]),
    ("quicktime", &["QuickTime Player"]),
    ("quicktime player", &["QuickTime Player"]),
    ("music", &["Music", "com.apple.Music"]),
    ("apple music", &["Music", "com.apple.Music"]),
    ("tv", &["TV", "com.apple.TV"]),
    ("photos", &["Photos", "com.apple.Photos"]),
    ("notes", &["Notes", "com.apple.Notes"]),
    ("reminders", &["Reminders", "com.apple.reminders"]),
    ("maps", &["Maps", "com.apple.Maps"]),
    ("safari", &["Safari", "com.apple.Safari"]),
    ("preview", &["Preview", "com.apple.Preview"]),
    ("spotify", &["Spotify", "com.spotify.client"]),
    ("slack", &["Slack", "com.tinyspeck.slackmacgap"]),
    ("discord", &["Discord", "com.hnc.Discord"]),
    ("telegram", &["Telegram", "ru.keepcoder.Telegram"]),
    ("notion", &["Notion", "notion.id"]),
    ("figma", &["Figma", "com.figma.Desktop"]),
    ("xcode", &["Xcode", "com.apple.dt.Xcode"]),
    ("cursor", &["Cursor"]),
];

impl AppIndex {
    pub fn from_apps(apps: Vec<App>) -> AppIndex {
        let names = apps
            .iter()
            .map(|a| {
                let mut v: Vec<String> = std::iter::once(&a.name).chain(a.alt_names.iter()).map(|n| norm_name(n)).collect();
                v.sort();
                v.dedup();
                v.retain(|n| !n.is_empty());
                v
            })
            .collect();
        AppIndex { apps, names }
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    pub fn len(&self) -> usize {
        self.apps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }

    /// Every Start-menu shortcut, then the built-in apps that have no shortcut of their own.
    #[cfg(windows)]
    pub fn scan() -> AppIndex {
        let mut apps: Vec<App> = mm_sys::startmenu::scan()
            .into_iter()
            .map(|s| App { name: s.name, bundle_id: None, path: Some(s.path.to_string_lossy().into_owned()), alt_names: vec![] })
            .collect();
        for (name, others, target) in mm_sys::launch::builtin_apps() {
            if !apps.iter().any(|a| norm_name(&a.name) == norm_name(name)) {
                apps.push(App { name: name.into(), bundle_id: None, path: Some(target.into()), alt_names: others.iter().map(|o| o.to_string()).collect() });
            }
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
        AppIndex::from_apps(apps)
    }

    /// Read every app from the standard folders.
    #[cfg(not(windows))]
    pub fn scan() -> AppIndex {
        let mut apps: Vec<App> = vec![];
        for dir in app_dirs() {
            scan_dir(&dir, 0, &mut apps);
        }
        // Finder lives in CoreServices, outside the usual folders.
        if !apps.iter().any(|a| a.bundle_id.as_deref() == Some("com.apple.finder")) {
            apps.push(App { name: "Finder".into(), bundle_id: Some("com.apple.finder".into()), path: Some("/System/Library/CoreServices/Finder.app".into()), alt_names: vec![] });
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
        apps.dedup_by(|a, b| a.bundle_id.is_some() && a.bundle_id == b.bundle_id && a.name == b.name);
        AppIndex::from_apps(apps)
    }

    /// Use the cache at `cache` while the app folders have not changed since
    /// it was written; otherwise scan again and rewrite it.
    pub fn load_or_scan(cache: &Path) -> AppIndex {
        let stamp = dir_stamp();
        if let Ok(s) = std::fs::read_to_string(cache)
            && let Ok(c) = serde_json::from_str::<Cache>(&s)
            && c.stamp == stamp
            && !c.apps.is_empty()
        {
            return AppIndex::from_apps(c.apps);
        }
        let idx = AppIndex::scan();
        let c = Cache { stamp, apps: idx.apps.clone() };
        if let Some(p) = cache.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Ok(s) = serde_json::to_string(&c) {
            let _ = std::fs::write(cache, s);
        }
        idx
    }

    /// The best app for a spoken name ("chrome", "vs code", "whats app"), if any.
    pub fn find(&self, query: &str) -> Option<&App> {
        self.find_scored(query).map(|(a, _)| a)
    }

    pub fn find_scored(&self, query: &str) -> Option<(&App, Score)> {
        let mut q = norm_name(query);
        for suffix in [" app", " application", " dot app"] {
            if let Some(s) = q.strip_suffix(suffix) {
                q = s.to_string();
            }
        }
        for prefix in ["the ", "my ", "app ", "application "] {
            if let Some(s) = q.strip_prefix(prefix) {
                q = s.to_string();
            }
        }
        if q.len() < 2 || q.split(' ').count() > 4 {
            return None;
        }
        let nospace = q.replace(' ', "");

        // 1. alias table, then exact names
        if let Some((_, cands)) = ALIASES.iter().find(|(a, _)| *a == q) {
            for c in *cands {
                if let Some(i) = self.apps.iter().position(|a| a.bundle_id.as_deref() == Some(c) || norm_name(&a.name) == norm_name(c)) {
                    return Some((&self.apps[i], Score::EXACT));
                }
            }
        }
        for (i, ns) in self.names.iter().enumerate() {
            if ns.iter().any(|n| *n == q || n.replace(' ', "") == nospace) {
                return Some((&self.apps[i], Score::EXACT));
            }
        }
        // bundle id spoken in full ("com.apple.notes")
        if let Some(a) = self.apps.iter().find(|a| a.bundle_id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(query.trim()))) {
            return Some((a, Score::EXACT));
        }

        // 2. every query word is a word (or a 4+ letter start of a word) of the name
        let qt: Vec<&str> = q.split(' ').collect();
        let mut best: Option<(usize, u32, usize)> = None; // (index, score, name length)
        for (i, ns) in self.names.iter().enumerate() {
            for n in ns {
                let nt: Vec<&str> = n.split(' ').collect();
                let covered = qt.iter().all(|w| {
                    nt.iter().any(|t| t == w || (w.len() >= 4 && t.starts_with(w)) || (w.len() >= 3 && t.len() >= 4 && t.starts_with(w) && qt.len() == 1))
                });
                if covered {
                    let exact_words = qt.iter().filter(|w| nt.contains(w)).count();
                    let score = 50 + (40 * qt.len() / nt.len().max(1)) as u32 + exact_words as u32;
                    if best.is_none_or(|(_, s, l)| score > s || (score == s && n.len() < l)) {
                        best = Some((i, score.min(95), n.len()));
                    }
                }
            }
        }
        if let Some((i, s, _)) = best {
            return Some((&self.apps[i], Score(s)));
        }

        // 3. typos
        if q.len() >= 4 {
            let max = if q.len() >= 9 { 2 } else { 1 };
            let mut fuzzy: Option<(usize, usize)> = None;
            for (i, ns) in self.names.iter().enumerate() {
                for n in ns {
                    let d = lev(&q, n, max).or_else(|| lev(&nospace, &n.replace(' ', ""), max));
                    if let Some(d) = d
                        && fuzzy.is_none_or(|(_, bd)| d < bd)
                    {
                        fuzzy = Some((i, d));
                    }
                }
            }
            if let Some((i, _)) = fuzzy {
                return Some((&self.apps[i], Score(70)));
            }
        }
        None
    }

    /// The installed app that a spoken name points to by alias only
    /// (used for browser checks and tests).
    pub fn has(&self, query: &str) -> bool {
        self.find(query).is_some()
    }
}

#[derive(Serialize, Deserialize)]
struct Cache {
    stamp: Vec<(String, u64)>,
    apps: Vec<App>,
}

fn dir_stamp() -> Vec<(String, u64)> {
    app_dirs()
        .iter()
        .map(|d| {
            let m = std::fs::metadata(d)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (d.to_string_lossy().into_owned(), m)
        })
        .collect()
}

#[cfg(not(windows))]
fn scan_dir(dir: &Path, depth: u32, out: &mut Vec<App>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if fname.starts_with('.') {
            continue;
        }
        if let Some(stem) = fname.strip_suffix(".app") {
            if let Some(a) = read_app(&p, stem) {
                out.push(a);
            }
        } else if depth == 0 && dir == Path::new("/Applications") && p.is_dir() && fname != "Utilities" {
            // one level of vendor folders (/Applications/Adobe Photoshop/...)
            scan_dir(&p, 1, out);
        }
    }
}

#[cfg(not(windows))]
fn read_app(path: &Path, stem: &str) -> Option<App> {
    let v = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let d = v.as_dictionary()?;
    let flag = |k: &str| d.get(k).is_some_and(|v| v.as_boolean() == Some(true) || v.as_string().is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true")));
    if flag("LSUIElement") || flag("LSBackgroundOnly") {
        return None;
    }
    let s = |k: &str| d.get(k).and_then(|v| v.as_string()).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let display = s("CFBundleDisplayName");
    let bname = s("CFBundleName");
    let name = display.clone().or_else(|| bname.clone()).unwrap_or_else(|| stem.to_string());
    let mut alt: Vec<String> = [display, bname, Some(stem.to_string())].into_iter().flatten().filter(|n| *n != name).collect();
    alt.sort();
    alt.dedup();
    Some(App { name, bundle_id: s("CFBundleIdentifier"), path: Some(path.to_string_lossy().into_owned()), alt_names: alt })
}

/// A realistic app list for tests and the CLI's `--fake` mode.
pub fn sample_apps() -> AppIndex {
    let a = |n: &str, b: &str| App::new(n, b);
    AppIndex::from_apps(vec![
        a("Safari", "com.apple.Safari"),
        a("Mail", "com.apple.mail"),
        a("Messages", "com.apple.MobileSMS"),
        a("Notes", "com.apple.Notes"),
        a("Calendar", "com.apple.iCal"),
        a("Calculator", "com.apple.calculator"),
        a("FaceTime", "com.apple.FaceTime"),
        a("Finder", "com.apple.finder"),
        a("Terminal", "com.apple.Terminal"),
        a("System Settings", "com.apple.systempreferences"),
        a("Music", "com.apple.Music"),
        a("Photos", "com.apple.Photos"),
        a("Maps", "com.apple.Maps"),
        a("News", "com.apple.news"),
        a("TextEdit", "com.apple.TextEdit"),
        a("Preview", "com.apple.Preview"),
        a("Activity Monitor", "com.apple.ActivityMonitor"),
        a("App Store", "com.apple.AppStore"),
        a("Reminders", "com.apple.reminders"),
        a("Contacts", "com.apple.AddressBook"),
        a("Spotify", "com.spotify.client"),
        a("Google Chrome", "com.google.Chrome"),
        a("Firefox", "org.mozilla.firefox"),
        a("Visual Studio Code", "com.microsoft.VSCode"),
        a("WhatsApp", "net.whatsapp.WhatsApp"),
        a("Slack", "com.tinyspeck.slackmacgap"),
        a("Discord", "com.hnc.Discord"),
        a("zoom.us", "us.zoom.xos"),
        a("Notion", "notion.id"),
        a("Figma", "com.figma.Desktop"),
        a("Xcode", "com.apple.dt.Xcode"),
        a("Microsoft Word", "com.microsoft.Word"),
        a("Microsoft Excel", "com.microsoft.Excel"),
        a("Claude", "com.anthropic.claudefordesktop"),
        a("Cursor", "com.todesktop.230313mzl4w4u92"),
        a("iTerm", "com.googlecode.iterm2"),
        a("1Password", "com.1password.1password"),
        a("Obsidian", "md.obsidian"),
        a("Telegram", "ru.keepcoder.Telegram"),
        a("VLC", "org.videolan.vlc"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(q: &str) -> Option<String> {
        sample_apps().find(q).map(|a| a.name.clone())
    }

    #[test]
    fn aliases_and_fuzzy() {
        assert_eq!(n("spotify").as_deref(), Some("Spotify"));
        assert_eq!(n("chrome").as_deref(), Some("Google Chrome"));
        assert_eq!(n("vs code").as_deref(), Some("Visual Studio Code"));
        assert_eq!(n("VSCode").as_deref(), Some("Visual Studio Code"));
        assert_eq!(n("settings").as_deref(), Some("System Settings"));
        assert_eq!(n("whats app").as_deref(), Some("WhatsApp"));
        assert_eq!(n("face time").as_deref(), Some("FaceTime"));
        assert_eq!(n("spotfy").as_deref(), Some("Spotify"));
        assert_eq!(n("activity").as_deref(), Some("Activity Monitor"));
        assert_eq!(n("word").as_deref(), Some("Microsoft Word"));
        assert_eq!(n("zoom").as_deref(), Some("zoom.us"));
        assert_eq!(n("email").as_deref(), Some("Mail"));
    }

    #[test]
    fn non_apps_do_not_match() {
        assert_eq!(n("the email from sam and reply"), None);
        assert_eq!(n("a poem about cats"), None);
        assert_eq!(n("x"), None);
        assert_eq!(n("quantum physics"), None);
    }

    #[test]
    fn cache_round_trip() {
        let dir = std::env::temp_dir().join(format!("mm-instant-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("apps.json");
        let a = AppIndex::load_or_scan(&f);
        assert!(f.exists());
        let b = AppIndex::load_or_scan(&f);
        assert_eq!(a.len(), b.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
