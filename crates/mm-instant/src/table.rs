//! THE command table. Every fixed instant command lives here, in one place.
//!
//! To add a command, add one `c(...)` line to [`COMMANDS`]:
//!
//! ```text
//! c("id", "Group", &["phrase", ...], "Label shown while it runs", &[Step::Key("cmd+t")])
//! ```
//!
//! Phrases are written the way people talk, with two shortcuts:
//! `{a|b|c}` means "one of these" (an empty choice is allowed: `{|go }back`),
//! `[word]` means "optional" (`[a|b]`: nothing, a or b). Articles and filler ("the", "a", "this", "it",
//! "please", "hey marsmelo", "can you") are ignored when matching, so
//! "close the tab please" and "close tab" are the same phrase. Close
//! misspellings ("minimise", "fullscren") match too.
//! Chain `.risky("why")` for commands that wait for a confirm, and `.again()`
//! for commands that "again" / "more" / "a little more" may repeat.
//!
//! What is here (the `marsmelo instant --list` command prints the same table):
//!
//! * **Windows:** minimize, minimize all, full screen, close window, close all
//!   windows, zoom/maximize, next/previous window, show desktop, Mission
//!   Control, App Exposé, switch app, hide app, hide others, quit (confirm),
//!   new window, private window, force quit, Dock hide/show, emoji picker,
//!   Spotlight.
//! * **Browser and tabs:** new tab, close tab, reopen closed tab, next/previous/
//!   last tab, back, forward, reload, hard reload, stop loading, find, find
//!   next/previous, address bar, copy page address, bookmark, developer tools,
//!   print, save, zoom in/out/reset. (Dynamic ones, see `dynamic.rs`: "go to
//!   tab 3", "go to <site>", "search google for ...".)
//! * **Page:** scroll up/down/left/right, top, bottom, page up/down.
//! * **Editing:** copy, paste, paste as plain text, cut, undo, redo, select
//!   all, enter, escape, bold, italic, underline, open file. (Dynamic: "type
//!   ...", "press cmd+t".)
//! * **Media and system:** play/pause, next/previous track, volume up/down,
//!   mute/unmute/toggle mute, max/half volume, brightness up/down, screenshots
//!   (screen, area, toolbar, clipboard), lock screen (confirm), empty Trash
//!   (confirm), Finder folders. (Dynamic: "set volume to 40%".)
//!
//! Not covered because macOS has no reliable shortcut for it: Do Not Disturb /
//! Focus toggle.

use crate::text::{key_of_toks, lev, strip_fillers, tokenize};
use crate::types::Media;
use std::collections::HashMap;
use std::sync::OnceLock;

