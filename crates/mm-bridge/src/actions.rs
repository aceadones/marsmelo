//! Script templates for every bridge action. Text from the caller only enters a
//! script through `crate::escape`. Template pieces that are not escaped are
//! fixed literals or integers parsed and re-printed by this module.

use crate::escape::{applescript_string as asq, html, js_string, percent};
use crate::{BridgeError, Invocation, Opts, Plan, Risk};
use serde_json::Value;

const MAX_TEXT: usize = 20_000;

type R<T> = Result<T, BridgeError>;

fn bad<T>(m: impl Into<String>) -> R<T> {
    Err(BridgeError::bad_args(m))
}

fn opt_str(a: &Value, k: &str) -> R<Option<String>> {
    match &a[k] {
        Value::Null => Ok(None),
        Value::String(s) if s.chars().count() > MAX_TEXT => bad(format!("`{k}` is too long")),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        Value::Number(n) => Ok(Some(n.to_string())),
        _ => bad(format!("`{k}` must be text")),
    }
}

fn req_str(a: &Value, k: &str) -> R<String> {
    opt_str(a, k)?.ok_or_else(|| BridgeError::bad_args(format!("`{k}` is required")))
}

fn opt_bool(a: &Value, k: &str) -> bool {
    a[k].as_bool().unwrap_or(false)
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>()) }
}

fn pill(s: &str) -> String {
    clip(s, 28)
}

struct Draft {
    app: &'static str,
    action: String,
    risk: Risk,
    confirm_reason: Option<String>,
    describe: String,
    pill: String,
    invocation: Invocation,
    changes_ui: bool,
    timeout_secs: u64,
}

impl Draft {
    fn new(app: &'static str, action: &str, describe: impl Into<String>, pill_text: &str, inv: Invocation) -> Draft {
        Draft {
            app,
            action: action.into(),
            risk: Risk::Safe,
            confirm_reason: None,
            describe: describe.into(),
            pill: pill(pill_text),
            invocation: inv,
            changes_ui: false,
            timeout_secs: 30,
        }
    }
    fn confirm(mut self, reason: impl Into<String>) -> Draft {
        self.risk = Risk::Confirm;
        self.confirm_reason = Some(reason.into());
        self
    }
    fn ui(mut self) -> Draft {
        self.changes_ui = true;
        self
    }
    fn done(self) -> Plan {
        Plan {
            app: self.app,
            action: self.action,
            risk: self.risk,
            confirm_reason: self.confirm_reason,
            describe: self.describe,
            pill: self.pill,
            invocation: self.invocation,
            changes_ui: self.changes_ui,
            timeout_secs: self.timeout_secs,
        }
    }
}

fn osa(s: String) -> Invocation {
    Invocation::AppleScript(s)
}

/// `app` is always a fixed application name from this module, never caller text.
fn activate(app: &str, opts: Opts) -> String {
    if opts.activate { format!("\n    tell application \"{app}\" to activate") } else { String::new() }
}

pub fn canonical_app(app: &str) -> Option<&'static str> {
    let k: String = app.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    Some(match k.as_str() {
        "mail" => "mail",
        "notes" => "notes",
        "calendar" => "calendar",
        "reminders" => "reminders",
        "music" | "applemusic" | "itunes" => "music",
        "spotify" => "spotify",
        "finder" => "finder",
        "safari" => "safari",
        "chrome" | "googlechrome" => "chrome",
        "brave" | "bravebrowser" => "brave",
        "systemevents" | "menu" => "system_events",
        "shortcuts" => "shortcuts",
        _ => return None,
    })
}

