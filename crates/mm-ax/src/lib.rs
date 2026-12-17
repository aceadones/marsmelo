//! mm-ax: read and act on the macOS Accessibility tree.
//!
//! The snapshot walks the front app's focused window, keeps the elements a
//! person could act on or read, numbers them, and keeps a handle to each so
//! the agent can say `press(12)` instead of guessing pixels.

mod ffi;
mod info;

pub use info::{ElementInfo, app_name, focused_info, info_at, info_of};

use anyhow::{Result, anyhow, bail};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFGetTypeID, CFRelease, CFRetain, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use ffi::*;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::time::Instant;

/// Whether this process may use Accessibility. With `prompt`, macOS shows its
/// own "allow" dialog the first time.
pub fn is_trusted(prompt: bool) -> bool {
    unsafe {
        if !prompt {
            return AXIsProcessTrusted();
        }
        let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
        let dict = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
        AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef() as _)
    }
}

/// An owned reference to one accessibility element.
pub struct Element(AXUIElementRef);

unsafe impl Send for Element {}
unsafe impl Sync for Element {}

impl Clone for Element {
    fn clone(&self) -> Self {
        unsafe { CFRetain(self.0) };
        Element(self.0)
    }
}

impl Drop for Element {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn cfstr(s: &str) -> CFString {
    CFString::new(s)
}

impl Element {
    /// Takes ownership of a +1 reference.
    unsafe fn from_create(r: AXUIElementRef) -> Option<Element> {
        if r.is_null() { None } else { Some(Element(r)) }
    }

    pub fn system_wide() -> Element {
        unsafe { Element(AXUIElementCreateSystemWide()) }
    }

    pub fn application(pid: i32) -> Element {
        let e = unsafe { Element(AXUIElementCreateApplication(pid)) };
        unsafe { AXUIElementSetMessagingTimeout(e.0, 1.0) };
        e
    }

    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        let err = unsafe { AXUIElementGetPid(self.0, &mut pid) };
        (err == kAXErrorSuccess).then_some(pid)
    }

    /// Raw attribute value, retained.
    pub fn attr(&self, name: &str) -> Option<CFType> {
        let mut v: CFTypeRef = std::ptr::null();
        let key = cfstr(name);
        let err = unsafe { AXUIElementCopyAttributeValue(self.0, key.as_concrete_TypeRef(), &mut v) };
        if err != kAXErrorSuccess || v.is_null() {
            return None;
        }
        Some(unsafe { CFType::wrap_under_create_rule(v) })
    }

    pub fn attr_string(&self, name: &str) -> Option<String> {
        self.attr(name).and_then(|v| cf_to_string(&v))
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        self.attr(name).and_then(|v| v.downcast::<CFBoolean>().map(bool::from))
    }

    pub fn attr_element(&self, name: &str) -> Option<Element> {
        let v = self.attr(name)?;
        if v.type_of() != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        let r = v.as_CFTypeRef();
        unsafe { CFRetain(r) };
        Some(Element(r))
    }

    pub fn attr_elements(&self, name: &str) -> Vec<Element> {
        let Some(v) = self.attr(name) else { return vec![] };
        cf_elements(&v)
    }

    pub fn frame(&self) -> Option<Rect> {
        let pos = self.attr("AXPosition")?;
        let size = self.attr("AXSize")?;
        let mut p = CGPoint::default();
        let mut s = CGSize::default();
        unsafe {
            if !AXValueGetValue(pos.as_CFTypeRef(), kAXValueCGPointType, &mut p as *mut _ as *mut c_void) {
                return None;
            }
            if !AXValueGetValue(size.as_CFTypeRef(), kAXValueCGSizeType, &mut s as *mut _ as *mut c_void) {
                return None;
            }
        }
        Some(Rect { x: p.x, y: p.y, w: s.width, h: s.height })
    }

