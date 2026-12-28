//! mm-ax: read and act on the desktop's accessibility tree: macOS Accessibility on a Mac,
//! UI Automation on Windows.
//!
//! The snapshot walks the front app's focused window, keeps the elements a
//! person could act on or read, numbers them, and keeps a handle to each so
//! the agent can say `press(12)` instead of guessing pixels.
//!
//! One shape for both systems. The numbering, the digest text and the Watch reader below are
//! shared code written against `Element` and its `attr_*` calls with macOS attribute names
//! ("AXRole", "AXTitle", "AXValue", "AXChildren" ...). The Mac backend (`mac.rs`) forwards
//! them to Accessibility; the Windows backend (`win.rs`) maps them onto UI Automation
//! properties and patterns, so a model sees the same kind of list on either system.

#[cfg(target_os = "macos")]
mod ffi;
#[cfg(target_os = "macos")]
pub mod fixed;
mod info;
#[cfg(any(target_os = "macos", test))]
mod menu;
#[cfg(target_os = "macos")]
mod mac;
mod uia_map;
#[cfg(windows)]
mod win;

/// Something that may well work a moment later: the app is still starting, or the item is still greyed out.
#[derive(Debug)]
pub struct NotYet {
    pub why: String,
    /// How long it is worth trying again.
    pub ms: u64,
}

impl std::fmt::Display for NotYet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

impl std::error::Error for NotYet {}

pub use info::{ElementInfo, app_name, focused_info, info_at, info_of};
#[cfg(target_os = "macos")]
pub use mac::{Element, focused_app, is_trusted, wake_web_tree};
#[cfg(target_os = "macos")]
pub use menu::{choose_menu, menu_list};
#[cfg(windows)]
pub use win::{Element, focused_app, is_trusted, wake_web_tree};

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("mm-ax supports macOS and Windows only");

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
}

/// One numbered element in a snapshot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: u32,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subrole: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub frame: Option<Rect>,
    pub actionable: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    pub depth: u16,
}

/// A numbered view of the front window.
#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub app: String,
    pub pid: i32,
    pub window: Option<String>,
    pub window_frame: Option<Rect>,
    pub nodes: Vec<Node>,
    pub took_ms: u64,
    pub visited: usize,
    /// An app made of web pages (Electron), not counting real browsers.
    pub web_app: bool,
    /// A web page with something in it was read.
    pub page: bool,
    #[serde(skip)]
    pub handles: Vec<Element>,
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot").field("app", &self.app).field("nodes", &self.nodes.len()).finish()
    }
}

const INTERACTIVE: &[&str] = &[
    "AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXComboBox",
    "AXTextField", "AXTextArea", "AXSearchField", "AXSecureTextField", "AXLink", "AXMenuItem",
    "AXMenuBarItem", "AXSlider", "AXIncrementor", "AXTab", "AXTabGroup", "AXDisclosureTriangle",
    "AXCell", "AXRow", "AXOutlineRow", "AXSwitch", "AXToggle", "AXColorWell", "AXDockItem",
    "AXSegmentedControl", "AXStepper", "AXDateField",
];
/// Is this role one the snapshot keeps as something a person can act on?
pub(crate) fn is_interactive_role(role: &str) -> bool {
    INTERACTIVE.contains(&role)
}

const TEXTY: &[&str] = &["AXStaticText", "AXHeading", "AXImage"];
const SKIP_CHILDREN: &[&str] = &["AXSecureTextField"];

#[derive(Clone, Debug)]
pub struct SnapshotOptions {
    pub max_nodes: usize,
    pub max_visit: usize,
    pub max_depth: u16,
    pub include_menu_bar: bool,
    pub include_text: bool,
    /// Ask for every property on its own, the slow way. Only for comparing the two.
    pub one_by_one: bool,
}

impl Default for SnapshotOptions {
    fn default() -> Self {
        SnapshotOptions { max_nodes: 400, max_visit: 6000, max_depth: 60, include_menu_bar: false, include_text: true, one_by_one: false }
    }
}

/// What decides whether an element is worth listing, and where to look next.
#[derive(Default)]
pub(crate) struct Basics {
    pub role: String,
    pub frame: Option<Rect>,
    pub children: Vec<Element>,
}

/// The rest, read only for elements that are listed.
#[derive(Default)]
pub(crate) struct Details {
    /// Title, else description, placeholder or help text.
    pub label: Option<String>,
    pub value: Option<String>,
    pub subrole: Option<String>,
    pub focused: bool,
    pub disabled: bool,
}

/// One question to the other app per property. Each is a round trip, about ten for one button.
pub(crate) fn basics_one_by_one(el: &Element) -> Basics {
    Basics { role: el.attr_string("AXRole").unwrap_or_default(), frame: el.frame(), children: el.attr_elements("AXChildren") }
}