/// One thing a table command does.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    Key(&'static str),
    /// Scroll in pixels (positive = up / left-to-right as in `Action::Scroll`).
    Scroll(i32, i32),
    Media(Media),
    /// A named system helper ("mute", "unmute", "zoom_window").
    Sys(&'static str),
    /// Bring an app forward by name.
    App(&'static str),
    Volume(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct Cmd {
    pub id: &'static str,
    pub group: &'static str,
    pub phrases: &'static [&'static str],
    pub label: &'static str,
    /// Spoken reply; empty means "<label>.".
    pub reply: &'static str,
    pub steps: &'static [Step],
    pub risk: Option<&'static str>,
    pub repeatable: bool,
}

const fn c(id: &'static str, group: &'static str, phrases: &'static [&'static str], label: &'static str, steps: &'static [Step]) -> Cmd {
    Cmd { id, group, phrases, label, reply: "", steps, risk: None, repeatable: false }
}

impl Cmd {
    const fn risky(mut self, why: &'static str) -> Cmd {
        self.risk = Some(why);
        self
    }
    const fn again(mut self) -> Cmd {
        self.repeatable = true;
        self
    }
}

use Step::{App, Key, Media as M, Scroll, Sys, Volume};

/// What a command does on Windows when its Mac shortcut would not work there. Most shortcuts
/// carry over because the input layer turns "cmd" into Ctrl; this lists the rest.
/// `None`: use the table's steps. `Some(None)`: there is no Windows equivalent, so the
/// request goes to the model. `Some(Some(steps))`: do these instead.
pub fn windows_steps(id: &str) -> Option<Option<&'static [Step]>> {
    use Step::{App, Key, Sys};
    Some(Some(match id {
        "minimize" => &[Key("win+down")],
        "minimize_all" => &[Key("win+m")],
        "fullscreen" => &[Key("f11")],
        "next_window" => &[Key("alt+esc")],
        "prev_window" => &[Key("alt+shift+esc")],
        "show_desktop" => &[Key("win+d")],
        "mission_control" => &[Key("win+tab")],
        "switch_app" => &[Key("alt+tab")],
        "hide_app" => &[Key("win+down")],
        "quit_front" => &[Key("alt+f4")],
        "force_quit" => &[Key("ctrl+shift+esc")],
        "emoji" => &[Key("win+.")],
        "spotlight" => &[Key("win+s")],
        "next_tab" => &[Key("ctrl+tab")],
        "prev_tab" => &[Key("ctrl+shift+tab")],
        "back" => &[Key("alt+left")],
        "forward" => &[Key("alt+right")],
        "stop_loading" => &[Key("esc")],
        "find_next" => &[Key("f3")],
        "find_prev" => &[Key("shift+f3")],
        "dev_tools" => &[Key("f12")],
        "scroll_top" => &[Key("ctrl+home")],
        "scroll_bottom" => &[Key("ctrl+end")],
        "paste_plain" => &[Key("ctrl+shift+v")],
        "redo" => &[Key("ctrl+y")],
        "screenshot" | "screenshot_area" | "screenshot_tools" | "screenshot_clipboard" => &[Key("win+shift+s")],
        "lock_screen" => &[Key("win+l")],
        "empty_trash" => &[Sys("empty_recycle_bin")],
        "finder_downloads" => &[App("shell:Downloads")],
        "finder_documents" => &[App("shell:Personal")],
        "finder_applications" => &[App("shell:AppsFolder")],
        "finder_home" => &[App("shell:Profile")],
        "finder_window" => &[App("explorer.exe")],
        // No Windows counterpart.
        "close_all_windows" | "app_expose" | "hide_others" | "toggle_dock" | "app_settings" => return Some(None),
        _ => return None,
    }))
}



const W: &str = "Windows";
const B: &str = "Browser";
const P: &str = "Page";
const E: &str = "Editing";
const S: &str = "Media & system";
const D: &str = "Drawings";

const NOTCH: i32 = 80;
const SCROLL: i32 = 5 * NOTCH;