pub fn plan(app: &str, action: &str, args: &Value, opts: Opts) -> R<Plan> {
    let canon = canonical_app(app).ok_or_else(|| BridgeError::new("unknown_app", format!("No bridge for \"{}\". See the bridge catalogue.", clip(app, 40))))?;
    let action_k = action.trim().to_lowercase().replace([' ', '-'], "_");
    let empty = Value::Object(Default::default());
    let args = if args.is_null() { &empty } else { args };
    if !args.is_object() {
        return bad("`args` must be an object");
    }
    let d = match canon {
        "mail" => mail(&action_k, args, opts)?,
        "notes" => notes(&action_k, args)?,
        "calendar" => calendar(&action_k, args)?,
        "reminders" => reminders(&action_k, args)?,
        "music" => player("Music", "music", &action_k, args)?,
        "spotify" => spotify(&action_k, args, opts)?,
        "finder" => finder(&action_k, args, opts)?,
        "safari" => browser(Browser::Safari, &action_k, args, opts)?,
        "chrome" => browser(Browser::Chrome("Google Chrome", "chrome"), &action_k, args, opts)?,
        "brave" => browser(Browser::Chrome("Brave Browser", "brave"), &action_k, args, opts)?,
        "system_events" => system_events(&action_k, args)?,
        _ => shortcuts(&action_k, args)?,
    };
    Ok(d.done())
}

fn unknown<T>(app: &str, action: &str) -> R<T> {
    Err(BridgeError::new("unknown_action", format!("{app} has no action \"{}\". See the bridge catalogue.", clip(action, 40))))
}

// ---------- dates ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub y: u32,
    pub mo: u32,
    pub d: u32,
    pub h: u32,
    pub mi: u32,
}