    /// A CFRange attribute such as AXSelectedTextRange, as (location, length) in UTF-16 units.
    pub fn attr_range(&self, name: &str) -> Option<(usize, usize)> {
        let v = self.attr(name)?;
        let mut r = CFRangeRaw::default();
        let ok = unsafe { AXValueGetValue(v.as_CFTypeRef(), kAXValueCFRangeType, &mut r as *mut _ as *mut c_void) };
        (ok && r.location >= 0 && r.length >= 0).then_some((r.location as usize, r.length as usize))
    }

    pub fn set_range(&self, attr: &str, location: usize, length: usize) -> Result<()> {
        let r = CFRangeRaw { location: location as isize, length: length as isize };
        let v = unsafe { AXValueCreate(kAXValueCFRangeType, &r as *const _ as *const c_void) };
        if v.is_null() {
            bail!("could not build a range");
        }
        let v: CFType = unsafe { CFType::wrap_under_create_rule(v) };
        let k = cfstr(attr);
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn actions(&self) -> Vec<String> {
        let mut arr: CFArrayRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyActionNames(self.0, &mut arr) };
        if err != kAXErrorSuccess || arr.is_null() {
            return vec![];
        }
        let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(arr) };
        arr.iter().filter_map(|v| cf_to_string(&v)).collect()
    }

    pub fn perform(&self, action: &str) -> Result<()> {
        let a = cfstr(action);
        let err = unsafe { AXUIElementPerformAction(self.0, a.as_concrete_TypeRef()) };
        ax_result(err, action)
    }

    pub fn set_string(&self, attr: &str, value: &str) -> Result<()> {
        let k = cfstr(attr);
        let v = cfstr(value);
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn set_bool(&self, attr: &str, value: bool) -> Result<()> {
        let k = cfstr(attr);
        let v = if value { CFBoolean::true_value() } else { CFBoolean::false_value() };
        let err = unsafe { AXUIElementSetAttributeValue(self.0, k.as_concrete_TypeRef(), v.as_CFTypeRef()) };
        ax_result(err, attr)
    }

    pub fn is_settable(&self, attr: &str) -> bool {
        let k = cfstr(attr);
        let mut s: u8 = 0;
        let err = unsafe { AXUIElementIsAttributeSettable(self.0, k.as_concrete_TypeRef(), &mut s) };
        err == kAXErrorSuccess && s != 0
    }

    pub fn element_at(&self, x: f64, y: f64) -> Option<Element> {
        let mut out: AXUIElementRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyElementAtPosition(self.0, x as f32, y as f32, &mut out) };
        if err != kAXErrorSuccess { None } else { unsafe { Element::from_create(out) } }
    }
}

#[allow(non_upper_case_globals)]
fn ax_result(err: AXError, what: &str) -> Result<()> {
    match err {
        kAXErrorSuccess => Ok(()),
        kAXErrorAPIDisabled => bail!("Accessibility permission is off for Marsmelo"),
        e => Err(anyhow!("accessibility call {what} failed ({e})")),
    }
}

fn cf_to_string(v: &CFType) -> Option<String> {
    if let Some(s) = v.downcast::<CFString>() {
        let s = s.to_string();
        return if s.is_empty() { None } else { Some(s) };
    }
    if let Some(n) = v.downcast::<CFNumber>() {
        return n.to_f64().map(|f| if f.fract() == 0.0 { format!("{}", f as i64) } else { format!("{f}") });
    }
    if let Some(b) = v.downcast::<CFBoolean>() {
        return Some(bool::from(b).to_string());
    }
    None
}

fn cf_elements(v: &CFType) -> Vec<Element> {
    let r = v.as_CFTypeRef();
    if unsafe { CFGetTypeID(r) } != CFArray::<CFType>::type_id() {
        return vec![];
    }
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(r as CFArrayRef) };
    let ax_id = unsafe { AXUIElementGetTypeID() };
    arr.iter()
        .filter(|e| e.type_of() == ax_id)
        .map(|e| {
            let r = e.as_CFTypeRef();
            unsafe { CFRetain(r) };
            Element(r)
        })
        .collect()
}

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
const TEXTY: &[&str] = &["AXStaticText", "AXHeading", "AXImage"];
const SKIP_CHILDREN: &[&str] = &["AXSecureTextField"];