pub static COMMANDS: &[Cmd] = &[
    // ---------------------------------------------------------------- windows
    c("minimize", W, &["{minimize|shrink|tuck away|send to dock} [window|app]", "minimize [the] window"], "Minimizing the window", &[Key("cmd+m")]),
    c("minimize_all", W, &["minimize all [windows]", "minimize everything", "minimize all apps"], "Minimizing all windows", &[Key("cmd+alt+m")]),
    c("fullscreen", W, &["{|go |enter |exit |leave |toggle |make |go into |get out of |turn on |turn off }full screen[ mode]", "fullscreen", "make window full screen"], "Toggling full screen", &[Key("ctrl+cmd+f")]),
    c("close_window", W, &["close", "close {window|document|file|dialog|popup|this window}", "close current window", "shut window"], "Closing the window", &[Key("cmd+w")]),
    c("close_all_windows", W, &["close all windows", "close every window"], "Closing all windows", &[Key("cmd+alt+w")]),
    c("zoom_window", W, &["zoom window", "{maximize|expand|enlarge} [window]", "make window {bigger|larger}", "zoom the window"], "Zooming the window", &[Sys("zoom_window")]),
    c("next_window", W, &["{next|other|switch} window", "{switch|cycle} windows", "cycle through windows", "next window of app"], "Next window", &[Key("cmd+`")]),
    c("prev_window", W, &["{previous|prior|last} window"], "Previous window", &[Key("cmd+shift+`")]),
    c("show_desktop", W, &["show desktop", "{|go to |reveal |open }desktop", "hide all windows", "show the desktop"], "Showing the desktop", &[Key("f11")]),
    c("mission_control", W, &["{|open |show |launch |start }mission control", "show all windows", "all windows", "window overview", "overview", "show windows", "spaces"], "Opening Mission Control", &[Key("ctrl+up")]),
    c("app_expose", W, &["app expose", "app exposé", "expose", "show app windows", "windows of this app", "all windows of app"], "Showing this app's windows", &[Key("ctrl+down")]),
    c("switch_app", W, &["{next|switch|previous|last|other} app", "switch apps", "go back to previous app", "switch back", "alt tab", "cmd tab"], "Switching apps", &[Key("cmd+tab")]),
    c("hide_app", W, &["hide", "hide {app|window|this app|front app|application}"], "Hiding the app", &[Key("cmd+h")]),
    c("hide_others", W, &["hide others", "hide other {windows|apps}", "hide everything else"], "Hiding other apps", &[Key("cmd+alt+h")]),
    c("quit_front", W, &["quit", "quit {app|this app|application|front app|current app}", "exit app", "close app"], "Quitting the app", &[Key("cmd+q")]).risky("This quits the front app"),
    c("new_window", W, &["[open ]new window", "{open|create|make} window"], "Opening a new window", &[Key("cmd+n")]),
    c("private_window", W, &["[open ]new {private|incognito} {window|tab|mode}", "{open|go|start} {private|incognito}", "{private|incognito} {window|mode|browsing|tab}"], "Opening a private window", &[Key("cmd+shift+n")]),
    c("force_quit", W, &["force quit", "force quit menu", "open force quit", "force quit apps", "force quit window"], "Opening Force Quit", &[Key("cmd+alt+escape")]),
    c("toggle_dock", W, &["{hide|show|toggle|unhide} dock", "dock {on|off}", "auto hide dock"], "Toggling the Dock", &[Key("cmd+alt+d")]),
    c("emoji", S, &["emoji", "emojis", "{open|show} emoji [picker|keyboard]", "emoji picker", "emoji keyboard"], "Opening the emoji picker", &[Key("ctrl+cmd+space")]),
    c("spotlight", S, &["spotlight", "{open|show|start|launch|use} spotlight", "spotlight search"], "Opening Spotlight", &[Key("cmd+space")]),
    c("app_settings", W, &["app {settings|preferences}", "open app {settings|preferences}", "{settings|preferences} for app"], "Opening the app's settings", &[Key("cmd+,")]),
    // ---------------------------------------------------------------- drawings on the screen (Marsmelo's own bubbles, circles, arrows)
    c("draw_clear", D, &["clear [the] {screen|drawings|bubbles|circles|arrows|labels|overlay}", "{remove|hide|dismiss|erase|wipe|get rid of} [all|the] {drawings|bubbles|circles|arrows|labels|overlay|notes}", "clean [up ]the screen"], "Clearing the drawings", &[Sys("draw_clear")]),
    c("draw_bigger", D, &["{bigger|larger}", "make [it|them|the bubbles|the bubble] {bigger|larger}", "{bigger|larger} {bubble|bubbles|circles|drawings}", "increase bubble size"], "Making the drawings bigger", &[Sys("draw_bigger")]).again(),
    c("draw_smaller", D, &["smaller", "make [it|them|the bubbles|the bubble] smaller", "smaller {bubble|bubbles|circles|drawings}", "decrease bubble size"], "Making the drawings smaller", &[Sys("draw_smaller")]).again(),
    c("draw_red", D, &["make [it|them|the bubbles|the bubble|the circle|the arrow] red", "{red|red bubbles|red bubble}"], "Making the drawings red", &[Sys("draw_color:red")]),
    c("draw_blue", D, &["make [it|them|the bubbles|the bubble|the circle|the arrow] blue", "{blue|blue bubbles|blue bubble}"], "Making the drawings blue", &[Sys("draw_color:blue")]),
    c("draw_green", D, &["make [it|them|the bubbles|the bubble|the circle|the arrow] green", "{green|green bubbles|green bubble}"], "Making the drawings green", &[Sys("draw_color:green")]),
    c("draw_orange", D, &["make [it|them|the bubbles|the bubble|the circle|the arrow] orange", "{orange|orange bubbles|orange bubble}"], "Making the drawings orange", &[Sys("draw_color:orange")]),
    // ---------------------------------------------------------------- browser and tabs
    c("new_tab", B, &["[open ]new tab", "{open|create|make|start} tab", "tab new", "new browser tab"], "Opening a new tab", &[Key("cmd+t")]),
    c("close_tab", B, &["close tab", "close current tab", "shut tab"], "Closing the tab", &[Key("cmd+w")]),
    c("reopen_tab", B, &["{reopen|restore|bring back|undo close} [last|previous|recently] [closed ]tab", "open [last |previous |recently ]closed tab"], "Reopening the closed tab", &[Key("cmd+shift+t")]),
    c("next_tab", B, &["{|go to |switch to |move to |change to }{next|right} tab", "tab right", "tab forward"], "Next tab", &[Key("cmd+shift+]")]).again(),
    c("prev_tab", B, &["{|go to |switch to |move to |change to }{previous|prior|left} tab", "tab left", "tab back", "back one tab"], "Previous tab", &[Key("cmd+shift+[")]).again(),
    c("last_tab", B, &["{|go to |switch to |jump to }last tab", "final tab", "rightmost tab"], "Going to the last tab", &[Key("cmd+9")]),
    c("back", B, &["back", "go back", "navigate back", "previous page", "page back", "back page", "go to previous page", "step back"], "Going back", &[Key("cmd+[")]),
    c("forward", B, &["forward", "go forward", "navigate forward", "page forward", "forward page", "step forward"], "Going forward", &[Key("cmd+]")]),
    c("reload", B, &["{reload|refresh}", "{reload|refresh} {page|tab|site|website|window}", "reload this", "refresh this"], "Reloading", &[Key("cmd+r")]),
    c("hard_reload", B, &["hard {reload|refresh}", "force {reload|refresh}", "reload without cache", "clear cache and reload", "reload ignoring cache"], "Reloading without the cache", &[Key("cmd+shift+r")]),
    c("stop_loading", B, &["stop loading", "stop loading page", "stop page", "cancel loading"], "Stopping the page", &[Key("cmd+.")]),
    c("find", B, &["find", "find {on|in} page", "search {on|in} page", "search page", "find text", "find something", "find in document", "open find"], "Opening Find", &[Key("cmd+f")]),
    c("find_next", B, &["find next", "next match", "next result", "next find"], "Next match", &[Key("cmd+g")]).again(),
    c("find_prev", B, &["find previous", "previous match", "previous result", "previous find"], "Previous match", &[Key("cmd+shift+g")]).again(),
    c("address_bar", B, &["{address|url|location|link} bar", "{focus|select|click|edit|jump to|go to} {address|url|location|search} bar", "search bar", "edit url", "select url", "address bar"], "Focusing the address bar", &[Key("cmd+l")]),
    c("copy_url", B, &["copy [page ]{url|link|address}", "copy address", "copy page link", "get page link"], "Copying the page address", &[Key("cmd+l"), Key("cmd+c"), Key("escape")]),
    c("bookmark", B, &["bookmark", "bookmark page", "add bookmark", "add to bookmarks", "save bookmark", "bookmark site"], "Bookmarking the page", &[Key("cmd+d")]),
    c("dev_tools", B, &["{open|show} {dev|developer|inspect|web inspector} tools", "developer tools", "dev tools", "inspect element", "inspect page", "web inspector"], "Opening developer tools", &[Key("cmd+alt+i")]),
    c("print", E, &["print", "print {page|document|file}", "open print"], "Opening Print", &[Key("cmd+p")]),
    c("save", E, &["save", "save {file|document|work|changes}"], "Saving", &[Key("cmd+s")]),
    c("open_file", E, &["open file", "open document", "open a file", "open open dialog"], "Opening the file picker", &[Key("cmd+o")]),
    c("zoom_in", B, &["zoom in", "{make|get} {text|page|things|everything} {bigger|larger}", "{bigger|larger} text", "enlarge text", "increase zoom", "zoom bigger", "zoom more"], "Zooming in", &[Key("cmd+=")]).again(),
    c("zoom_out", B, &["zoom out", "{make|get} {text|page|things|everything} {smaller|tinier}", "smaller text", "shrink text", "decrease zoom", "zoom smaller", "zoom less"], "Zooming out", &[Key("cmd+-")]).again(),
    c("zoom_reset", B, &["{reset|actual|normal|default|original} {zoom|size}", "zoom reset", "zoom {normal|default|100}", "default zoom"], "Resetting the zoom", &[Key("cmd+0")]),
    // ---------------------------------------------------------------- page
    c("scroll_down", P, &["scroll", "scroll down", "scroll [page ]down", "{go|move|keep going|keep scrolling} down", "down", "scroll down page"], "Scrolling down", &[Scroll(0, -SCROLL)]).again(),
    c("scroll_up", P, &["scroll up", "scroll [page ]up", "{go|move|keep going|keep scrolling} up", "up", "scroll up page"], "Scrolling up", &[Scroll(0, SCROLL)]).again(),
    c("scroll_left", P, &["scroll left", "{go|move} left", "pan left"], "Scrolling left", &[Scroll(SCROLL, 0)]).again(),
    c("scroll_right", P, &["scroll right", "{go|move} right", "pan right"], "Scrolling right", &[Scroll(-SCROLL, 0)]).again(),
    c("scroll_top", P, &["{scroll|go|jump|back|take me} to [the ]top[ of page]", "top", "top of page", "to the top", "page top", "beginning of page", "start of page", "scroll to top page", "go to top page", "all the way up", "back to top"], "Going to the top", &[Key("cmd+up")]),
    c("scroll_bottom", P, &["{scroll|go|jump|take me} to [the ]bottom[ of page]", "bottom", "bottom of page", "to the bottom", "page bottom", "end of page", "scroll to bottom page", "go to bottom page", "all the way down", "{scroll|go|jump} to end"], "Going to the bottom", &[Key("cmd+down")]),
    c("page_down", P, &["page down", "down one page", "next screen", "scroll one page down"], "Page down", &[Key("pagedown")]).again(),
    c("page_up", P, &["page up", "up one page", "previous screen", "scroll one page up"], "Page up", &[Key("pageup")]).again(),
    // ---------------------------------------------------------------- editing
    c("copy", E, &["copy", "copy {that|selection|text|selected|selected text|highlighted}"], "Copying", &[Key("cmd+c")]),
    c("paste", E, &["paste", "paste {it|here|text|clipboard|that}", "paste in"], "Pasting", &[Key("cmd+v")]),
    c("paste_plain", E, &["paste [and ]match style", "paste as plain text", "paste plain text", "paste without formatting", "paste text only"], "Pasting as plain text", &[Key("cmd+alt+shift+v")]),
    c("cut", E, &["cut", "cut {that|selection|text|selected}"], "Cutting", &[Key("cmd+x")]),
    c("undo", E, &["undo", "undo {that|last|last action|it}", "go back one step"], "Undoing", &[Key("cmd+z")]).again(),
    c("redo", E, &["redo", "redo {that|last|it}"], "Redoing", &[Key("cmd+shift+z")]).again(),
    c("select_all", E, &["select all", "select everything", "highlight all", "highlight everything", "select all text"], "Selecting all", &[Key("cmd+a")]),
    c("enter", E, &["enter", "return", "press enter", "hit enter", "press return", "hit return", "new line", "newline", "next line"], "Pressing Return", &[Key("return")]),
    c("escape", E, &["escape", "press escape", "hit escape", "dismiss", "press esc"], "Pressing Escape", &[Key("escape")]),
    c("bold", E, &["bold", "make bold", "bold text", "toggle bold"], "Bold", &[Key("cmd+b")]),
    c("italic", E, &["italic", "italics", "make italic", "italic text", "toggle italic"], "Italic", &[Key("cmd+i")]),
    c("underline", E, &["underline", "make underline", "underline text", "toggle underline"], "Underline", &[Key("cmd+u")]),
    // ---------------------------------------------------------------- media and system
    c("play_pause", S, &["{play|pause|resume|unpause}", "{play|pause|resume|stop|unpause|continue|toggle|start} {music|song|track|audio|video|playback|media|podcast|sound|playing}", "play pause", "play or pause", "pause or play", "play pause music"], "Play / pause", &[M(Media::PlayPause)]),
    c("next_track", S, &["{next|skip} {track|song|music|one}", "skip", "skip ahead", "play next [song|track]", "go to next {song|track}", "forward track", "next media"], "Next track", &[M(Media::Next)]).again(),
    c("prev_track", S, &["{previous|prior|last} {track|song|music}", "play previous [song|track]", "go back [one ]{song|track}", "rewind track", "back track", "previous media"], "Previous track", &[M(Media::Previous)]),
    c("volume_up", S, &["volume up", "turn up [volume]", "louder", "raise volume", "increase volume", "turn volume up", "turn up the volume", "up volume", "bump volume", "more volume", "crank up", "make louder", "volume higher", "higher volume", "turn it up", "speak up"], "Volume up", &[M(Media::VolumeUp), M(Media::VolumeUp)]).again(),
    c("volume_down", S, &["volume down", "turn down [volume]", "quieter", "softer", "lower volume", "decrease volume", "turn volume down", "turn down the volume", "down volume", "less volume", "make quieter", "make softer", "reduce volume", "not so loud", "too loud", "volume lower", "lower the volume", "turn it down"], "Volume down", &[M(Media::VolumeDown), M(Media::VolumeDown)]).again(),
    c("mute", S, &["mute", "mute {sound|volume|audio|mac|computer|speakers}", "silence", "turn off sound", "sound off", "turn sound off"], "Muting", &[Sys("mute")]),
    c("unmute", S, &["unmute", "unmute {sound|volume|audio|mac|computer|speakers}", "turn on sound", "sound on", "turn sound on"], "Unmuting", &[Sys("unmute")]),
    c("toggle_mute", S, &["toggle mute", "mute toggle", "mute unmute", "mute or unmute"], "Toggling mute", &[M(Media::Mute)]),
    c("volume_max", S, &["{max|maximum|full} volume", "volume {max|maximum|full}", "volume to {max|maximum|full}", "volume all the way up", "turn volume all the way up"], "Volume to maximum", &[Volume(100)]),
    c("volume_half", S, &["half volume", "volume half", "volume to half", "volume at half", "medium volume", "volume medium"], "Volume to half", &[Volume(50)]),
    c("volume_zero", S, &["{zero|no|minimum|min} volume", "volume {zero|minimum|min|off}", "volume to zero"], "Volume to zero", &[Volume(0)]),
    c("brightness_up", S, &["brightness up", "brighter", "brighten", "{increase|raise|up} brightness", "turn up brightness", "more brightness", "make screen brighter", "screen brighter", "brighter screen", "brightness higher", "turn brightness up", "turn up the brightness"], "Brightness up", &[M(Media::BrightnessUp), M(Media::BrightnessUp)]).again(),
    c("brightness_down", S, &["brightness down", "dimmer", "dim", "darker", "{decrease|lower|reduce|down} brightness", "turn down brightness", "less brightness", "dim screen", "make screen dimmer", "screen dimmer", "screen darker", "darker screen", "brightness lower", "turn brightness down", "turn down the brightness"], "Brightness down", &[M(Media::BrightnessDown), M(Media::BrightnessDown)]).again(),
    c("screenshot", S, &["screenshot", "take screenshot", "capture screen", "screenshot screen", "take screenshot of screen", "grab screenshot", "screen capture", "snap screen", "take picture of screen", "take a screenshot of everything"], "Taking a screenshot", &[Key("cmd+shift+3")]),
    c("screenshot_area", S, &["screenshot {selection|area|region|part}", "take screenshot of {selection|area|region|part}", "{capture|select} {area|region}", "partial screenshot", "screenshot of part", "take partial screenshot", "crop screenshot"], "Choose an area to capture", &[Key("cmd+shift+4")]),
    c("screenshot_tools", S, &["screen recording", "record screen", "screenshot {options|toolbar|tools|menu}", "start screen recording", "screen record", "record my screen"], "Opening the screenshot toolbar", &[Key("cmd+shift+5")]),
    c("screenshot_clipboard", S, &["screenshot to clipboard", "copy screenshot", "screenshot clipboard", "take screenshot to clipboard", "screenshot and copy"], "Copying a screenshot to the clipboard", &[Key("ctrl+cmd+shift+3")]),
    c("dark_mode", S, &["dark mode", "{turn on|enable|use|switch to|go to|activate|start} dark mode", "turn dark mode on", "make {it|everything|screen|mac} dark", "dark theme", "switch to dark [theme]", "go dark"], "Dark mode", &[Sys("dark_mode")]),
    c("light_mode", S, &["light mode", "{turn on|enable|use|switch to|go to|activate|start} light mode", "turn light mode on", "{turn off|disable|exit|leave} dark mode", "turn dark mode off", "light theme", "switch to light [theme]", "make {it|everything|screen|mac} light"], "Light mode", &[Sys("light_mode")]),
    c("lock_screen", S, &["lock", "lock screen", "lock {mac|computer|laptop|macbook|screen|display}", "lock down", "lock my mac", "secure screen"], "Locking the screen", &[Key("ctrl+cmd+q")]).risky("This locks your Mac"),
    c("empty_trash", S, &["empty {trash|bin|trash can|recycle bin}", "clear {trash|bin}", "empty trash can", "take out trash"], "Emptying the Trash", &[App("Finder"), Key("cmd+shift+delete")]).risky("This empties the Trash"),
    c("finder_downloads", S, &["[open ]downloads [folder]", "show downloads", "go to downloads", "open downloads folder"], "Opening Downloads", &[App("Finder"), Key("cmd+alt+l")]),
    c("finder_documents", S, &["[open ]documents [folder]", "show documents", "go to documents", "open documents folder"], "Opening Documents", &[App("Finder"), Key("cmd+shift+o")]),
    c("finder_applications", S, &["[open ]applications folder", "show applications folder", "go to applications folder"], "Opening Applications", &[App("Finder"), Key("cmd+shift+a")]),
    c("finder_home", S, &["[open ]home folder", "show home folder", "go to home folder", "go home folder"], "Opening your home folder", &[App("Finder"), Key("cmd+shift+h")]),
    c("finder_window", S, &["new finder window", "open finder window", "open new finder window"], "Opening a Finder window", &[App("Finder"), Key("cmd+n")]),
];