/// Parse "YYYY-MM-DD", "YYYY-MM-DD HH:MM" or "YYYY-MM-DDTHH:MM[:SS]".
pub fn parse_when(s: &str) -> R<When> {
    let s = s.trim();
    let err = || BridgeError::bad_args(format!("\"{}\" is not a date: use YYYY-MM-DD HH:MM", clip(s, 40)));
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    let dp: Vec<&str> = date.split('-').collect();
    if dp.len() != 3 || dp[0].len() != 4 {
        return Err(err());
    }
    let num = |x: &str| -> R<u32> {
        if x.is_empty() || x.len() > 4 || !x.bytes().all(|b| b.is_ascii_digit()) { Err(err()) } else { x.parse().map_err(|_| err()) }
    };
    let (y, mo, d) = (num(dp[0])?, num(dp[1])?, num(dp[2])?);
    let (h, mi) = match time {
        None | Some("") => (0, 0),
        Some(t) => {
            let tp: Vec<&str> = t.split(':').collect();
            if tp.len() < 2 || tp.len() > 3 {
                return Err(err());
            }
            (num(tp[0])?, num(tp[1])?)
        }
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || !(1970..=2200).contains(&y) {
        return Err(err());
    }
    Ok(When { y, mo, d, h, mi })
}

/// AppleScript that builds a date in `var`, independent of the Mac's locale.
/// Only integers parsed by `parse_when` are printed.
fn date_script(var: &str, w: When) -> String {
    format!(
        "set {var} to current date\n    set day of {var} to 1\n    set year of {var} to {}\n    set month of {var} to {}\n    set day of {var} to {}\n    set time of {var} to {}",
        w.y,
        w.mo,
        w.d,
        w.h * 3600 + w.mi * 60
    )
}

// ---------- Mail ----------

fn recipients(raw: &str) -> R<Vec<String>> {
    let v: Vec<String> = raw.split([',', ';']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    if v.iter().any(|a| a.chars().any(|c| c.is_control())) {
        return bad("address contains a control character");
    }
    if v.len() > 50 {
        return bad("too many recipients");
    }
    Ok(v)
}

fn mail(action: &str, a: &Value, opts: Opts) -> R<Draft> {
    match action {
        "compose" | "draft" | "new_message" => {
            let to = opt_str(a, "to")?;
            let cc = opt_str(a, "cc")?;
            let subject = opt_str(a, "subject")?;
            let body = opt_str(a, "body")?;
            if to.is_none() && subject.is_none() && body.is_none() {
                return bad("give at least one of to, subject, body");
            }
            let mut s = String::from("tell application \"Mail\"\n    set m to make new outgoing message with properties {visible:true");
            if let Some(x) = &subject {
                s.push_str(&format!(", subject:{}", asq(x)?));
            }
            if let Some(x) = &body {
                s.push_str(&format!(", content:{}", asq(x)?));
            }
            s.push_str("}\n    tell m\n");
            for addr in recipients(to.as_deref().unwrap_or(""))? {
                s.push_str(&format!("        make new to recipient at end of to recipients with properties {{address:{}}}\n", asq(&addr)?));
            }
            for addr in recipients(cc.as_deref().unwrap_or(""))? {
                s.push_str(&format!("        make new cc recipient at end of cc recipients with properties {{address:{}}}\n", asq(&addr)?));
            }
            s.push_str("    end tell");
            s.push_str(&activate("Mail", opts));
            s.push_str("\nend tell");
            let who = to.as_deref().map(|t| clip(t, 40)).unwrap_or_else(|| "nobody yet".into());
            Ok(Draft::new("mail", "compose", format!("Write an email in Mail to {who} (not sent)"), "Writing an email", osa(s)).ui())
        }
        "send" => Ok(Draft::new(
            "mail",
            "send",
            "Send the email that is open in Mail",
            "Sending the email",
            osa("tell application \"Mail\"\n    if (count of outgoing messages) is 0 then error \"There is no unsent message in Mail\" number 9001\n    send outgoing message 1\nend tell".into()),
        )
        .confirm("This will send: the email in Mail")
        .ui()),
        _ => unknown("Mail", action),
    }
}

// ---------- Notes ----------

fn notes(action: &str, a: &Value) -> R<Draft> {
    match action {
        "create" | "new" | "create_note" => {
            let title = opt_str(a, "title")?;
            let body = opt_str(a, "body")?;
            if title.is_none() && body.is_none() {
                return bad("give a title or a body");
            }
            let mut h = String::new();
            if let Some(t) = &title {
                h.push_str(&format!("<div><h1>{}</h1></div>", html(t)));
            }
            if let Some(b) = &body {
                for line in b.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
                    if line.is_empty() {
                        h.push_str("<div><br></div>");
                    } else {
                        h.push_str(&format!("<div>{}</div>", html(line)));
                    }
                }
            }
            let s = format!("tell application \"Notes\"\n    make new note with properties {{body:{}}}\nend tell", asq(&h)?);
            let label = title.or(body).unwrap_or_default();
            Ok(Draft::new("notes", "create", format!("Create a note \"{}\" in Notes", clip(&label, 40)), "Creating a note", osa(s)))
        }
        _ => unknown("Notes", action),
    }
}

// ---------- Calendar ----------

fn calendar(action: &str, a: &Value) -> R<Draft> {
    match action {
        "create_event" | "create" | "add_event" | "new_event" => {
            let title = req_str(a, "title")?;
            let start_s = req_str(a, "start")?;
            let start = parse_when(&start_s)?;
            let all_day = opt_bool(a, "all_day");
            let mut s = String::from("tell application \"Calendar\"\n    ");
            s.push_str(&date_script("sd", start));
            match opt_str(a, "end")? {
                Some(e) => {
                    s.push_str("\n    ");
                    s.push_str(&date_script("ed", parse_when(&e)?));
                }
                None if all_day => s.push_str("\n    set ed to sd + (24 * 60 * 60)"),
                None => s.push_str("\n    set ed to sd + (60 * 60)"),
            }
            match opt_str(a, "calendar")? {
                Some(c) => s.push_str(&format!("\n    set cal to first calendar whose name is {}", asq(&c)?)),
                None => s.push_str("\n    set cal to first calendar whose writable is true"),
            }
            let mut props = format!("summary:{}, start date:sd, end date:ed, allday event:{}", asq(&title)?, all_day);
            if let Some(l) = opt_str(a, "location")? {
                props.push_str(&format!(", location:{}", asq(&l)?));
            }
            if let Some(n) = opt_str(a, "notes")? {
                props.push_str(&format!(", description:{}", asq(&n)?));
            }
            s.push_str(&format!("\n    tell cal to make new event with properties {{{props}}}\nend tell"));
            Ok(Draft::new("calendar", "create_event", format!("Add \"{}\" to Calendar on {}", clip(&title, 40), clip(&start_s, 24)), "Adding an event", osa(s)))
        }
        _ => unknown("Calendar", action),
    }
}

// ---------- Reminders ----------

fn reminders(action: &str, a: &Value) -> R<Draft> {
    match action {
        "add" | "create" | "add_reminder" => {
            let title = req_str(a, "title")?;
            let mut s = String::from("tell application \"Reminders\"\n    ");
            let mut props = format!("name:{}", asq(&title)?);
            if let Some(due) = opt_str(a, "due")? {
                s.push_str(&date_script("dd", parse_when(&due)?));
                s.push_str("\n    ");
                props.push_str(", due date:dd");
            }
            if let Some(n) = opt_str(a, "notes")? {
                props.push_str(&format!(", body:{}", asq(&n)?));
            }
            match opt_str(a, "list")? {
                Some(l) => s.push_str(&format!("make new reminder at end of (first list whose name is {}) with properties {{{props}}}", asq(&l)?)),
                None => s.push_str(&format!("make new reminder with properties {{{props}}}")),
            }
            s.push_str("\nend tell");
            Ok(Draft::new("reminders", "add", format!("Add the reminder \"{}\"", clip(&title, 40)), "Adding a reminder", osa(s)))
        }
        _ => unknown("Reminders", action),
    }
}

// ---------- Music and Spotify ----------

fn player(app_name: &'static str, key: &'static str, action: &str, a: &Value) -> R<Draft> {
    let tell = |body: &str| osa(format!("tell application \"{app_name}\"\n    {body}\nend tell"));
    match action {
        "play" | "resume" => Ok(Draft::new(key, "play", format!("Play in {app_name}"), "Playing music", tell("play"))),
        "pause" => Ok(Draft::new(key, "pause", format!("Pause {app_name}"), "Pausing music", tell("pause"))),
        "next" | "next_track" => Ok(Draft::new(key, "next", format!("Skip to the next track in {app_name}"), "Next track", tell("next track"))),
        "previous" | "previous_track" => Ok(Draft::new(key, "previous", format!("Go back a track in {app_name}"), "Previous track", tell("previous track"))),
        "now_playing" | "current" => Ok(Draft::new(
            key,
            "now_playing",
            format!("See what {app_name} is playing"),
            "Checking what plays",
            tell("if player state is stopped then return \"Nothing is playing\"\n    return (name of current track) & \" - \" & (artist of current track) & \" (\" & (player state as text) & \")\""),
        )),
        "search_play" | "play_song" | "search_and_play" if key == "music" => {
            let q = req_str(a, "query")?;
            let kind = opt_str(a, "kind")?.unwrap_or_else(|| "songs".into()).to_lowercase();
            let only = match kind.as_str() {
                "song" | "songs" | "track" => "songs",
                "album" | "albums" => "albums",
                "artist" | "artists" => "artists",
                "all" => "all",
                _ => return bad("kind must be songs, albums, artists or all"),
            };
            let s = format!(
                "tell application \"Music\"\n    set found to (search (first library playlist) for {} only {only})\n    if (count of found) is 0 then error \"No match in your Music library for \" & {} number 9001\n    play item 1 of found\n    return (name of item 1 of found) & \" - \" & (artist of item 1 of found)\nend tell",
                asq(&q)?,
                asq(&q)?
            );
            Ok(Draft::new("music", "search_play", format!("Search Music for \"{}\" and play it", clip(&q, 40)), &format!("Playing {}", clip(&q, 18)), osa(s)))
        }
        "play_playlist" if key == "music" => {
            let name = req_str(a, "name")?;
            let s = format!(
                "tell application \"Music\"\n    set found to (every user playlist whose name contains {})\n    if (count of found) is 0 then error \"No playlist matches \" & {} number 9001\n    play item 1 of found\n    return name of item 1 of found\nend tell",
                asq(&name)?,
                asq(&name)?
            );
            Ok(Draft::new("music", "play_playlist", format!("Play the playlist \"{}\" in Music", clip(&name, 40)), &format!("Playing {}", clip(&name, 18)), osa(s)))
        }
        _ => unknown(app_name, action),
    }
}

/// `spotify:track:ID` style URI, nothing else.
fn spotify_uri(u: &str) -> R<String> {
    let parts: Vec<&str> = u.trim().split(':').collect();
    let ok = parts.len() == 3
        && parts[0] == "spotify"
        && ["track", "album", "playlist", "artist", "show", "episode"].contains(&parts[1])
        && !parts[2].is_empty()
        && parts[2].len() <= 40
        && parts[2].bytes().all(|b| b.is_ascii_alphanumeric());
    if ok { Ok(parts.join(":")) } else { bad("uri must look like spotify:track:ID, spotify:album:ID or spotify:playlist:ID") }
}

fn spotify(action: &str, a: &Value, opts: Opts) -> R<Draft> {
    match action {
        "play_uri" | "play_track" | "play_playlist" => {
            let uri = spotify_uri(&req_str(a, "uri")?)?;
            let s = format!("tell application \"Spotify\"\n    play track {}\nend tell", asq(&uri)?);
            Ok(Draft::new("spotify", "play_uri", "Play that item in Spotify", "Playing in Spotify", osa(s)))
        }
        "search" | "search_play" | "search_and_play" => {
            // Spotify cannot search from a script: open its search page, then the model clicks the result.
            let q = req_str(a, "query")?;
            let url = format!("spotify:search:{}", percent(&q));
            let s = format!("tell application \"Spotify\"\n    open location {}{}\nend tell", asq(&url)?, activate("Spotify", opts));
            Ok(Draft::new("spotify", "search", format!("Search Spotify for \"{}\" (then pick the result)", clip(&q, 40)), "Searching Spotify", osa(s)).ui())
        }
        _ => player("Spotify", "spotify", action, a),
    }
}

// ---------- Finder ----------

/// Absolute POSIX path from "~/x" or "/x". No relative paths, no `..`.
pub fn normalize_path(p: &str) -> R<String> {
    let p = p.trim();
    if p.contains('\0') {
        return bad("path contains a NUL character");
    }
    let home = || std::env::var("HOME").map_err(|_| BridgeError::bad_args("cannot find the home folder"));
    let full = if p == "~" {
        home()?
    } else if let Some(rest) = p.strip_prefix("~/") {
        format!("{}/{rest}", home()?)
    } else {
        p.to_string()
    };
    if !full.starts_with('/') {
        return bad("path must be absolute or start with ~/");
    }
    if full.split('/').any(|c| c == "..") {
        return bad("path must not contain ..");
    }
    let trimmed = full.trim_end_matches('/');
    Ok(if trimmed.is_empty() { "/".into() } else { trimmed.to_string() })
}

/// Top-level folders of a home folder that are never trashed (nor anything inside them for the
/// private ones below).
const HOME_TOP: &[&str] = &["Library", "Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music", "Applications", "Public", "Sites"];
/// Folders in a home folder that hold keys, tokens and settings: nothing inside them is trashed either.
const HOME_PRIVATE: &[&str] = &["Library", ".ssh", ".gnupg", ".aws", ".config", ".kube", ".docker", ".Trash", ".local"];
/// System folders: nothing inside them is trashed, however deep.
const SYSTEM_DIRS: &[&str] = &["System", "bin", "sbin", "usr", "etc", "var", "private", "Library", "cores", "dev", "opt"];

/// What is left of a path inside a home folder ("Documents/x" for "/Users/me/Documents/x").
fn rest_in_home<'a>(path: &'a str, comps: &[&'a str]) -> Option<Vec<&'a str>> {
    if comps.first() == Some(&"Users") && comps.len() >= 3 {
        return Some(comps[2..].to_vec());
    }
    let h = std::env::var("HOME").ok()?;
    let h = h.trim_end_matches('/');
    let rest = path.strip_prefix(&format!("{h}/"))?;
    Some(rest.split('/').filter(|c| !c.is_empty()).collect())
}

/// Folders and files that must never be moved to the Trash from a bridge call: the system,
/// the top of every home folder, and everything in the places that hold keys, tokens and
/// settings (`~/Library` including Keychains, `~/.ssh`, `~/.aws`...).
fn protected_for_trash(path: &str) -> bool {
    let comps: Vec<&str> = path.split('/').filter(|c| !c.is_empty()).collect();
    if comps.len() < 2 {
        return true;
    }
    if comps[0] == "Users" && comps.len() < 3 {
        return true;
    }
    if SYSTEM_DIRS.contains(&comps[0]) {
        return true;
    }
    if matches!(comps[0], "Applications" | "Volumes") && comps.len() < 3 {
        return true;
    }
    if let Ok(h) = std::env::var("HOME")
        && path == h.trim_end_matches('/')
    {
        return true;
    }
    if let Some(rest) = rest_in_home(path, &comps) {
        let top = rest.first().copied().unwrap_or("");
        if rest.len() == 1 && HOME_TOP.contains(&top) {
            return true;
        }
        // A hidden folder in the home folder is a program's settings, not a person's file.
        if HOME_PRIVATE.contains(&top) || (top.starts_with('.') && rest.len() <= 2) {
            return true;
        }
    }
    false
}

/// File types that are safe to open: documents, pictures, audio, video. Everything else
/// (apps, scripts, installers, shortcuts, unknown types) can run code, so opening it is confirmed.
const OPEN_SAFE_EXT: &[&str] = &[
    "txt", "md", "rtf", "pdf", "doc", "docx", "pages", "xls", "xlsx", "numbers", "ppt", "pptx", "key", "csv", "odt", "ods", "epub", "png", "jpg", "jpeg", "gif", "heic", "webp", "tiff", "bmp", "svg", "mp3",
    "m4a", "wav", "aiff", "flac", "mp4", "mov", "m4v", "mkv", "avi", "webm", "json", "log", "ics", "vcf",
];

/// Does opening this path need a confirmation? Folders are fine; documents and media are fine;
/// apps, scripts, installers and anything with an unknown type are not.
fn open_needs_confirm(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("");
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    match ext {
        Some(e) if OPEN_SAFE_EXT.contains(&e.as_str()) => false,
        Some(e) if e == "app" => true,
        // No usable extension: a plain folder is safe to open, an executable file is not.
        Some(_) | None => !std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false) || name.ends_with(".app"),
    }
}

fn finder(action: &str, a: &Value, opts: Opts) -> R<Draft> {
    let path = || -> R<String> { normalize_path(&req_str(a, "path")?) };
    let act = if opts.activate { "\n    activate" } else { "" };
    match action {
        "open" | "open_path" => {
            let p = path()?;
            let s = format!("tell application \"Finder\"\n    open (POSIX file {} as alias){act}\nend tell", asq(&p)?);
            let mut d = Draft::new("finder", "open", format!("Open {}", clip(&p, 50)), "Opening a file", osa(s)).ui();
            // Opening an app, script, installer or unknown file type can run code.
            if open_needs_confirm(&p) {
                d = d.confirm(format!("This will open: {}", clip(&p, 80)));
            }
            Ok(d)
        }
        "reveal" | "show" => {
            let p = path()?;
            let s = format!("tell application \"Finder\"\n    reveal (POSIX file {} as alias){act}\nend tell", asq(&p)?);
            Ok(Draft::new("finder", "reveal", format!("Show {} in Finder", clip(&p, 50)), "Showing in Finder", osa(s)).ui())
        }
        "trash" | "move_to_trash" | "delete" => {
            let p = path()?;
            if protected_for_trash(&p) {
                return bad(format!("Refusing to move {} to the Trash: it is a system or top-level folder", clip(&p, 60)));
            }
            let s = format!("tell application \"Finder\"\n    delete (POSIX file {} as alias)\nend tell", asq(&p)?);
            Ok(Draft::new("finder", "trash", format!("Move {} to the Trash", clip(&p, 50)), "Moving to Trash", osa(s)).confirm(format!("This will move to Trash: {}", clip(&p, 60))))
        }
        _ => unknown("Finder", action),
    }
}

// ---------- Safari / Chrome / Brave ----------

#[derive(Clone, Copy)]
enum Browser {
    Safari,
    Chrome(&'static str, &'static str),
}

impl Browser {
    fn name(&self) -> &'static str {
        match self {
            Browser::Safari => "Safari",
            Browser::Chrome(n, _) => n,
        }
    }
    fn key(&self) -> &'static str {
        match self {
            Browser::Safari => "safari",
            Browser::Chrome(_, k) => k,
        }
    }
}