pub(crate) fn details_one_by_one(el: &Element, secret: bool) -> Details {
    Details {
        label: ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp"].iter().find_map(|a| el.attr_string(a)),
        value: if secret { None } else { el.attr_string("AXValue") },
        subrole: el.attr_string("AXSubrole"),
        focused: el.attr_bool("AXFocused").unwrap_or(false),
        disabled: el.attr_bool("AXEnabled") == Some(false),
    }
}

/// Windows and tests: no batch call here, so one by one.
#[cfg(not(target_os = "macos"))]
impl Element {
    pub(crate) fn basics(&self) -> Basics {
        basics_one_by_one(self)
    }
    pub(crate) fn details(&self, secret: bool) -> Details {
        details_one_by_one(self, secret)
    }
}

/// Snapshot the focused window of app `pid` (or the focused app when None).
pub fn snapshot(pid: Option<i32>, opts: &SnapshotOptions) -> Result<Snapshot> {
    let start = Instant::now();
    let (pid, app) = match pid {
        Some(p) => (p, Element::application(p)),
        None => focused_app()?,
    };
    let web_app = wake_web_tree(&app);
    let app_name = app.attr_string("AXTitle").unwrap_or_else(|| format!("pid {pid}"));
    let window = app
        .attr_element("AXFocusedWindow")
        .or_else(|| app.attr_element("AXMainWindow"))
        .or_else(|| app.attr_elements("AXWindows").into_iter().next());
    let window_title = window.as_ref().and_then(|w| w.attr_string("AXTitle"));
    let window_frame = window.as_ref().and_then(|w| w.frame());

    let mut roots: Vec<Element> = Vec::new();
    if let Some(w) = window.clone() {
        roots.push(w);
    }
    if (opts.include_menu_bar || window.is_none())
        && let Some(mb) = app.attr_element("AXMenuBar") {
            roots.push(mb);
        }
    // Sheets and popovers can live outside the focused window.
    if let Some(focused) = app.attr_element("AXFocusedUIElement") {
        roots.push(focused);
    }

    let mut nodes = Vec::new();
    let mut handles = Vec::new();
    let mut visited = 0usize;
    let mut page = false;
    let mut seen_frames: Vec<(String, Rect, Option<String>)> = Vec::new();
    let mut queue: VecDeque<(Element, u16)> = roots.into_iter().map(|e| (e, 0)).collect();

    while let Some((el, depth)) = queue.pop_front() {
        visited += 1;
        if visited > opts.max_visit || nodes.len() >= opts.max_nodes {
            break;
        }
        let Basics { role, frame, children } = if opts.one_by_one { basics_one_by_one(&el) } else { el.basics() };
        page |= role == "AXWebArea" && !children.is_empty();
        let visible = match (frame, window_frame) {
            (Some(f), Some(wf)) => f.w > 1.0 && f.h > 1.0 && f.intersects(&wf),
            (Some(f), None) => f.w > 1.0 && f.h > 1.0,
            _ => false,
        };
        // Buttons and fields are listed whatever they offer: only ask the others what they can do.
        let actionable = visible
            && (is_interactive_role(&role) || el.actions().iter().any(|a| a == "AXPress" || a == "AXConfirm" || a == "AXPick"));
        let is_text = visible && opts.include_text && TEXTY.contains(&role.as_str());

        if actionable || is_text {
            let secret = role == "AXSecureTextField";
            let d = if opts.one_by_one { details_one_by_one(&el, secret) } else { el.details(secret) };
            let label = d.label.or_else(|| el.attr_element("AXTitleUIElement").and_then(|t| t.attr_string("AXValue")));
            let value = d.value.map(|v| truncate(&v, 160));
            let keep = actionable || label.is_some() || value.is_some();
            let dup = frame.is_some_and(|f| {
                seen_frames.iter().any(|(r, sf, l)| r == &role && *sf == f && *l == label)
            });
            if keep && !dup {
                if let Some(f) = frame {
                    seen_frames.push((role.clone(), f, label.clone()));
                }
                let id = nodes.len() as u32 + 1;
                nodes.push(Node {
                    id,
                    subrole: d.subrole,
                    label: label.map(|l| truncate(&l, 120)),
                    value,
                    frame,
                    actionable,
                    focused: d.focused,
                    disabled: d.disabled,
                    depth,
                    role: role.clone(),
                });
                handles.push(el.clone());
            }
        }
        if depth < opts.max_depth && !SKIP_CHILDREN.contains(&role.as_str()) {
            for child in children {
                queue.push_back((child, depth + 1));
            }
        }
    }

    Ok(Snapshot {
        app: app_name,
        pid,
        window: window_title,
        window_frame,
        nodes,
        took_ms: start.elapsed().as_millis() as u64,
        visited,
        web_app,
        page,
        handles,
    })
}