/// Expand `{a|b}` and `[opt]` in a phrase into every plain phrase it stands for.
pub fn expand(s: &str) -> Vec<String> {
    let Some(pos) = s.find(['{', '[']) else { return vec![s.to_string()] };
    let open = s.as_bytes()[pos];
    let close_ch = if open == b'{' { b'}' } else { b']' };
    let mut depth = 0;
    let mut end = None;
    for (i, b) in s.bytes().enumerate().skip(pos) {
        if b == open {
            depth += 1;
        } else if b == close_ch {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let Some(end) = end else { return vec![s.to_string()] };
    let (prefix, inner, rest) = (&s[..pos], &s[pos + 1..end], &s[end + 1..]);
    let alts: Vec<&str> = if open == b'{' {
        inner.split('|').collect()
    } else {
        std::iter::once("").chain(inner.split('|')).collect()
    };
    let tails = expand(rest);
    let mut out = vec![];
    for a in alts {
        for x in expand(a) {
            for t in &tails {
                out.push(format!("{prefix}{x}{t}"));
            }
        }
    }
    out
}

/// The matching key for a phrase.
pub fn phrase_key(p: &str) -> String {
    key_of_toks(&strip_fillers(tokenize(p)))
}

pub struct Table {
    exact: HashMap<String, usize>,
    keys: Vec<(String, usize)>,
    /// Phrases claimed by two different commands (a bug; a test checks it is empty).
    pub conflicts: Vec<String>,
}

impl Table {
    fn build() -> Table {
        let mut exact: HashMap<String, usize> = HashMap::new();
        let mut keys = vec![];
        let mut conflicts = vec![];
        for (i, cmd) in COMMANDS.iter().enumerate() {
            for p in cmd.phrases {
                for e in expand(p) {
                    let k = phrase_key(&e);
                    if k.is_empty() {
                        continue;
                    }
                    match exact.get(&k) {
                        Some(&j) if j != i => conflicts.push(format!("\"{k}\" is in both {} and {}", COMMANDS[j].id, cmd.id)),
                        Some(_) => {}
                        None => {
                            exact.insert(k.clone(), i);
                            keys.push((k, i));
                        }
                    }
                }
            }
        }
        Table { exact, keys, conflicts }
    }

    pub fn exact(&self, key: &str) -> Option<&'static Cmd> {
        self.exact.get(key).map(|&i| &COMMANDS[i])
    }

    /// A close misspelling of a known phrase (same number of words).
    pub fn fuzzy(&self, key: &str) -> Option<&'static Cmd> {
        let n = key.chars().count();
        if n < 6 {
            return None;
        }
        let max = if n >= 14 { 2 } else { 1 };
        let words = key.split(' ').count();
        let joined = key.replace(' ', "");
        let mut best: Option<(usize, usize)> = None;
        for (k, i) in &self.keys {
            if k.chars().count().abs_diff(n) > max + 1 {
                continue;
            }
            let d = if k.split(' ').count() == words { lev(key, k, max) } else { None }.or_else(|| lev(&joined, &k.replace(' ', ""), max));
            if let Some(d) = d
                && best.is_none_or(|(_, bd)| d < bd)
            {
                best = Some((*i, d));
            }
        }
        best.map(|(i, _)| &COMMANDS[i])
    }

    pub fn phrase_count(&self) -> usize {
        self.keys.len()
    }
}