fn http_url(u: &str) -> R<String> {
    let u = u.trim();
    if !u.contains("://")
        && let Some((scheme, rest)) = u.split_once(':')
        && !scheme.is_empty()
        && scheme.bytes().all(|b| b.is_ascii_alphabetic())
        && !rest.starts_with(|c: char| c.is_ascii_digit())
    {
        return bad("only http and https addresses can be opened");
    }
    let u = if u.contains("://") { u.to_string() } else { format!("https://{u}") };
    let lower = u.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return bad("only http and https addresses can be opened");
    }
    if u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return bad("address must not contain spaces or control characters");
    }
    Ok(u)
}

fn browser(b: Browser, action: &str, a: &Value, opts: Opts) -> R<Draft> {
    let n = b.name();
    let k = b.key();
    let safari = matches!(b, Browser::Safari);
    let act = if opts.activate { "\n    activate" } else { "" };
    match action {
        "open_url" | "open" | "goto" => {
            let url = http_url(&req_str(a, "url")?)?;
            let s = if safari {
                format!("tell application \"Safari\"\n    open location {}{act}\nend tell", asq(&url)?)
            } else {
                format!(
                    "tell application \"{n}\"\n    if (count of windows) is 0 then make new window\n    tell front window to make new tab with properties {{URL:{}}}{act}\nend tell",
                    asq(&url)?
                )
            };
            Ok(Draft::new(k, "open_url", format!("Open {} in {n}", clip(&url, 50)), "Opening a page", osa(s)).ui())
        }
        "get_title" | "title" => {
            let expr = if safari { "name of current tab of front window" } else { "title of active tab of front window" };
            Ok(Draft::new(k, "get_title", format!("Read the page title in {n}"), "Reading the title", osa(format!("tell application \"{n}\" to return {expr}"))))
        }
        "get_url" | "url" => {
            let expr = if safari { "URL of current tab of front window" } else { "URL of active tab of front window" };
            Ok(Draft::new(k, "get_url", format!("Read the page address in {n}"), "Reading the address", osa(format!("tell application \"{n}\" to return {expr}"))))
        }
        "list_tabs" | "tabs" => {
            let title = if safari { "name of tb" } else { "title of tb" };
            let s = format!(
                "tell application \"{n}\"\n    set out to \"\"\n    set wi to 0\n    repeat with w in windows\n        set wi to wi + 1\n        set ti to 0\n        repeat with tb in tabs of w\n            set ti to ti + 1\n            set out to out & wi & \".\" & ti & tab & ({title}) & tab & (URL of tb) & linefeed\n        end repeat\n    end repeat\n    return out\nend tell"
            );
            // Every open tab's title and address goes to the model.
            Ok(Draft::new(k, "list_tabs", format!("List the open tabs in {n}"), "Listing tabs", osa(s)).confirm(format!("This will share: the titles and addresses of all open tabs in {n}")))
        }
        "run_js" | "run_javascript" | "javascript" | "js" => {
            let code = req_str(a, "script").or_else(|_| req_str(a, "js")).or_else(|_| req_str(a, "code"))?;
            let lit = js_string(&code)?;
            let s = if safari {
                format!("var app = Application(\"Safari\");\nvar r = app.doJavaScript({lit}, {{in: app.windows[0].currentTab()}});\n(r === undefined || r === null) ? \"\" : String(r);")
            } else {
                format!(
                    "var app = Application({});\nvar r = app.windows[0].activeTab().execute({{javascript: {lit}}});\n(r === undefined || r === null) ? \"\" : String(r);",
                    js_string(n)?
                )
            };
            Ok(Draft::new(k, "run_js", format!("Run JavaScript in the front tab of {n}: {}", clip(&code, 40)), "Running a script", Invocation::Jxa(s)).confirm(format!("This will run JavaScript in {n}: {}", clip(&code, 300))))
        }
        _ => unknown(n, action),
    }
}