fn truncate(s: &str, n: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

fn short_role(role: &str) -> &str {
    role.strip_prefix("AX").unwrap_or(role)
}

impl Snapshot {
    /// Compact text for a model: one line per element.
    pub fn to_prompt(&self) -> String {
        let mut out = format!(
            "App: {} | Window: {}\n",
            self.app,
            self.window.as_deref().unwrap_or("(none)")
        );
        for n in &self.nodes {
            let mut line = format!("[{}] {}", n.id, short_role(&n.role));
            if let Some(l) = &n.label {
                line.push_str(&format!(" \"{l}\""));
            }
            if let Some(v) = &n.value
                && n.label.as_deref() != Some(v.as_str()) {
                    line.push_str(&format!(" = \"{v}\""));
                }
            if n.focused {
                line.push_str(" (focused)");
            }
            if n.disabled {
                line.push_str(" (disabled)");
            }
            if !n.actionable {
                line.push_str(" (text)");
            }
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    pub fn node(&self, id: u32) -> Option<(&Node, &Element)> {
        let i = (id as usize).checked_sub(1)?;
        Some((self.nodes.get(i)?, self.handles.get(i)?))
    }

    /// Find an element by label, case-insensitive (exact first, then contains).
    pub fn find(&self, query: &str) -> Option<&Node> {
        let q = query.to_lowercase();
        let label = |n: &&Node| n.label.as_deref().unwrap_or("").to_lowercase();
        self.nodes
            .iter()
            .filter(|n| n.actionable)
            .find(|n| label(n) == q)
            .or_else(|| self.nodes.iter().filter(|n| n.actionable).find(|n| label(n).contains(&q)))
    }
}

/// Press an element: AXPress, then AXConfirm/AXPick. Returns false when the
/// element has none of them (the caller can fall back to a real click).
pub fn press(el: &Element) -> Result<bool> {
    let actions = el.actions();
    for a in ["AXPress", "AXConfirm", "AXPick", "AXOpen"] {
        if actions.iter().any(|x| x == a) {
            el.perform(a)?;
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn focus(el: &Element) -> Result<()> {
    el.set_bool("AXFocused", true)
}

/// Replace a text field's value directly. Returns false when the field does
/// not allow it (the caller can click and type instead).
pub fn set_value(el: &Element, text: &str) -> Result<bool> {
    if !el.is_settable("AXValue") {
        return Ok(false);
    }
    let _ = focus(el);
    el.set_string("AXValue", text)?;
    Ok(true)
}

pub fn raise_window(el: &Element) -> Result<()> {
    el.perform("AXRaise")
}

/// Run one named action if the element offers it. False when it does not.
fn perform_if_offered(el: &Element, action: &str) -> Result<bool> {
    if !el.actions().iter().any(|a| a == action) {
        return Ok(false);
    }
    el.perform(action)?;
    Ok(true)
}

/// Step a slider, stepper or similar up. False when the element cannot.
pub fn increment(el: &Element) -> Result<bool> {
    perform_if_offered(el, "AXIncrement")
}

pub fn decrement(el: &Element) -> Result<bool> {
    perform_if_offered(el, "AXDecrement")
}

/// Open an element's context or pop-up menu.
pub fn show_menu(el: &Element) -> Result<bool> {
    perform_if_offered(el, "AXShowMenu")
}

/// Scroll an element into view inside its scroll area.
pub fn scroll_to_visible(el: &Element) -> Result<bool> {
    perform_if_offered(el, "AXScrollToVisible")
}

/// The element that has keyboard focus inside an app.
pub fn focused_element(pid: i32) -> Option<Element> {
    Element::application(pid).attr_element("AXFocusedUIElement")
}

/// A text field's value, selection (UTF-16 location, length) and whether
/// its value can be set. Used to verify edits really happened.
pub fn text_state(el: &Element) -> (Option<String>, Option<(usize, usize)>) {
    (el.attr_string("AXValue"), el.attr_range("AXSelectedTextRange"))
}

/// Names of running apps' windows are not needed; this lists the app at a point.
pub fn element_at(x: f64, y: f64) -> Option<(String, Option<String>)> {
    let sys = Element::system_wide();
    let el = sys.element_at(x, y)?;
    let label = el
        .attr_string("AXTitle")
        .filter(|s| !s.is_empty())
        .or_else(|| el.attr_string("AXDescription").filter(|s| !s.is_empty()))
        .or_else(|| el.attr_string("AXHelp").filter(|s| !s.is_empty()));
    Some((el.attr_string("AXRole").unwrap_or_default(), label))
}

// ---------------------------------------------------------------- reading text (Watch)

/// What a read of one app window found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRead {
    /// The visible text, one line per element, in reading order.
    Text { window: Option<String>, text: String },
    /// There is no window to read (the app has none open, or it is hidden).
    NoWindow,
    /// The matching window is minimised to the Dock.
    Minimised,
}

const READ_ROLES: &[&str] = &[
    "AXStaticText", "AXTextField", "AXTextArea", "AXHeading", "AXLink", "AXButton", "AXCheckBox",
    "AXRadioButton", "AXCell", "AXMenuItem", "AXProgressIndicator", "AXLevelIndicator", "AXSlider",
    "AXValueIndicator", "AXBusyIndicator", "AXDisclosureTriangle", "AXPopUpButton", "AXTab",
];
const READ_MAX_CHARS: usize = 40_000;

/// Percentage a progress element shows, from its raw value and range (0..1 or 0..100 or any min..max).
pub fn progress_percent(value: f64, min: f64, max: f64) -> f64 {
    let span = max - min;
    if span.abs() < f64::EPSILON { return value; }
    ((value - min) / span * 100.0 * 10.0).round() / 10.0
}

/// Read the visible text of one window of app `pid`, for Watch. The window is the first whose
/// title contains `title` (case-insensitive) when given, else the main or focused one.
/// Password fields are skipped. Nothing is kept: the caller owns the returned string.
pub fn window_text(pid: i32, title: Option<&str>) -> Result<WindowRead> {
    if !is_trusted(false) {
        bail!("Accessibility permission is off for Marsmelo");
    }
    let app = Element::application(pid);
    wake_web_tree(&app);
    let windows = app.attr_elements("AXWindows");
    let want = title.map(|t| t.to_lowercase()).filter(|t| !t.is_empty());
    let pick = |w: &Element| -> bool {
        match &want {
            Some(t) => w.attr_string("AXTitle").is_some_and(|x| x.to_lowercase().contains(t)),
            None => true,
        }
    };
    let window = if want.is_some() {
        windows.iter().find(|w| pick(w)).cloned()
    } else {
        app.attr_element("AXMainWindow")
            .or_else(|| app.attr_element("AXFocusedWindow"))
            .filter(|w| w.attr_bool("AXMinimized") != Some(true))
            .or_else(|| windows.iter().find(|w| w.attr_bool("AXMinimized") != Some(true)).cloned())
            .or_else(|| windows.first().cloned())
    };
    let Some(window) = window else { return Ok(WindowRead::NoWindow) };
    if window.attr_bool("AXMinimized") == Some(true) {
        return Ok(WindowRead::Minimised);
    }
    let name = window.attr_string("AXTitle");
    let mut lines: Vec<String> = Vec::new();
    let mut total = 0usize;
    let mut queue: VecDeque<(Element, u16)> = VecDeque::from([(window, 0u16)]);
    let mut visited = 0usize;
    while let Some((el, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 5000 || total > READ_MAX_CHARS {
            break;
        }
        let role = el.attr_string("AXRole").unwrap_or_default();
        if role == "AXSecureTextField" {
            continue;
        }
        if READ_ROLES.contains(&role.as_str()) {
            let line = if role == "AXProgressIndicator" || role == "AXLevelIndicator" || role == "AXSlider" {
                let label = el.attr_string("AXTitle").or_else(|| el.attr_string("AXDescription")).unwrap_or_default();
                let val = el.attr_f64("AXValue");
                match val {
                    Some(v) => {
                        let max = el.attr_f64("AXMaxValue").unwrap_or(if v <= 1.0 { 1.0 } else { 100.0 });
                        let min = el.attr_f64("AXMinValue").unwrap_or(0.0);
                        let p = progress_percent(v, min, max);
                        Some(format!("{label} {p}%").trim().to_string())
                    }
                    None => (!label.is_empty()).then_some(label),
                }
            } else {
                el.attr_string("AXValue").or_else(|| el.attr_string("AXTitle")).or_else(|| el.attr_string("AXDescription"))
            };
            if let Some(l) = line {
                let l = l.replace('\n', " ").trim().to_string();
                if !l.is_empty() && lines.last() != Some(&l) {
                    total += l.len() + 1;
                    lines.push(l);
                }
            }
        }
        if depth < 40 {
            for child in el.attr_elements("AXChildren") {
                queue.push_back((child, depth + 1));
            }
        }
    }
    Ok(WindowRead::Text { window: name, text: lines.join("\n") })
}

#[cfg(test)]
mod read_tests {
    use super::progress_percent;

    #[test]
    fn progress_is_a_percentage_of_its_range() {
        assert_eq!(progress_percent(0.37, 0.0, 1.0), 37.0);
        assert_eq!(progress_percent(50.0, 0.0, 100.0), 50.0);
        assert_eq!(progress_percent(5.0, 0.0, 10.0), 50.0);
        assert_eq!(progress_percent(7.0, 7.0, 7.0), 7.0);
    }
}