pub fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(Table::build)
}

/// Printable list for `marsmelo instant --list`.
pub fn listing() -> String {
    let mut out = String::new();
    let mut group = "";
    for cmd in COMMANDS {
        if cmd.group != group {
            group = cmd.group;
            out.push_str(&format!("\n{group}\n"));
        }
        let examples: Vec<String> = cmd.phrases.iter().take(1).flat_map(|p| expand(p)).take(3).collect();
        let keys: Vec<String> = cmd
            .steps
            .iter()
            .map(|s| match s {
                Step::Key(k) => (*k).to_string(),
                Step::Scroll(x, y) => format!("scroll {x},{y}"),
                Step::Media(m) => m.name().to_string(),
                Step::Sys(s) => (*s).to_string(),
                Step::App(a) => format!("open {a}"),
                Step::Volume(v) => format!("volume {v}%"),
            })
            .collect();
        out.push_str(&format!(
            "  {:<22} {:<46} {}{}\n",
            cmd.id,
            format!("\"{}\"", examples.join("\", \"")),
            keys.join(", "),
            if cmd.risk.is_some() { "  [asks first]" } else { "" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expansion() {
        let mut v = expand("{|go }back[ now]");
        v.sort();
        assert_eq!(v, ["back", "back now", "go back", "go back now"]);
    }

    #[test]
    fn no_phrase_belongs_to_two_commands() {
        assert!(table().conflicts.is_empty(), "{:#?}", table().conflicts);
    }

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<_> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len());
    }

    #[test]
    fn listing_mentions_everything() {
        let l = listing();
        for c in COMMANDS {
            assert!(l.contains(c.id), "{}", c.id);
        }
    }
}