// ---------- System Events ----------

/// Menu words that need a pause: the shared risky words, plus the ones only menus have.
const MENU_EXTRA: &[&str] = &["quit", "empty trash", "move to trash"];

fn menu_is_risky(path: &[String]) -> bool {
    // A menu called Format is about bold and italics, not about disks. Only the title is let through:
    // the item chosen from it is still checked.
    let path = match path {
        [title, rest @ ..] if title.trim().eq_ignore_ascii_case("format") => rest,
        all => all,
    };
    path.iter().any(|p| {
        let words: Vec<String> = p.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect();
        let l = format!(" {} ", words.join(" "));
        crate::RISKY_WORDS.iter().chain(MENU_EXTRA).any(|w| l.contains(&format!(" {w} ")))
    })
}

fn menu_target(a: &Value) -> R<(String, Vec<String>)> {
    let app = req_str(a, "app")?;
    let path: Vec<String> = match &a["path"] {
        Value::Array(v) => v.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| BridgeError::bad_args("path items must be text"))).collect::<R<_>>()?,
        Value::String(s) => s.split('>').map(|x| x.trim().to_string()).collect(),
        _ => return bad("`path` is required, like [\"File\", \"New Window\"] or \"File > New Window\""),
    };
    if path.len() < 2 || path.len() > 6 || path.iter().any(|p| p.trim().is_empty()) {
        return bad("path needs 2 to 6 non-empty menu names");
    }
    Ok((app, path))
}