#[derive(Clone, Debug)]
pub struct SnapshotOptions {
    pub max_nodes: usize,
    pub max_visit: usize,
    pub max_depth: u16,
    pub include_menu_bar: bool,
    pub include_text: bool,
}

impl Default for SnapshotOptions {
    fn default() -> Self {
        SnapshotOptions { max_nodes: 400, max_visit: 6000, max_depth: 60, include_menu_bar: false, include_text: true }
    }
}

/// The app that has keyboard focus, as (pid, app element).
pub fn focused_app() -> Result<(i32, Element)> {
    if !is_trusted(false) {
        bail!("Accessibility permission is off for Marsmelo");
    }
    let sys = Element::system_wide();
    let app = sys.attr_element("AXFocusedApplication").ok_or_else(|| anyhow!("no focused app"))?;
    let pid = app.pid().ok_or_else(|| anyhow!("focused app has no pid"))?;
    Ok((pid, Element::application(pid)))
}

/// Chromium and Electron apps only build their tree when asked.
pub fn wake_web_tree(app: &Element) {
    let _ = app.set_bool("AXManualAccessibility", true);
    let _ = app.set_bool("AXEnhancedUserInterface", true);
}

/// Snapshot the focused window of app `pid` (or the focused app when None).
pub fn snapshot(pid: Option<i32>, opts: &SnapshotOptions) -> Result<Snapshot> {
    let start = Instant::now();
    let (pid, app) = match pid {
        Some(p) => (p, Element::application(p)),
        None => focused_app()?,
    };
    wake_web_tree(&app);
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
    let mut seen_frames: Vec<(String, Rect, Option<String>)> = Vec::new();
    let mut queue: VecDeque<(Element, u16)> = roots.into_iter().map(|e| (e, 0)).collect();

    while let Some((el, depth)) = queue.pop_front() {
        visited += 1;
        if visited > opts.max_visit || nodes.len() >= opts.max_nodes {
            break;
        }
        let role = el.attr_string("AXRole").unwrap_or_default();
        let frame = el.frame();
        let visible = match (frame, window_frame) {
            (Some(f), Some(wf)) => f.w > 1.0 && f.h > 1.0 && f.intersects(&wf),
            (Some(f), None) => f.w > 1.0 && f.h > 1.0,
            _ => false,
        };
        let actions = if visible { el.actions() } else { vec![] };
        let actionable = visible
            && (INTERACTIVE.contains(&role.as_str())
                || actions.iter().any(|a| a == "AXPress" || a == "AXConfirm" || a == "AXPick"));
        let is_text = visible && opts.include_text && TEXTY.contains(&role.as_str());

        if actionable || is_text {
            let label = el
                .attr_string("AXTitle")
                .or_else(|| el.attr_string("AXDescription"))
                .or_else(|| el.attr_string("AXPlaceholderValue"))
                .or_else(|| el.attr_string("AXHelp"))
                .or_else(|| el.attr_element("AXTitleUIElement").and_then(|t| t.attr_string("AXValue")));
            let value = if role == "AXSecureTextField" {
                None
            } else {
                el.attr_string("AXValue").map(|v| truncate(&v, 160))
            };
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
                    subrole: el.attr_string("AXSubrole"),
                    label: label.map(|l| truncate(&l, 120)),
                    value,
                    frame,
                    actionable,
                    focused: el.attr_bool("AXFocused").unwrap_or(false),
                    disabled: el.attr_bool("AXEnabled") == Some(false),
                    depth,
                    role: role.clone(),
                });
                handles.push(el.clone());
            }
        }
        if depth < opts.max_depth && !SKIP_CHILDREN.contains(&role.as_str()) {
            for child in el.attr_elements("AXChildren") {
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

#[allow(dead_code)]
fn _assert_types(_: CFStringRef) {}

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
                let val = el.attr("AXValue").and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64());
                match val {
                    Some(v) => {
                        let max = el.attr("AXMaxValue").and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64()).unwrap_or(if v <= 1.0 { 1.0 } else { 100.0 });
                        let min = el.attr("AXMinValue").and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64()).unwrap_or(0.0);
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