const MENU_ACTIONS: &[&str] = &["menu_click", "click_menu", "menu"];

/// The app and menu path of a call that chooses a menu item; None for every other call and for one
/// that is not valid. For a caller that can choose it itself, without AppleScript.
pub fn menu_call(app: &str, action: &str, args: &Value) -> Option<(String, Vec<String>)> {
    let action = action.trim().to_lowercase().replace([' ', '-'], "_");
    (canonical_app(app) == Some("system_events") && MENU_ACTIONS.contains(&action.as_str())).then(|| menu_target(args).ok()).flatten()
}

fn system_events(action: &str, a: &Value) -> R<Draft> {
    match action {
        a_ if MENU_ACTIONS.contains(&a_) => {
            let (app, path) = menu_target(a)?;
            let mut expr = format!("menu bar item {} of menu bar 1", asq(&path[0])?);
            for i in 1..path.len() {
                expr = format!("menu item {} of menu {} of {}", asq(&path[i])?, asq(&path[i - 1])?, expr);
            }
            let s = format!("tell application \"System Events\"\n    tell process {}\n        click {expr}\n    end tell\nend tell", asq(&app)?);
            let shown = path.join(" > ");
            let last = path.last().cloned().unwrap_or_default();
            let mut d = Draft::new("system_events", "menu_click", format!("Choose {} in {}", clip(&shown, 60), clip(&app, 30)), &format!("Menu: {}", clip(&last, 20)), osa(s)).ui();
            if menu_is_risky(&path) {
                d = d.confirm(format!("This will click: {}", clip(&shown, 60)));
            }
            Ok(d)
        }
        _ => unknown("System Events", action),
    }
}

// ---------- Shortcuts ----------

fn shortcuts(action: &str, a: &Value) -> R<Draft> {
    match action {
        "run" | "run_shortcut" => {
            let name = req_str(a, "name")?;
            if name.starts_with('-') || name.contains('\0') || name.contains('\n') {
                return bad("invalid shortcut name");
            }
            let input = opt_str(a, "input")?;
            let mut d = Draft::new(
                "shortcuts",
                "run",
                format!("Run the shortcut \"{}\"", clip(&name, 40)),
                &format!("Shortcut: {}", clip(&name, 18)),
                Invocation::Shortcuts { args: vec!["run".into(), name.clone()], input },
            )
            .confirm(format!("This will run: the shortcut \"{}\"", clip(&name, 40)));
            d.timeout_secs = 120;
            Ok(d)
        }
        "list" => Ok(Draft::new("shortcuts", "list", "List your shortcuts", "Listing shortcuts", Invocation::Shortcuts { args: vec!["list".into()], input: None })),
        _ => unknown("Shortcuts", action),
    }
}

#[cfg(test)]
mod tests;
