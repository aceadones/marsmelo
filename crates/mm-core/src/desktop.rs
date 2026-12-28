//! The desktop the agent acts on. `MacDesktop` is the real Mac
//! (Accessibility + synthetic input). `PracticeDesktop` is a pretend screen
//! for demos, tests and running before permissions are granted.

use anyhow::{Result, anyhow, bail};
use crate::Mode;
use crate::background::{self, KeyInput, TextField};
use crate::target::{OPEN_WAIT, Opened, Probe, WorkTarget, opened_state};
use mm_ax::Rect;
use mm_input::{Button, MouseSpeed};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize)]
pub struct ViewNode {
    pub id: u32,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub frame: Option<Rect>,
    pub actionable: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

/// A screenshot and where it sits on the screen.
#[derive(Clone, Debug)]
pub struct Capture {
    /// JPEG as a `data:image/jpeg;base64,...` URL.
    pub data_url: String,
    /// The screen rectangle (points) the picture covers.
    pub rect: Rect,
    /// Pixel size of the picture.
    pub px: (u32, u32),
    /// Marsmelo's own overlay windows are known to be absent from the picture.
    pub overlay_excluded: bool,
}

/// What the agent sees: compact text plus element frames.
#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub app: String,
    pub window: Option<String>,
    pub text: String,
    pub nodes: Vec<ViewNode>,
    pub took_ms: u64,
}

impl View {
    pub fn node(&self, id: u32) -> Option<&ViewNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The element a spoken name points at ("liked" -> the "Liked Songs" row), found with no
    /// model: exact name, then a name that starts with the words, then one that contains them
    /// all. Pressable elements win; a plain label with a frame can still be clicked.
    pub fn find_label(&self, target: &str) -> Option<LabelHit> {
        let want = words_of(target);
        if want.is_empty() {
            return None;
        }
        let mut best: Option<(i32, usize, LabelHit)> = None;
        for n in &self.nodes {
            if n.disabled {
                continue;
            }
            let Some(label) = n.label.as_deref().filter(|l| !l.trim().is_empty()) else { continue };
            let have = words_of(label);
            let score = if have == want {
                100
            } else if have.len() > want.len() && have[..want.len()] == want[..] {
                80
            } else if want.iter().all(|w| have.contains(w)) && have.len() <= want.len() + 4 {
                60
            } else {
                continue;
            };
            let (score, hit) = if n.actionable {
                let at = n.frame.filter(|f| f.w > 0.0 && f.h > 0.0).map(|f| f.center());
                (score, LabelHit::Press { id: n.id, label: label.to_string(), at })
            } else if let Some(f) = n.frame.filter(|f| f.w > 0.0 && f.h > 0.0) {
                (score - 15, LabelHit::Click { x: f.x + f.w / 2.0, y: f.y + f.h / 2.0, label: label.to_string() })
            } else {
                continue;
            };
            // Higher score first; on a tie the shorter name (closer to what was said).
            if best.as_ref().is_none_or(|(s, len, _)| score > *s || (score == *s && have.len() < *len)) {
                best = Some((score, have.len(), hit));
            }
        }
        best.filter(|(s, _, _)| *s >= 45).map(|(_, _, h)| h)
    }

    /// The one text field with this name, else the one that contains all its words. Two that fit equally
    /// well (a "City" for the bill and one for the parcel) are not guessed between.
    pub fn find_field(&self, name: &str) -> Option<u32> {
        let want = words_of(name);
        let named = |ok: &dyn Fn(&[String]) -> bool| -> Vec<u32> {
            self.nodes.iter().filter(|n| is_field(n) && !n.disabled && n.label.as_deref().is_some_and(|l| ok(&words_of(l)))).map(|n| n.id).collect()
        };
        if want.is_empty() {
            return None;
        }
        let exact = named(&|have| *have == want);
        match (if exact.is_empty() { named(&|have| want.iter().all(|w| have.contains(w))) } else { exact })[..] {
            [id] => Some(id),
            _ => None,
        }
    }

    /// Where typing should go when nothing was named: the field that already has the cursor, else the one
    /// box this window is for (a chat's prompt, a note's page, a search page's box). None when it is not clear.
    /// `prose`: more than a few words, which never belong in a search or address box.
    pub fn main_field(&self, prose: bool) -> Option<u32> {
        let usable = |n: &&ViewNode| is_field(n) && !n.disabled && n.role != "AXSecureTextField";
        if let Some(n) = self.nodes.iter().filter(usable).find(|n| n.focused) {
            return Some(n.id);
        }
        const WRITING: &[&str] = &["prompt", "message", "ask", "reply", "write", "compose", "type", "body", "note", "chat", "comment", "post", "caption", "editor", "document", "text", "describe"];
        const ELSEWHERE: &[&str] = &["search", "find", "filter", "address", "url", "location", "zoom", "page"];
        let score = |n: &ViewNode| -> f64 {
            let words = words_of(n.label.as_deref().unwrap_or(""));
            let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
            let area = n.frame.map(|f| f.w.max(0.0) * f.h.max(0.0)).unwrap_or(0.0);
            let mut s = (area / 40_000.0).min(4.0);
            if n.role == "AXTextArea" { s += 3.0; }
            if has(WRITING) { s += 4.0; }
            if n.role == "AXSearchField" || has(ELSEWHERE) { s -= 5.0; }
            s
        };
        let mut all: Vec<(f64, u32)> = self.nodes.iter().filter(usable).map(|n| (score(n), n.id)).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        match all[..] {
            [] => None,
            [(s, _), ..] if prose && s < 0.0 => None,
            [(_, id)] => Some(id),
            // Two boxes that fit about as well: not guessed between.
            [(a, id), (b, _), ..] => (a >= b + 1.0).then_some(id),
        }
    }

    /// Where text meant for `id` belongs. Models often pick the words next to a box instead of the
    /// box: use the one field with that name, or the field those words sit in. Words that belong to
    /// no field cannot be typed into, and saying so beats typing into nothing.
    pub fn text_target(&self, id: u32) -> Result<u32, String> {
        let Some(n) = self.node(id).filter(|n| ["AXStaticText", "AXHeading", "AXImage"].contains(&n.role.as_str())) else {
            return Ok(id);
        };
        let name = |n: &ViewNode| words_of(n.label.as_deref().filter(|l| !l.trim().is_empty()).or(n.value.as_deref()).unwrap_or(""));
        let want = name(n);
        let fields = || self.nodes.iter().filter(|f| is_field(f));
        let mut same = fields().filter(|f| !want.is_empty() && f.label.as_deref().is_some_and(|l| words_of(l) == want));
        if let (Some(f), None) = (same.next(), same.next()) {
            return Ok(f.id);
        }
        let around = n.frame.map(|f| f.center()).and_then(|(x, y)| {
            fields()
                .filter_map(|f| f.frame.map(|r| (r, f.id)))
                .filter(|(r, _)| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
                .min_by(|a, b| (a.0.w * a.0.h).total_cmp(&(b.0.w * b.0.h)))
        });
        around.map(|(_, f)| f).ok_or_else(|| {
            format!("[{id}] is only text on the screen, not a box to type in, so nothing was typed. Use the id of the field itself, or click where the text should go and use type_text.")
        })
    }
}

/// Where [`View::find_label`] landed.
#[derive(Clone, Debug, PartialEq)]
pub enum LabelHit {
    /// `at` is its centre: where to click when the element turns out to have no press action.
    Press { id: u32, label: String, at: Option<(f64, f64)> },
    Click { x: f64, y: f64, label: String },
}

impl LabelHit {
    pub fn label(&self) -> &str {
        match self {
            LabelHit::Press { label, .. } | LabelHit::Click { label, .. } => label,
        }
    }

    /// The countdown was decided on the words that were asked for. When those land on a control that
    /// says more ("all" on "Delete all"), nobody has been asked about that yet.
    pub fn asks_more_than(&self, asked: &str) -> bool {
        let risky = |l: &str| crate::tools::risk("press", &serde_json::Value::Null, Some(l)).is_some();
        risky(self.label()) && !risky(asked)
    }
}

/// What is known about the menus of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Menus {
    /// There are none to tell a model about.
    None,
    Reading,
    /// One menu per line: "File: New (Playlist, Folder), Close".
    Known(String),
}

fn is_field(n: &ViewNode) -> bool {
    ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField", "AXSecureTextField"].contains(&n.role.as_str())
}

/// Can the element with the keyboard cursor take text? `None`: it could not be told.
pub fn takes_text(i: &mm_ax::ElementInfo) -> bool {
    ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField", "AXSecureTextField", "AXWebArea"].contains(&i.role.as_str())
        || i.role_description.as_deref().is_some_and(|d| d.contains("text"))
}

/// Make sure typing lands somewhere: when nothing that takes text has the cursor, put it in the window's
/// main text box. True: the cursor is in a text box now (or already was). Never moves it out of one.
pub fn ready_to_type(d: &dyn Desktop, text: &str) -> bool {
    if !d.can_inspect() {
        return true;
    }
    let now = d.focused_info();
    // A web page as a whole has the cursor when no box in it does, but also in editors that draw their own
    // page (Google Docs): look for a better place, and stay when there is none.
    let page = now.as_ref().is_some_and(|i| i.role == "AXWebArea");
    if !page && now.is_some_and(|i| takes_text(&i)) {
        return true;
    }
    // Apps and web pages move the cursor a moment after they are asked to.
    let landed = |wait_ms: u64| {
        let end = Instant::now() + Duration::from_millis(wait_ms);
        loop {
            std::thread::sleep(Duration::from_millis(30));
            if d.focused_info().is_some_and(|i| i.role != "AXWebArea" && takes_text(&i)) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
        }
    };
    let prose = text.contains('\n') || text.split_whitespace().count() > 12;
    let Ok(view) = d.snapshot() else { return page };
    let Some(n) = view.main_field(prose).and_then(|id| view.node(id)) else { return page };
    if n.focused {
        return true;
    }
    if d.focus(n.id).is_ok() && landed(150) {
        return true;
    }
    // Many web boxes only take the cursor from a click.
    let Some((x, y)) = n.frame.map(|f| f.center()) else { return page };
    if d.click(x, y, Button::Left, 1).is_err() {
        return page;
    }
    landed(300) || page
}

/// Look for the field called `name` on a fresh screen, waiting up to `wait_ms` for it to appear.
pub fn find_field_live(d: &dyn Desktop, name: &str, wait_ms: u64, stopped: &dyn Fn() -> bool) -> Option<(View, u32)> {
    let end = Instant::now() + Duration::from_millis(wait_ms);
    loop {
        if let Ok(view) = d.snapshot()
            && let Some(id) = view.find_field(name)
        {
            return Some((view, id));
        }
        if Instant::now() >= end || stopped() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn words_of(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Find `label` on the front window and press it, waiting up to `wait_ms` for it to appear
/// (an app that was just opened is still drawing).
pub fn press_label(d: &dyn Desktop, label: &str, wait_ms: u64) -> Result<String> {
    match find_label_live(d, label, wait_ms) {
        Some(hit) if hit.asks_more_than(label) => {
            bail!("\"{label}\" is only part of \"{}\" here: use the full name, so the person is asked first", hit.label())
        }
        Some(LabelHit::Press { id, label, at }) => {
            // `false` means the element has no press action, so nothing happened yet.
            if !d.press(id)? {
                let Some((x, y)) = at else { bail!("\"{label}\" cannot be pressed and has no position to click") };
                d.click(x, y, Button::Left, 1)?;
            }
            Ok(label)
        }
        Some(LabelHit::Click { x, y, label }) => {
            d.click(x, y, Button::Left, 1)?;
            Ok(label)
        }
        None => bail!("could not find \"{label}\" on screen"),
    }
}

/// Look for `label` on a fresh screen, waiting up to `wait_ms` for it to appear. Nothing is pressed:
/// the safety checks use this to see the very element a "press by name" step is about to hit.
pub fn find_label_live(d: &dyn Desktop, label: &str, wait_ms: u64) -> Option<LabelHit> {
    let start = std::time::Instant::now();
    loop {
        if let Ok(view) = d.snapshot()
            && let Some(hit) = view.find_label(label)
        {
            return Some(hit);
        }
        if start.elapsed().as_millis() as u64 >= wait_ms {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// One line of the screen list for a model.
pub fn node_line(n: &ViewNode) -> String {
    let role = n.role.strip_prefix("AX").unwrap_or(&n.role);
    let mut line = format!("[{}] {role}", n.id);
    if let Some(l) = &n.label {
        line.push_str(&format!(" \"{l}\""));
    }
    if let Some(v) = n.value.as_ref().filter(|v| !v.is_empty() && n.label.as_ref() != Some(*v)) {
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
    line
}

pub fn view_text(app: &str, window: Option<&str>, nodes: &[ViewNode]) -> String {
    let mut out = format!("App: {app} | Window: {}\n", window.unwrap_or("(none)"));
    for n in nodes {
        out.push_str(&node_line(n));
        out.push('\n');
    }
    out
}

/// The screen list cut down for a model that reads little at a time (small or slow local models).
///
/// Keeps at most `max_nodes` elements and about `max_chars` characters: the focused element first, then
/// everything that can be pressed or typed into, then plain text. Kept elements stay in screen order and keep
/// their ids, so a later `Screen changes` still lines up. Anything else on the original text (like the note
/// about orders found on screen) is kept. A list that already fits comes back unchanged.
pub fn shorten_view_text(view: &View, max_nodes: usize, max_chars: usize) -> String {
    if view.nodes.len() <= max_nodes && view.text.len() <= max_chars {
        return view.text.clone();
    }
    let header = view.text.lines().next().unwrap_or_default().to_string();
    let notes: Vec<&str> = view.text.lines().filter(|l| l.starts_with("(Note:") || l.starts_with("This screen is off limits")).collect();
    let lines: Vec<String> = view.nodes.iter().map(node_line).collect();
    let class = |n: &ViewNode| if n.focused { 0 } else if n.actionable && !n.disabled { 1 } else if n.actionable { 2 } else { 3 };
    let mut order: Vec<usize> = (0..view.nodes.len()).collect();
    order.sort_by_key(|&i| (class(&view.nodes[i]), i));
    let reserve = header.len() + notes.iter().map(|n| n.len() + 1).sum::<usize>() + 170;
    let budget = max_chars.saturating_sub(reserve);
    let (mut used, mut keep) = (0usize, Vec::new());
    for i in order {
        if keep.len() >= max_nodes || used + lines[i].len() + 1 > budget {
            continue;
        }
        used += lines[i].len() + 1;
        keep.push(i);
    }
    keep.sort_unstable();
    let mut out = format!("{header}\n");
    for i in &keep {
        out.push_str(&lines[*i]);
        out.push('\n');
    }
    if keep.len() < view.nodes.len() {
        out.push_str(&format!("(Shortened: showing {} of {} elements. Scroll, or open the part of the window you need, if it is missing.)\n", keep.len(), view.nodes.len()));
    }
    for n in notes {
        out.push_str(n);
        out.push('\n');
    }
    out
}

/// What to tell the model about the screen after the first round.
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenUpdate {
    /// The whole list (new window, or the change is big).
    Full,
    /// Only what changed since the previous view (ids are stable).
    Diff(String),
}

/// A diff is only worth sending when it is clearly smaller than the list.
const DIFF_MAX_SHARE: f64 = 0.6;

/// Compact changes between two views of the same window, by element id.
/// `None` when the window or app differs.
pub fn screen_diff(prev: &View, cur: &View) -> Option<String> {
    if prev.app != cur.app || prev.window != cur.window {
        return None;
    }
    let mut lines = Vec::new();
    for n in &prev.nodes {
        if cur.node(n.id).is_none() {
            lines.push(format!("- {}", node_line(n)));
        }
    }
    for n in &cur.nodes {
        match prev.node(n.id) {
            None => lines.push(format!("+ {}", node_line(n))),
            Some(p) => {
                let (a, b) = (node_line(p), node_line(n));
                if a != b {
                    lines.push(format!("~ {b}"));
                }
            }
        }
    }
    Some(if lines.is_empty() { "(nothing changed)".to_string() } else { lines.join("\n") })
}

/// Decide between the full list and a diff.
pub fn screen_update(prev: Option<&View>, cur: &View) -> ScreenUpdate {
    let Some(diff) = prev.and_then(|p| screen_diff(p, cur)) else { return ScreenUpdate::Full };
    if (diff.len() as f64) > cur.text.len() as f64 * DIFF_MAX_SHARE {
        return ScreenUpdate::Full;
    }
    ScreenUpdate::Diff(diff)
}

/// Keeps element ids the same from one snapshot of a window to the next:
/// an element matches the previous one with the same role and label that is
/// closest on screen; anything new gets a fresh id above every id used so far.
/// A different app or window starts numbering again from 1.
#[derive(Default)]
pub struct IdMap {
    app: String,
    window: Option<String>,
    prev: Vec<ViewNode>,
    next: u32,
}

/// How far (points) an element may move and still be "the same one".
const MATCH_LABELLED: f64 = 250.0;
const MATCH_UNLABELLED: f64 = 16.0;

fn frame_distance(a: &Option<Rect>, b: &Option<Rect>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let (ax, ay) = a.center();
            let (bx, by) = b.center();
            Some(((ax - bx).powi(2) + (ay - by).powi(2)).sqrt())
        }
        (None, None) => Some(0.0),
        _ => None,
    }
}

impl IdMap {
    /// Overwrite `nodes[i].id` with stable ids.
    pub fn assign(&mut self, app: &str, window: Option<&str>, nodes: &mut [ViewNode]) {
        let same = self.next > 0 && self.app == app && self.window.as_deref() == window;
        if !same {
            self.app = app.into();
            self.window = window.map(String::from);
            self.prev.clear();
            self.next = 0;
        }
        let mut taken = vec![false; self.prev.len()];
        // Identical controls (every row's "Details" button) cannot be told apart by position once
        // a row is added or removed: the next one slides into the old spot. If the number of
        // look-alikes changed, none of them keeps an old id, so a stale id can never land on a
        // different item. It fails as "not found" and the model looks again.
        let count = |list: &[ViewNode], n: &ViewNode| list.iter().filter(|p| p.role == n.role && p.label == n.label).count();
        let ambiguous: Vec<bool> = nodes
            .iter()
            .map(|n| {
                let (before, now) = (count(&self.prev, n), count(nodes, n));
                (before > 1 || now > 1) && before != now
            })
            .collect();
        for (i, n) in nodes.iter_mut().enumerate() {
            if ambiguous[i] {
                self.next += 1;
                n.id = self.next;
                continue;
            }
            let limit = if n.label.is_some() { MATCH_LABELLED } else { MATCH_UNLABELLED };
            let mut best: Option<(usize, f64)> = None;
            for (j, p) in self.prev.iter().enumerate() {
                if taken[j] || p.role != n.role || p.label != n.label {
                    continue;
                }
                let Some(d) = frame_distance(&p.frame, &n.frame).filter(|d| *d <= limit) else { continue };
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((j, d));
                }
            }
            n.id = match best {
                Some((j, _)) => {
                    taken[j] = true;
                    self.prev[j].id
                }
                None => {
                    self.next += 1;
                    self.next
                }
            };
        }
        self.prev = nodes.to_vec();
    }
}

/// Everything the agent loop needs from a computer. All calls are blocking;
/// the loop runs them on a blocking thread.
/// Something with a fixed place on the screen, see [`Desktop::fixed_items`].
#[derive(Clone, Debug)]
pub struct FixedItem {
    /// Lower case: "clock", "wifi", "file menu", "safari".
    pub key: String,
    pub name: String,
    pub rect: Rect,
}

pub trait Desktop: Send + Sync {
    fn kind(&self) -> &'static str;
    fn snapshot(&self) -> Result<View>;
    /// Press via Accessibility; false when the element has no press action.
    fn press(&self, id: u32) -> Result<bool>;
    fn set_text(&self, id: u32, text: &str) -> Result<bool>;
    fn focus(&self, id: u32) -> Result<()>;
    fn move_mouse(&self, x: f64, y: f64, speed: MouseSpeed, on_step: &mut dyn FnMut(f64, f64)) -> Result<()>;
    fn click(&self, x: f64, y: f64, button: Button, count: u32) -> Result<()>;
    fn type_text(&self, text: &str) -> Result<()>;
    fn key(&self, combo: &str) -> Result<()>;
    fn scroll(&self, dx: i32, dy: i32) -> Result<()>;
    fn open_app(&self, name: &str) -> Result<()>;
    fn open_url(&self, url: &str) -> Result<()>;
    fn mouse(&self) -> Option<(f64, f64)>;
    fn user_moved(&self) -> bool;
    fn reset_takeover(&self);
    /// JPEG data URL of the front window (or screen), with the screen rect.
    fn screenshot(&self) -> Result<(String, Rect, (u32, u32))>;
    /// A screenshot of the whole screen or of the window last read, shrunk to `max_side`.
    /// Never contains Marsmelo's own overlay windows.
    fn capture(&self, _whole_screen: bool, _max_side: u32) -> Result<Capture> {
        let (data_url, rect, px) = self.screenshot()?;
        Ok(Capture { data_url, rect, px, overlay_excluded: true })
    }
    /// Choose an item of an app's menu bar directly, without opening the menu on screen.
    /// None: not possible here, use the other way.
    fn choose_menu(&self, _app: &str, _path: &[String]) -> Option<Result<()>> {
        None
    }
    /// The things that are always on screen: menu bar items (the clock, Wi-Fi), the front app's menus, the Dock.
    fn fixed_items(&self) -> Vec<FixedItem> {
        vec![]
    }
    /// The menus of the app on the last screen. The first time they are only looked up, in the
    /// background, so nothing has to wait for them.
    fn menus(&self) -> Menus {
        Menus::None
    }
    /// Has the screen changed since it was last read (or last asked about)? Element ids stay as they
    /// are. None: this desktop cannot tell, or not quickly enough to be worth asking.
    fn changed(&self) -> Option<bool> {
        None
    }
    /// Tell the desktop how to act (Background or Visual). Practice ignores it.
    fn set_mode(&self, _mode: Mode) {}
    /// A new task starts: forget which app the last one worked in.
    fn begin_task(&self) {}
    /// The task is over: other tasks may use its app again.
    fn end_task(&self) {}
    /// On a long session (a live call, another agent) the person may move to another app between
    /// requests: work there from now on. Called before the screen is read, never in the middle of steps.
    fn follow_person(&self) {}
    /// Wait until the app that `system("open_app")` just started can take keys. False: it is
    /// running but something else is still in front, so keys would land in the wrong app.
    fn settle_opened(&self) -> Result<bool> {
        Ok(true)
    }
    /// Replace a text field's content when `set_text` could not. The default is
    /// Cmd+A then typing (practice); the Mac checks the selection first.
    fn replace_text(&self, _id: u32, text: &str) -> Result<()> {
        self.key("cmd+a")?;
        self.type_text(text)
    }
    /// Label of whatever is at a screen point (for safety checks on raw clicks).
    fn label_at(&self, _x: f64, _y: f64) -> Option<String> {
        None
    }
    /// System-level helpers for instant commands: "open_app", "open_url",
    /// "open_url_in", "quit_app", "hide_app", "media", "set_volume", "mute",
    /// "unmute", "zoom_window". No waiting, no screen reading.
    fn system(&self, op: &str, _arg: &str) -> Result<()> {
        bail!("{op} is not supported on this desktop")
    }
    /// Where an action would land right now (app, window, browser address), for the rules gate.
    fn front_context(&self) -> crate::rules::FrontContext {
        Default::default()
    }
    /// Can this desktop describe elements and the front app? When it can, the gate treats "could not
    /// tell" as a reason to stop or ask, never as "fine". Pretend desktops return false.
    fn can_inspect(&self) -> bool {
        false
    }
    /// The address of the front tab of a named browser (for a `bridge` call that names it).
    fn browser_url_of(&self, _app_name: &str, _bundle: &str) -> Option<String> {
        None
    }
    /// Kind of element `id` on the last screen (secure fields, password roles).
    fn element_info(&self, _id: u32) -> Option<mm_ax::ElementInfo> {
        None
    }
    /// Kind of the element that has keyboard focus.
    fn focused_info(&self) -> Option<mm_ax::ElementInfo> {
        None
    }
    /// Kind of the element under a screen point.
    fn info_at(&self, _x: f64, _y: f64) -> Option<mm_ax::ElementInfo> {
        None
    }
}

/// Permissions Marsmelo needs.
#[derive(Clone, Debug, Serialize)]
pub struct Permissions {
    pub accessibility: bool,
    pub screen_recording: bool,
}

/// Main display size in points.
pub fn main_display_size() -> Option<(f64, f64)> {
    mm_capture::main_display_size()
}

pub fn permissions() -> Permissions {
    Permissions { accessibility: mm_ax::is_trusted(false), screen_recording: mm_capture::screen_recording_allowed() }
}

pub fn request_accessibility() {
    if !mm_ax::is_trusted(false) {
        mm_ax::is_trusted(true);
    }
}

pub fn request_screen_recording() {
    if !mm_capture::screen_recording_allowed() {
        mm_capture::request_screen_recording();
    }
}

pub fn request_permissions() -> Permissions {
    request_accessibility();
    request_screen_recording();
    permissions()
}

// ---------------------------------------------------------------- real Mac

#[derive(Default)]
pub struct MacDesktop {
    /// The last snapshot and the (stable) id of each of its nodes.
    last: Mutex<Option<(mm_ax::Snapshot, Vec<u32>)>>,
    ids: Mutex<IdMap>,
    watch: mm_input::TakeoverWatch,
    /// 0 = Background, 1 = Visual.
    mode: AtomicU8,
    /// The app Background mode works in: the front app at the start, or the app last opened.
    target: Mutex<WorkTarget>,
    /// The browser window that stayed without a page however long we waited: not waited for again.
    pageless: Mutex<Option<(i32, Option<String>)>>,
    /// [`look_of`] the screen when it was last read or asked about.
    look: Mutex<u64>,
    /// Menus by app, None while they are being read.
    #[cfg(target_os = "macos")]
    menus: MenuLists,
    /// Set when this is the desktop of a bot: a task that runs beside the person.
    bot: Option<BotSeat>,
}

/// Who works on this desktop when it is not the person's own task.
struct BotSeat {
    id: u32,
    inbox: std::sync::Arc<crate::agent::Inbox>,
}

/// Which task works in which app, by process id. 0 is the person's own task: it goes first.
static AT_WORK: Mutex<Vec<(i32, u32)>> = Mutex::new(vec![]);

/// Take an app for a task. False: another bot (or the person's own task) is working in it.
fn take_app(at_work: &mut Vec<(i32, u32)>, pid: i32, who: u32) -> bool {
    match at_work.iter().find(|(p, _)| *p == pid) {
        Some((_, w)) if *w == who => true,
        Some(_) if who != 0 => false,
        _ => {
            at_work.retain(|(p, _)| *p != pid);
            at_work.push((pid, who));
            true
        }
    }
}

/// A person who has not touched anything for this long is not in the middle of a word or a drag.
const PERSON_QUIET: f64 = 2.0;
/// The longest a bot waits for the person to be done in the app it needs.
const PERSON_WAIT: Duration = Duration::from_secs(120);

#[cfg(target_os = "macos")]
type MenuLists = std::sync::Arc<Mutex<std::collections::HashMap<(i32, String), Menus>>>;

/// Reading a window slower than this is no way to find out quickly whether it changed.
const QUICK_READ_MS: u64 = 100;

/// Everything on a screen that a person would see change, as one number.
fn look_of(app: &str, window: Option<&str>, nodes: &[ViewNode]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (app, window).hash(&mut h);
    for n in nodes {
        (&n.role, &n.label, &n.value, n.focused, n.disabled).hash(&mut h);
        n.frame.map(|f| [f.x, f.y, f.w, f.h].map(|v| v.round() as i64)).hash(&mut h);
    }
    h.finish()
}

fn view_nodes(snap: &mm_ax::Snapshot) -> Vec<ViewNode> {
    let node = |n: &mm_ax::Node| ViewNode {
        id: n.id,
        role: n.role.clone(),
        label: n.label.clone(),
        value: n.value.clone(),
        frame: n.frame,
        actionable: n.actionable,
        focused: n.focused,
        disabled: n.disabled,
    };
    snap.nodes.iter().map(node).collect()
}

/// How long to wait for a page a browser has not described yet.
const PAGE_WAIT: Duration = Duration::from_millis(1200);

/// Browsers describe a page only after they were asked to, and a page that is still loading is empty.
/// Reading at once gives a list with the tabs and buttons but no page, and the model then works
/// blind. Read again until the page is there or the time is up.
fn read_until_page<T>(first: T, has_page: impl Fn(&T) -> bool, mut read: impl FnMut() -> Result<T>, limit: Duration) -> T {
    let end = Instant::now() + limit;
    let mut now = first;
    while !has_page(&now) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        if let Ok(next) = read() {
            now = next;
        }
    }
    now
}

/// The real Accessibility element behind a text field, and the app it is in.
struct AxField(mm_ax::Element, i32);

impl TextField for AxField {
    fn value(&self) -> Option<String> {
        self.0.attr_string("AXValue")
    }
    fn selection(&self) -> Option<(usize, usize)> {
        self.0.attr_range("AXSelectedTextRange")
    }
    fn set_value(&self, text: &str) -> Result<bool> {
        mm_ax::set_value(&self.0, text)
    }
    fn set_selection(&self, location: usize, length: usize) -> Result<()> {
        self.0.set_range("AXSelectedTextRange", location, length)
    }
    fn focus(&self) -> Result<()> {
        mm_ax::focus(&self.0)
    }
    fn has_focus(&self) -> bool {
        self.0.attr_bool("AXFocused").unwrap_or(false)
    }
    fn focused(&self) -> Option<mm_ax::ElementInfo> {
        mm_ax::focused_info(self.1)
    }
}

/// Keys delivered to one process (Background) or through the HID tap (Visual).
struct Keys(Option<i32>);

impl KeyInput for Keys {
    fn key(&self, combo: &str) -> Result<()> {
        match self.0 {
            Some(pid) => mm_input::key_combo_to_pid(pid, combo),
            None => {
                bring_target_front();
                mm_input::key_combo(combo)
            }
        }
    }
    fn type_text(&self, text: &str) -> Result<()> {
        match self.0 {
            Some(pid) => mm_input::type_text_to_pid(pid, text),
            None => {
                bring_target_front();
                mm_input::type_text(text, None)
            }
        }
    }
}

fn pid_alive(pid: i32) -> bool {
    mm_ax::Element::application(pid).attr_string("AXRole").is_some()
}

/// Process id of a running app by name, via the process list.
#[cfg(windows)]
fn find_pid(name: &str) -> Option<i32> {
    mm_input::system::find_pid(name)
}

/// Process id of a running app by name or bundle id, via LaunchServices (`lsappinfo`).
#[cfg(not(windows))]
fn find_pid(name: &str) -> Option<i32> {
    let arg = if name.contains('.') && !name.contains(' ') { format!("bundleid={name}") } else { format!("name={name}") };
    let out = std::process::Command::new("/usr/bin/lsappinfo").args(["find", &arg]).output().ok()?;
    let asn = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if asn.is_empty() {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/lsappinfo").args(["info", "-only", "pid", &asn]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split('=').nth(1)?.trim().trim_matches('"').parse().ok()
}

/// Name, bundle id and front window title of a running app. Bundle ids never change for a
/// process, so they are cached per pid for a minute (pids get reused).
fn proc_info(pid: i32) -> crate::rules::ProcInfo {
    use std::collections::HashMap;
    type Cache = HashMap<i32, (Instant, Option<String>)>;
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let bundle = {
        let mut g = CACHE.lock().unwrap();
        let map = g.get_or_insert_with(HashMap::new);
        match map.get(&pid) {
            Some((at, b)) if at.elapsed().as_secs() < 60 => b.clone(),
            _ => {
                let b = bundle_of_pid(pid);
                map.insert(pid, (Instant::now(), b.clone()));
                b
            }
        }
    };
    let app = mm_ax::Element::application(pid);
    let window = app
        .attr_element("AXFocusedWindow")
        .or_else(|| app.attr_element("AXMainWindow"))
        .and_then(|w| w.attr_string("AXTitle"))
        .filter(|t| !t.is_empty());
    crate::rules::ProcInfo { name: mm_ax::app_name(pid).unwrap_or_default(), pid: Some(pid), bundle_id: bundle, window }
}

fn is_browser(pid: i32) -> bool {
    proc_info(pid).bundle_id.is_some_and(|b| crate::webctx::is_browser(&b))
}

/// The program's file name ("spotify.exe") stands in for a bundle id on Windows.
#[cfg(windows)]
fn bundle_of_pid(pid: i32) -> Option<String> {
    mm_sys::proc::exe_name(pid as u32)
}

/// Bundle id of a process via LaunchServices (`lsappinfo`).
#[cfg(not(windows))]
fn bundle_of_pid(pid: i32) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/lsappinfo").args(["find", &format!("pid={pid}")]).output().ok()?;
    let asn = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if asn.is_empty() {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/lsappinfo").args(["info", "-only", "bundleid", &asn]).output().ok()?;
    parse_bundle_id(&String::from_utf8_lossy(&out.stdout))
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_bundle_id(text: &str) -> Option<String> {
    let line = text.lines().find(|l| l.to_lowercase().contains("bundleid"))?;
    let v = line.split_once('=')?.1.trim().trim_matches('"').to_string();
    (!v.is_empty() && v != "[ NULL ]").then_some(v)
}

/// The app the person is in. Accessibility sometimes reports no focused app (an empty desktop,
/// Stage Manager, a Space switch); then the app macOS has in front, then the last app they used.
/// Only a missing Accessibility permission is still an error.
fn front_pid() -> Result<i32> {
    match mm_ax::focused_app() {
        Ok((pid, _)) => Ok(pid),
        Err(e) if !mm_ax::is_trusted(false) => Err(e),
        Err(e) => {
            #[cfg(target_os = "macos")]
            if let Some(pid) = mm_input::system::frontmost_pid() {
                return Ok(pid);
            }
            last_other_app().ok_or(e)
        }
    }
}

/// What the agent sees when no app is in front at all: it can still open one.
fn empty_desktop_view() -> View {
    View {
        app: "Desktop".into(),
        window: None,
        text: "No app is in front (an empty desktop). Use open_app or open_url to start; there is nothing to press here.".into(),
        nodes: vec![],
        took_ms: 0,
    }
}

/// The running apps of this computer, for [`WorkTarget`].
struct Running;

impl Probe for Running {
    fn alive(&self, pid: i32) -> bool {
        pid_alive(pid)
    }
    fn find(&self, name: &str) -> Option<i32> {
        find_pid(name)
    }
    fn front(&self) -> Result<i32> {
        let pid = front_pid()?;
        let pid = if pid == own_pid() { last_other_app().unwrap_or(pid) } else { pid };
        if pid == own_pid() {
            bail!("no app to work in: open or click the app first");
        }
        Ok(pid)
    }
}

/// Has this app a window yet? Keys sent to an app that is still starting are lost.
fn has_window(pid: i32) -> bool {
    let app = mm_ax::Element::application(pid);
    app.attr_element("AXFocusedWindow").or_else(|| app.attr_element("AXMainWindow")).is_some()
}

/// Ask `ready` every 100 ms until it says yes; false when `limit` runs out first.
fn wait_until(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if ready() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl MacDesktop {
    /// A desktop for a bot: always Background, never the app in front unless the bot opened it itself.
    pub(crate) fn for_bot(id: u32, inbox: std::sync::Arc<crate::agent::Inbox>) -> MacDesktop {
        MacDesktop { bot: Some(BotSeat { id, inbox }), ..Default::default() }
    }

    fn who(&self) -> u32 {
        self.bot.as_ref().map_or(0, |b| b.id)
    }

    /// The person comes first: while they are using this app, a bot holds its clicks and keys back.
    fn after_the_person(&self, pid: i32) -> Result<()> {
        let Some(bot) = &self.bot else { return Ok(()) };
        let start = Instant::now();
        while front_pid().is_ok_and(|f| f == pid) && mm_input::idle_seconds() < PERSON_QUIET {
            if bot.inbox.stopped() {
                bail!("stopped");
            }
            if start.elapsed() > PERSON_WAIT {
                bail!("the person is using this app right now. Do another part first, or wait and try again");
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    /// The app to click and type in: the target, once the person is not busy in it.
    fn hands_pid(&self) -> Result<i32> {
        let pid = self.target_pid()?;
        self.after_the_person(pid)?;
        Ok(pid)
    }

    fn background(&self) -> bool {
        self.mode.load(Ordering::Relaxed) == 0
    }

    /// The app Background mode acts in: the one in front when the task began (never Marsmelo
    /// itself), or the one the task opened. Waits a moment for an app that is still starting.
    fn target_pid(&self) -> Result<i32> {
        loop {
            // A bot has no app until it opens one: the app in front belongs to the person.
            let pid = match self.bot {
                Some(_) => self.target.lock().unwrap().chosen(Instant::now(), &Running)?,
                None => self.target.lock().unwrap().current(Instant::now(), &Running)?,
            };
            if let Some(pid) = pid {
                if !take_app(&mut AT_WORK.lock().unwrap(), pid, self.who()) {
                    bail!("another task is working in that app right now. Do another part first, or wait and try again");
                }
                return Ok(pid);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Where to click an element: re-read live, after scrolling it into view when it is off the window.
    /// Takes the window frame rather than locking `last`: its callers already hold that lock, and
    /// std's Mutex is not re-entrant (locking it again froze every Background press, and with it
    /// the whole run, Stop included).
    fn click_point(window: Option<mm_ax::Rect>, el: &mm_ax::Element, node: &mm_ax::Node) -> Option<(f64, f64)> {
        let live = el.frame().or(node.frame)?;
        let visible = window.is_none_or(|w| w.intersects(&live));
        let frame = if visible {
            live
        } else {
            let _ = mm_ax::scroll_to_visible(el);
            el.frame().unwrap_or(live)
        };
        Some(frame.center())
    }


    fn with_el<T>(&self, id: u32, f: impl FnOnce(&mm_ax::Node, &mm_ax::Element) -> Result<T>) -> Result<T> {
        self.with_el_in(id, |_, node, el| f(node, el))
    }

    /// `with_el` that also hands over the snapshot's window frame. `f` runs while `last` is
    /// locked, so it must never call anything that locks `last` again.
    fn with_el_in<T>(
        &self,
        id: u32,
        f: impl FnOnce(Option<mm_ax::Rect>, &mm_ax::Node, &mm_ax::Element) -> Result<T>,
    ) -> Result<T> {
        let guard = self.last.lock().unwrap();
        let (snap, ids) = guard.as_ref().ok_or_else(|| anyhow!("no screen snapshot yet"))?;
        let i = ids.iter().position(|x| *x == id).ok_or_else(|| anyhow!("element [{id}] is not on the current screen"))?;
        f(snap.window_frame, &snap.nodes[i], &snap.handles[i])
    }
}

/// Our own process id, so the snapshot never reads Marsmelo's windows.
fn own_pid() -> i32 {
    std::process::id() as i32
}

impl Desktop for MacDesktop {
    /// "mac" names the real desktop (the UI tells it from "practice"); it is the Windows one too.
    fn kind(&self) -> &'static str {
        "mac"
    }

    fn snapshot(&self) -> Result<View> {
        if !mm_ax::is_trusted(false) {
            bail!("Marsmelo needs the Accessibility permission (System Settings → Privacy & Security → Accessibility)");
        }
        let target = if self.background() {
            self.target_pid()
        } else {
            self.target.lock().unwrap().clear();
            front_pid().map(|pid| if pid == own_pid() { last_other_app().unwrap_or(pid) } else { pid })
        };
        // Nothing to look at is not a failure: the task may be "open Spotify".
        let target = match target {
            Ok(t) if t != own_pid() => t,
            _ => {
                *self.last.lock().unwrap() = None;
                return Ok(empty_desktop_view());
            }
        };
        if target != own_pid() && self.bot.is_none() {
            remember_other_app(target);
            // Bots keep out of the app the person's own task is in.
            take_app(&mut AT_WORK.lock().unwrap(), target, 0);
        }
        let mut snap = mm_ax::snapshot(Some(target), &Default::default())?;
        if !snap.page && snap.window.is_some() && *self.pageless.lock().unwrap() != Some((target, snap.window.clone())) && (snap.web_app || is_browser(target)) {
            let whole = |s: &mm_ax::Snapshot| s.page || s.window.is_none();
            snap = read_until_page(snap, whole, || mm_ax::snapshot(Some(target), &Default::default()), PAGE_WAIT);
            if !snap.page {
                *self.pageless.lock().unwrap() = Some((target, snap.window.clone()));
            }
        }
        let mut nodes = view_nodes(&snap);
        *self.look.lock().unwrap() = look_of(&snap.app, snap.window.as_deref(), &nodes);
        self.ids.lock().unwrap().assign(&snap.app, snap.window.as_deref(), &mut nodes);
        let ids = nodes.iter().map(|n| n.id).collect();
        let view = View {
            app: snap.app.clone(),
            window: snap.window.clone(),
            text: view_text(&snap.app, snap.window.as_deref(), &nodes),
            nodes,
            took_ms: snap.took_ms,
        };
        *self.last.lock().unwrap() = Some((snap, ids));
        Ok(view)
    }

    #[cfg(target_os = "macos")]
    fn fixed_items(&self) -> Vec<FixedItem> {
        let front = mm_ax::focused_app().ok().map(|(pid, _)| pid).map(|pid| if pid == std::process::id() as i32 { last_other_app().unwrap_or(pid) } else { pid });
        let screen = mm_capture::main_display_size().unwrap_or((1440.0, 900.0));
        mm_ax::fixed::fixed(front, screen).into_iter().map(|f| FixedItem { key: f.key, name: f.name, rect: f.rect }).collect()
    }

    #[cfg(target_os = "macos")]
    fn choose_menu(&self, app: &str, path: &[String]) -> Option<Result<()>> {
        let seen = self.last.lock().unwrap().as_ref().filter(|(s, _)| s.app.eq_ignore_ascii_case(app)).map(|(s, _)| s.pid);
        // The rules were checked for the app by this name: only an app that calls itself that will do.
        let pid = seen.or_else(|| find_pid(app).filter(|p| mm_ax::app_name(*p).is_some_and(|n| n.eq_ignore_ascii_case(app))))?;
        Some(mm_ax::choose_menu(pid, path))
    }

    #[cfg(target_os = "macos")]
    fn menus(&self) -> Menus {
        let Some(key) = self.last.lock().unwrap().as_ref().map(|(s, _)| (s.pid, s.app.clone())) else { return Menus::None };
        // A browser's menus are mostly the person's history and bookmarks.
        if is_browser(key.0) {
            return Menus::None;
        }
        let mut known = self.menus.lock().unwrap();
        if let Some(m) = known.get(&key) {
            return m.clone();
        }
        if known.len() > 40 {
            known.clear();
        }
        known.insert(key.clone(), Menus::Reading);
        let store = self.menus.clone();
        std::thread::spawn(move || {
            let list = mm_ax::menu_list(key.0).unwrap_or_default();
            let mut known = store.lock().unwrap();
            // Nothing there: the app may still be starting, so the next look asks again.
            if list.is_empty() {
                known.remove(&key);
            } else {
                known.insert(key, Menus::Known(list));
            }
        });
        Menus::Reading
    }

    fn changed(&self) -> Option<bool> {
        let pid = self.last.lock().unwrap().as_ref().filter(|(s, _)| s.took_ms <= QUICK_READ_MS).map(|(s, _)| s.pid)?;
        // The press brought another app forward.
        if !self.background() && front_pid().is_ok_and(|p| p != pid && p != own_pid()) {
            return Some(true);
        }
        let now = mm_ax::snapshot(Some(pid), &Default::default()).ok()?;
        let look = look_of(&now.app, now.window.as_deref(), &view_nodes(&now));
        Some(std::mem::replace(&mut *self.look.lock().unwrap(), look) != look)
    }

    fn press(&self, id: u32) -> Result<bool> {
        if !self.background() {
            return self.with_el(id, |_, el| mm_ax::press(el));
        }
        let pid = self.hands_pid()?;
        self.with_el_in(id, |window, node, el| {
            let click = Self::click_point(window, el, node).map(|(x, y)| move || mm_input::click_to_pid(pid, x, y, Button::Left, 1));
            background::dispatch(|| mm_ax::press(el), click).map(|_| true)
        })
    }

    fn set_text(&self, id: u32, text: &str) -> Result<bool> {
        if self.bot.is_some() {
            self.hands_pid()?;
        }
        self.with_el(id, |_, el| {
            if !mm_ax::set_value(el, text)? {
                return Ok(false);
            }
            // Some fields accept the write and ignore it: only report success if it stuck.
            Ok(el.attr_string("AXValue").unwrap_or_default() == text)
        })
    }

    fn replace_text(&self, id: u32, text: &str) -> Result<()> {
        let pid = self.background().then(|| self.hands_pid()).transpose()?;
        let el = self.with_el(id, |_, el| Ok(el.clone()))?;
        let app = pid.or_else(|| self.last.lock().unwrap().as_ref().map(|(s, _)| s.pid)).unwrap_or_default();
        background::replace_text(&AxField(el, app), &Keys(pid), text).map(|_| ())
    }

    fn focus(&self, id: u32) -> Result<()> {
        self.with_el(id, |_, el| mm_ax::focus(el))
    }

    fn set_mode(&self, mode: Mode) {
        // A bot never takes the screen.
        let mode = if self.bot.is_some() { Mode::Background } else { mode };
        self.mode.store(if mode == Mode::Background { 0 } else { 1 }, Ordering::Relaxed);
        if mode == Mode::Visual {
            self.target.lock().unwrap().clear();
        }
    }

    fn begin_task(&self) {
        self.target.lock().unwrap().begin(Instant::now());
        self.end_task();
    }

    fn end_task(&self) {
        let who = self.who();
        AT_WORK.lock().unwrap().retain(|(_, w)| *w != who);
    }

    fn follow_person(&self) {
        if self.background() {
            self.target.lock().unwrap().follow(&Running);
        }
    }

    fn settle_opened(&self) -> Result<bool> {
        let Some(name) = self.target.lock().unwrap().just_opened() else { return Ok(true) };
        if self.background() {
            let pid = self.target_pid()?;
            wait_until(OPEN_WAIT, || has_window(pid));
            return Ok(true);
        }
        // Keys go to whatever is in front, so the new app has to be there first. An app we cannot
        // find by that name gets a shorter wait and the benefit of the doubt.
        let mut state = Opened::Unknown;
        let start = Instant::now();
        wait_until(OPEN_WAIT, || {
            state = opened_state(&name, &Running);
            state == Opened::Ready || (state == Opened::Unknown && start.elapsed() > Duration::from_millis(1500))
        });
        // On Windows a Store app's window belongs to another process, so "behind" proves nothing there.
        Ok(state != Opened::Behind || cfg!(windows))
    }

    fn move_mouse(&self, x: f64, y: f64, speed: MouseSpeed, on_step: &mut dyn FnMut(f64, f64)) -> Result<()> {
        if self.background() {
            return Ok(()); // the person's pointer stays where it is
        }
        mm_input::glide_to(x, y, speed, on_step)
    }

    fn click(&self, x: f64, y: f64, button: Button, count: u32) -> Result<()> {
        if self.background() {
            return mm_input::click_to_pid(self.hands_pid()?, x, y, button, count);
        }
        mm_input::click(x, y, button, count)
    }

    fn type_text(&self, text: &str) -> Result<()> {
        if self.background() {
            let pid = self.hands_pid()?;
            return match mm_ax::focused_element(pid) {
                Some(el) => background::insert_text(&AxField(el, pid), &Keys(Some(pid)), text).map(|_| ()),
                None => mm_input::type_text_to_pid(pid, text),
            };
        }
        bring_target_front();
        mm_input::type_text(text, None)
    }

    fn key(&self, combo: &str) -> Result<()> {
        if self.background() {
            background::check_shortcut(combo)?;
            return mm_input::key_combo_to_pid(self.hands_pid()?, combo);
        }
        bring_target_front();
        mm_input::key_combo(combo)
    }

    fn scroll(&self, dx: i32, dy: i32) -> Result<()> {
        if self.background() {
            let pid = self.hands_pid()?;
            let frame = self
                .last
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|(s, _)| s.window_frame)
                .ok_or_else(|| anyhow!("no window to scroll yet: look at the screen first"))?;
            let (x, y) = frame.center();
            return mm_input::scroll_to_pid(pid, x, y, dx, dy);
        }
        mm_input::scroll(dx, dy)
    }

    fn open_app(&self, name: &str) -> Result<()> {
        if self.background() {
            // Launch without activating, then work in that app. If it cannot be found, open it normally.
            mm_input::open_app_quietly(name)?;
            for _ in 0..12 {
                if let Some(pid) = find_pid(name).filter(|p| pid_alive(*p)) {
                    self.target.lock().unwrap().pick(pid, &Running);
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if self.bot.is_some() {
                bail!("{name} did not open. Check the name, or do it another way");
            }
            self.target.lock().unwrap().clear();
            mm_input::open_app(name)?;
            std::thread::sleep(std::time::Duration::from_millis(700));
            return Ok(());
        }
        // An app that is already open with a window only has to come forward, which is quick. One that
        // is starting up keeps the full wait, so its window is drawn before anyone reads it.
        let was_open = find_pid(name).is_some_and(has_window);
        mm_input::open_app(name)?;
        let full = Duration::from_millis(700);
        if was_open {
            wait_until(full, || opened_state(name, &Running) == Opened::Ready);
        } else {
            std::thread::sleep(full);
        }
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<()> {
        crate::rules::open_url_scheme_ok(url).map_err(|e| anyhow!(e))?;
        if self.bot.is_some() {
            let browser = mm_input::default_browser().ok_or_else(|| anyhow!("open the browser first with open_app, then type the address"))?;
            // Not into the window the person is reading.
            if let Some(pid) = find_pid(&browser) {
                self.after_the_person(pid)?;
            }
            mm_input::open_url_quietly(url)?;
            self.target.lock().unwrap().opening(&browser, Instant::now());
            std::thread::sleep(std::time::Duration::from_millis(900));
            return Ok(());
        }
        mm_input::open_url(url)?;
        // The default browser takes it: follow whichever app is in front next.
        self.target.lock().unwrap().clear();
        std::thread::sleep(std::time::Duration::from_millis(900));
        Ok(())
    }

    fn mouse(&self) -> Option<(f64, f64)> {
        mm_input::mouse_location().ok()
    }

    fn system(&self, op: &str, arg: &str) -> Result<()> {
        // A bot opens things behind the window in front.
        match op {
            "open_app" if self.bot.is_some() => return self.open_app(arg),
            "open_url" if self.bot.is_some() => return self.open_url(arg),
            _ => {}
        }
        crate::instant::mac_system(op, arg)?;
        // What was opened is what the next steps are about.
        match op {
            "open_app" => self.target.lock().unwrap().opening(arg, Instant::now()),
            "open_url_in" => self.target.lock().unwrap().opening(arg.split('\n').next().unwrap_or(arg), Instant::now()),
            "open_url" => self.target.lock().unwrap().clear(),
            _ => {}
        }
        Ok(())
    }

    fn label_at(&self, x: f64, y: f64) -> Option<String> {
        mm_ax::element_at(x, y).and_then(|(_, l)| l)
    }

    fn front_context(&self) -> crate::rules::FrontContext {
        let focused = mm_ax::focused_app().ok().map(|(p, _)| p);
        let target = if self.background() {
            self.target_pid().ok()
        } else {
            focused.map(|p| if p == own_pid() { last_other_app().unwrap_or(p) } else { p })
        };
        let target_proc = target.map(proc_info).unwrap_or_default();
        let url = target.and_then(|pid| {
            let b = target_proc.bundle_id.as_deref()?;
            crate::webctx::browser_url(pid, &target_proc.name, b)
        });
        let also_front = focused.filter(|p| Some(*p) != target && *p != own_pid()).map(proc_info);
        crate::rules::FrontContext { target: target_proc, url, also_front, bridge_url: None }
    }

    fn can_inspect(&self) -> bool {
        true
    }

    fn browser_url_of(&self, app_name: &str, bundle: &str) -> Option<String> {
        crate::webctx::applescript_url(app_name, bundle)
    }

    fn element_info(&self, id: u32) -> Option<mm_ax::ElementInfo> {
        self.with_el(id, |_, el| Ok(mm_ax::info_of(el))).ok()
    }

    fn focused_info(&self) -> Option<mm_ax::ElementInfo> {
        let pid = if self.background() { self.target_pid().ok()? } else { mm_ax::focused_app().ok()?.0 };
        mm_ax::focused_info(pid)
    }

    fn info_at(&self, x: f64, y: f64) -> Option<mm_ax::ElementInfo> {
        mm_ax::info_at(x, y)
    }

    fn user_moved(&self) -> bool {
        self.watch.user_moved()
    }

    fn reset_takeover(&self) {
        self.watch.reset();
    }

    fn screenshot(&self) -> Result<(String, Rect, (u32, u32))> {
        let c = self.capture(false, 1280)?;
        Ok((c.data_url, c.rect, c.px))
    }

    fn capture(&self, whole_screen: bool, max_side: u32) -> Result<Capture> {
        let (dw, dh) = mm_capture::main_display_size().unwrap_or((1512.0, 982.0));
        let display = Rect { x: 0.0, y: 0.0, w: dw, h: dh };
        let frame = if whole_screen {
            display
        } else {
            self.last.lock().unwrap().as_ref().and_then(|(s, _)| s.window_frame).unwrap_or(display)
        };
        let shot = mm_capture::capture_region(frame.x, frame.y, frame.w, frame.h, max_side)?;
        Ok(Capture { data_url: shot.data_url(), rect: frame, px: (shot.px_w, shot.px_h), overlay_excluded: shot.overlay_excluded })
    }
}

static OTHER_APP: Mutex<Option<i32>> = Mutex::new(None);

fn remember_other_app(pid: i32) {
    *OTHER_APP.lock().unwrap() = Some(pid);
}

/// The last app that was in front before Marsmelo.
pub fn last_other_app() -> Option<i32> {
    *OTHER_APP.lock().unwrap()
}

/// Name of the app the task is about: the front app, or the one in front before Marsmelo.
pub fn front_app_name() -> Option<String> {
    let (pid, app) = mm_ax::focused_app().ok()?;
    if pid == own_pid() {
        return mm_ax::Element::application(last_other_app()?).attr_string("AXTitle");
    }
    app.attr_string("AXTitle")
}

/// Keystrokes go to the front app. If Marsmelo's own window is in front,
/// hand focus back to the app the task is about first.
fn bring_target_front() {
    let Ok((pid, _)) = mm_ax::focused_app() else { return };
    if pid != own_pid() {
        return;
    }
    if let Some(other) = last_other_app() {
        let _ = mm_ax::Element::application(other).set_bool("AXFrontmost", true);
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// If Marsmelo's own window is in front, give the keyboard back to the app the person was using.
pub fn give_focus_back() {
    bring_target_front();
}

/// Call often (e.g. from the UI) so we know which app the user was in.
pub fn track_front_app() {
    if let Ok((pid, _)) = mm_ax::focused_app()
        && pid != own_pid() {
            remember_other_app(pid);
        }
}

// ---------------------------------------------------------------- practice

/// A pretend Mail-like window. Actions change its state so the agent loop,
/// overlay and UI can be exercised end to end without touching real apps.
pub struct PracticeDesktop {
    state: Mutex<PracticeState>,
    ids: Mutex<IdMap>,
    last: Mutex<Option<View>>,
    look: Mutex<u64>,
    pub log: Mutex<Vec<String>>,
    /// Every message that was sent: (to, subject, body).
    pub sent: Mutex<Vec<(String, String, String)>>,
    /// The email a bridge `mail compose` left open, waiting for `mail send`.
    pub bridge_draft: Mutex<Option<(String, String, String)>>,
    /// Behave like a real Mac for the safety checks: elements can be inspected, so an unreadable one stops a step.
    pub inspectable: AtomicBool,
    /// Elements have no press action (like many web and list items on a real Mac): only a click works.
    pub no_press_action: AtomicBool,
    /// The person keeps moving the mouse, so every step finds it moved.
    pub restless: AtomicBool,
    /// This pretend desktop can choose menu items (they end up in `log`).
    pub has_menus: AtomicBool,
    menus_asked: AtomicBool,
}

impl PracticeDesktop {
    /// Practice mode never runs a bridge script, but a `mail` compose then
    /// send should still leave the same trace a clicked one does.
    pub fn bridge_mail(&self, action: &str, args: &serde_json::Value) {
        let get = |k: &str| args[k].as_str().unwrap_or("").to_string();
        match action {
            "compose" | "draft" | "new_message" => {
                *self.bridge_draft.lock().unwrap() = Some((get("to"), get("subject"), get("body")));
            }
            "send" => {
                if let Some(d) = self.bridge_draft.lock().unwrap().take() {
                    self.sent.lock().unwrap().push(d);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct PracticeState {
    app: String,
    compose_open: bool,
    to: String,
    subject: String,
    body: String,
    sent: bool,
    url: Option<String>,
    /// Label of the focused field.
    focused: Option<String>,
    mouse: (f64, f64),
}

impl PracticeState {
    /// The app and window in front.
    fn front(&self) -> (&str, &'static str) {
        let window = if self.url.is_some() { "Safari" } else if self.compose_open { "New Message" } else { "Inbox" };
        (if self.url.is_some() { "Safari" } else { self.app.as_str() }, window)
    }
}

impl Default for PracticeDesktop {
    fn default() -> Self {
        PracticeDesktop {
            state: Mutex::new(PracticeState { app: "Mail".into(), mouse: (700.0, 500.0), ..Default::default() }),
            ids: Mutex::new(IdMap::default()),
            last: Mutex::new(None),
            look: Mutex::new(0),
            log: Mutex::new(vec![]),
            sent: Mutex::new(vec![]),
            bridge_draft: Mutex::new(None),
            inspectable: AtomicBool::new(false),
            no_press_action: AtomicBool::new(false),
            restless: AtomicBool::new(false),
            has_menus: AtomicBool::new(false),
            menus_asked: AtomicBool::new(false),
        }
    }
}

impl PracticeDesktop {
    /// Elements in screen order, not yet numbered.
    fn nodes(&self, s: &PracticeState) -> Vec<ViewNode> {
        let n = |role: &str, label: &str, value: Option<String>, x, y, w, h| ViewNode {
            id: 0,
            role: role.into(),
            label: Some(label.into()),
            value,
            frame: Some(Rect { x, y, w, h }),
            actionable: role != "AXStaticText",
            focused: s.focused.as_deref() == Some(label),
            disabled: false,
        };
        if let Some(url) = &s.url {
            return vec![
                n("AXTextField", "Address and search bar", Some(url.clone()), 360.0, 92.0, 720.0, 30.0),
                n("AXStaticText", "Page loaded", Some(url.clone()), 380.0, 300.0, 600.0, 40.0),
            ];
        }
        let mut v = vec![
            n("AXButton", "New Message", None, 250.0, 120.0, 90.0, 28.0),
            n("AXSearchField", "Search", None, 1000.0, 120.0, 220.0, 28.0),
            n("AXRow", "Inbox — Weekly update from Riya", None, 240.0, 200.0, 420.0, 54.0),
            n("AXRow", "Inbox — Invoice December", None, 240.0, 256.0, 420.0, 54.0),
        ];
        if s.compose_open {
            v.push(n("AXTextField", "To:", Some(s.to.clone()), 720.0, 210.0, 480.0, 26.0));
            // Appears as soon as anything is typed, between existing fields.
            if !(s.to.is_empty() && s.subject.is_empty() && s.body.is_empty()) {
                v.push(n("AXStaticText", "Draft saved", None, 720.0, 228.0, 120.0, 14.0));
            }
            v.extend([
                n("AXTextField", "Subject:", Some(s.subject.clone()), 720.0, 244.0, 480.0, 26.0),
                n("AXTextArea", "Message body", Some(s.body.clone()), 720.0, 290.0, 480.0, 260.0),
                n("AXButton", "Send", None, 1150.0, 170.0, 60.0, 28.0),
            ]);
        }
        if s.sent {
            v.push(n("AXStaticText", "Message sent", None, 720.0, 580.0, 200.0, 24.0));
        }
        v
    }

    fn note(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }

    /// Label of element `id` on the last screen that was shown.
    fn label_of(&self, id: u32) -> Option<String> {
        if self.last.lock().unwrap().is_none() {
            let _ = self.snapshot();
        }
        self.last.lock().unwrap().as_ref().and_then(|v| v.node(id)).and_then(|n| n.label.clone())
    }

    fn press_label(&self, label: &str) {
        let mut s = self.state.lock().unwrap();
        match label {
            "New Message" => s.compose_open = true,
            "Send" => {
                let mail = (s.to.clone(), s.subject.clone(), s.body.clone());
                s.sent = true;
                s.compose_open = false;
                self.sent.lock().unwrap().push(mail);
            }
            _ => s.focused = Some(label.into()),
        }
        drop(s);
        self.note(format!("press {label}"));
    }
}

impl Desktop for PracticeDesktop {
    fn kind(&self) -> &'static str {
        "practice"
    }

    fn can_inspect(&self) -> bool {
        self.inspectable.load(Ordering::Relaxed)
    }

    fn snapshot(&self) -> Result<View> {
        let s = self.state.lock().unwrap();
        let mut nodes = self.nodes(&s);
        let (app, window) = s.front();
        *self.look.lock().unwrap() = look_of(app, Some(window), &nodes);
        self.ids.lock().unwrap().assign(app, Some(window), &mut nodes);
        let view = View {
            app: app.into(),
            window: Some(window.into()),
            text: view_text(app, Some(window), &nodes),
            nodes,
            took_ms: 3,
        };
        *self.last.lock().unwrap() = Some(view.clone());
        Ok(view)
    }

    fn choose_menu(&self, app: &str, path: &[String]) -> Option<Result<()>> {
        self.has_menus.load(Ordering::Relaxed).then(|| {
            if path.last().is_some_and(|p| p == "Missing") {
                bail!("The menu File has no \"Missing\". It has: New Note. Nothing was chosen.");
            }
            self.note(format!("menu {app}: {}", path.join(" > ")));
            Ok(())
        })
    }

    fn menus(&self) -> Menus {
        if !self.has_menus.load(Ordering::Relaxed) {
            return Menus::None;
        }
        // Read in the background, as on a Mac: the first question comes too early.
        if self.menus_asked.swap(true, Ordering::Relaxed) { Menus::Known("File: New Note, Export…\n".into()) } else { Menus::Reading }
    }

    fn changed(&self) -> Option<bool> {
        let s = self.state.lock().unwrap();
        let (app, window) = s.front();
        let look = look_of(app, Some(window), &self.nodes(&s));
        Some(std::mem::replace(&mut *self.look.lock().unwrap(), look) != look)
    }

    fn press(&self, id: u32) -> Result<bool> {
        let Some(label) = self.label_of(id) else { bail!("element [{id}] is not on the current screen") };
        if self.no_press_action.load(Ordering::Relaxed) {
            return Ok(false);
        }
        self.press_label(&label);
        Ok(true)
    }

    fn set_text(&self, id: u32, text: &str) -> Result<bool> {
        let label = self.label_of(id);
        let mut s = self.state.lock().unwrap();
        match label.as_deref() {
            Some("To:") if s.compose_open => s.to = text.into(),
            Some("Subject:") if s.compose_open => s.subject = text.into(),
            Some("Message body") if s.compose_open => s.body = text.into(),
            Some("Address and search bar") if s.url.is_some() => s.url = Some(text.into()),
            _ => return Ok(false),
        }
        drop(s);
        self.note(format!("set [{id}] = {text}"));
        Ok(true)
    }

    fn focus(&self, id: u32) -> Result<()> {
        let label = self.label_of(id);
        self.state.lock().unwrap().focused = label;
        Ok(())
    }

    fn move_mouse(&self, x: f64, y: f64, speed: MouseSpeed, on_step: &mut dyn FnMut(f64, f64)) -> Result<()> {
        let (sx, sy) = self.state.lock().unwrap().mouse;
        let steps = match speed {
            MouseSpeed::Instant => 1,
            MouseSpeed::Fast => 10,
            MouseSpeed::Normal => 22,
            MouseSpeed::Slow => 40,
        };
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let e = if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 };
            on_step(sx + (x - sx) * e, sy + (y - sy) * e);
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        self.state.lock().unwrap().mouse = (x, y);
        Ok(())
    }

    fn front_context(&self) -> crate::rules::FrontContext {
        let s = self.state.lock().unwrap();
        let (name, bundle) = if s.url.is_some() { ("Safari", "com.apple.Safari") } else { (s.app.as_str(), "com.apple.mail") };
        crate::rules::FrontContext {
            target: crate::rules::ProcInfo { name: name.into(), pid: None, bundle_id: Some(bundle.into()), window: None },
            url: s.url.clone(),
            also_front: None,
            bridge_url: None,
        }
    }

    fn element_info(&self, id: u32) -> Option<mm_ax::ElementInfo> {
        let view = self.last.lock().unwrap().clone()?;
        view.node(id).map(|n| mm_ax::ElementInfo { role: n.role.clone(), subrole: None, role_description: None, label: n.label.clone() })
    }

    fn label_at(&self, x: f64, y: f64) -> Option<String> {
        let s = self.state.lock().unwrap();
        self.nodes(&s)
            .into_iter()
            .find(|n| n.frame.is_some_and(|f| x >= f.x && x <= f.x + f.w && y >= f.y && y <= f.y + f.h))
            .and_then(|n| n.label)
    }

    fn click(&self, x: f64, y: f64, _b: Button, _c: u32) -> Result<()> {
        let hit = {
            let s = self.state.lock().unwrap();
            self.nodes(&s).into_iter().find(|n| {
                n.frame.is_some_and(|f| x >= f.x && x <= f.x + f.w && y >= f.y && y <= f.y + f.h)
            })
        };
        match hit.and_then(|n| n.label) {
            Some(label) => self.press_label(&label),
            None => self.note(format!("click {x:.0},{y:.0}")),
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        match s.focused.clone().as_deref() {
            Some("To:") => s.to.push_str(text),
            Some("Subject:") => s.subject.push_str(text),
            Some("Message body") => s.body.push_str(text),
            _ => {}
        }
        drop(s);
        self.note(format!("type {text}"));
        Ok(())
    }

    fn key(&self, combo: &str) -> Result<()> {
        if combo == "cmd+n" {
            self.state.lock().unwrap().compose_open = true;
        }
        self.note(format!("key {combo}"));
        Ok(())
    }

    fn scroll(&self, dx: i32, dy: i32) -> Result<()> {
        self.note(format!("scroll {dx},{dy}"));
        Ok(())
    }

    fn open_app(&self, name: &str) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        s.app = name.into();
        s.url = None;
        drop(s);
        self.note(format!("open app {name}"));
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<()> {
        self.state.lock().unwrap().url = Some(url.into());
        self.note(format!("open url {url}"));
        Ok(())
    }

    fn mouse(&self) -> Option<(f64, f64)> {
        Some(self.state.lock().unwrap().mouse)
    }

    fn system(&self, op: &str, arg: &str) -> Result<()> {
        match op {
            "open_app" => self.open_app(arg),
            "open_url" => self.open_url(arg),
            _ => {
                self.note(format!("system {op} {arg}").trim_end().to_string());
                Ok(())
            }
        }
    }

    fn user_moved(&self) -> bool {
        self.restless.load(Ordering::Relaxed)
    }

    fn reset_takeover(&self) {}

    fn screenshot(&self) -> Result<(String, Rect, (u32, u32))> {
        Err(anyhow!("screenshots are not available in practice mode"))
    }
}

#[cfg(test)]
mod tests {
    fn vnode(id: u32, label: &str, actionable: bool) -> ViewNode {
        ViewNode { id, role: "AXButton".into(), label: Some(label.into()), value: None, frame: Some(Rect { x: 10.0, y: 20.0, w: 100.0, h: 20.0 }), actionable, focused: false, disabled: false }
    }

    #[test]
    fn long_text_never_goes_to_a_search_box() {
        let field = |id: u32, role: &str, label: &str, h: f64| ViewNode { id, role: role.into(), label: Some(label.into()), value: None, frame: Some(Rect { x: 0.0, y: 0.0, w: 400.0, h }), actionable: true, focused: false, disabled: false };
        let view = |nodes| View { app: "Safari".into(), window: None, text: String::new(), took_ms: 0, nodes };
        let only_search = view(vec![field(1, "AXSearchField", "Search", 30.0)]);
        assert_eq!(only_search.main_field(false), Some(1), "\"type harry potter\" on a search page");
        assert_eq!(only_search.main_field(true), None);
        let chat = view(vec![field(1, "AXSearchField", "Search", 30.0), field(2, "AXTextArea", "Message", 60.0)]);
        assert_eq!((chat.main_field(false), chat.main_field(true)), (Some(2), Some(2)));
    }

    #[test]
    fn spoken_names_find_the_element() {
        let v = View { app: "Spotify".into(), window: None, text: String::new(), took_ms: 0, nodes: vec![
            vnode(1, "Home", true), vnode(2, "Liked Songs", true), vnode(3, "Liked Songs by Sam", true), vnode(4, "Your Library", true), vnode(5, "Made For You", false),
        ]};
        let id = |t: &str| match v.find_label(t) { Some(LabelHit::Press { id, .. }) => Some(id), Some(LabelHit::Click { .. }) => Some(99), None => None };
        assert_eq!(id("liked songs"), Some(2));
        assert_eq!(id("liked"), Some(2), "shortest name that starts with the words");
        assert_eq!(id("library"), Some(4));
        assert_eq!(id("home"), Some(1));
        assert_eq!(id("made for you"), Some(99), "a plain label is clicked at its centre");
        assert_eq!(id("podcasts"), None);
    }

    #[test]
    fn part_of_a_risky_name_is_not_enough_to_press_it() {
        let v = View { app: "Mail".into(), window: None, text: String::new(), took_ms: 0, nodes: vec![
            vnode(1, "Delete all", true), vnode(2, "Send now", true), vnode(3, "Show all mail", true),
        ]};
        let more = |t: &str| v.find_label(t).unwrap().asks_more_than(t);
        assert!(more("now"), "Send now");
        assert!(!more("send now") && !more("send"), "the countdown already covers these");
        assert!(!more("show all"));
        let v = View { nodes: v.nodes[..1].to_vec(), ..v };
        assert!(v.find_label("all").unwrap().asks_more_than("all"), "Delete all");
    }

    use super::*;

    fn id_of(v: &View, label: &str) -> u32 {
        v.nodes.iter().find(|n| n.label.as_deref() == Some(label)).unwrap_or_else(|| panic!("no {label}")).id
    }

    fn compose(d: &PracticeDesktop) -> View {
        let v = d.snapshot().unwrap();
        d.press(id_of(&v, "New Message")).unwrap();
        d.snapshot().unwrap()
    }

    #[test]
    fn a_named_press_clicks_when_the_element_has_no_press_action() {
        let d = PracticeDesktop::default();
        d.no_press_action.store(true, Ordering::Relaxed);
        assert_eq!(press_label(&d, "New Message", 0).unwrap(), "New Message");
        assert!(d.snapshot().unwrap().nodes.iter().any(|n| n.label.as_deref() == Some("Send")), "the window it opens is there");
    }

    #[test]
    fn look_alike_controls_never_inherit_a_removed_ones_id() {
        let row = |y: f64| ViewNode { id: 0, role: "Button".into(), label: Some("Details".into()), value: None, frame: Some(Rect { x: 10.0, y, w: 60.0, h: 20.0 }), actionable: true, focused: false, disabled: false };
        let mut map = IdMap::default();
        let mut first = vec![row(0.0), row(40.0), row(80.0)];
        map.assign("Mail", Some("List"), &mut first);
        let ids: Vec<u32> = first.iter().map(|n| n.id).collect();
        // Same count: ids stay put.
        let mut same = vec![row(0.0), row(40.0), row(80.0)];
        map.assign("Mail", Some("List"), &mut same);
        assert_eq!(same.iter().map(|n| n.id).collect::<Vec<_>>(), ids);
        // First row removed: the others slide up, and none may reuse an old id.
        let mut fewer = vec![row(0.0), row(40.0)];
        map.assign("Mail", Some("List"), &mut fewer);
        assert!(fewer.iter().all(|n| !ids.contains(&n.id)), "{fewer:?}");
    }

    #[test]
    fn ids_stay_the_same_after_typing() {
        let d = PracticeDesktop::default();
        let before = compose(&d);
        let (to, subject, body, send) = (id_of(&before, "To:"), id_of(&before, "Subject:"), id_of(&before, "Message body"), id_of(&before, "Send"));
        assert!(d.set_text(to, "sam@example.com").unwrap());
        // "Draft saved" appears between To and Subject: without stable ids Subject, Body and Send would shift.
        let after = d.snapshot().unwrap();
        assert!(after.nodes.iter().any(|n| n.label.as_deref() == Some("Draft saved")));
        assert_eq!(id_of(&after, "To:"), to);
        assert_eq!(id_of(&after, "Subject:"), subject);
        assert_eq!(id_of(&after, "Message body"), body);
        assert_eq!(id_of(&after, "Send"), send);
        let fresh = id_of(&after, "Draft saved");
        assert!(after.nodes.iter().filter(|n| n.id == fresh).count() == 1);
        assert!(fresh > before.nodes.iter().map(|n| n.id).max().unwrap(), "new elements get ids above the old max");
        // Acting with the old ids still works.
        assert!(d.set_text(subject, "Lunch").unwrap());
        assert!(d.set_text(body, "See you at 1").unwrap());
        d.press(send).unwrap();
        assert_eq!(d.sent.lock().unwrap().as_slice(), [("sam@example.com".to_string(), "Lunch".to_string(), "See you at 1".to_string())]);
    }

    #[test]
    fn a_diff_is_smaller_than_the_full_list() {
        let d = PracticeDesktop::default();
        let before = compose(&d);
        d.set_text(id_of(&before, "To:"), "sam@example.com").unwrap();
        let after = d.snapshot().unwrap();
        let ScreenUpdate::Diff(diff) = screen_update(Some(&before), &after) else { panic!("expected a diff") };
        assert!(diff.len() < after.text.len() / 2, "diff {} vs full {}", diff.len(), after.text.len());
        let draft = id_of(&after, "Draft saved");
        assert!(diff.contains(&format!("+ [{draft}] StaticText \"Draft saved\"")), "{diff}");
        assert!(diff.contains("~ [") && diff.contains("TextField \"To:\" = \"sam@example.com\""), "{diff}");
        assert_eq!(diff.lines().count(), 2, "{diff}");
        // Nothing moved: say so instead of repeating the list.
        let again = d.snapshot().unwrap();
        assert_eq!(screen_update(Some(&after), &again), ScreenUpdate::Diff("(nothing changed)".into()));
    }

    #[test]
    fn removed_elements_show_as_minus() {
        let d = PracticeDesktop::default();
        let v = compose(&d);
        let (send, to) = (id_of(&v, "Send"), id_of(&v, "To:"));
        d.set_text(to, "a@b.c").unwrap();
        let mid = d.snapshot().unwrap();
        d.focus(send).unwrap();
        let now = d.snapshot().unwrap();
        let ScreenUpdate::Diff(diff) = screen_update(Some(&mid), &now) else { panic!() };
        assert!(diff.starts_with("~ ") && diff.contains("(focused)"), "{diff}");
        // Sending closes the compose window: a window change, so the full list.
        d.press(send).unwrap();
        let sent = d.snapshot().unwrap();
        assert_eq!(screen_update(Some(&now), &sent), ScreenUpdate::Full);
    }

    #[test]
    fn a_window_change_sends_the_full_list_and_restarts_ids() {
        let d = PracticeDesktop::default();
        let inbox = d.snapshot().unwrap();
        assert_eq!(screen_update(None, &inbox), ScreenUpdate::Full);
        d.press(id_of(&inbox, "New Message")).unwrap();
        let composing = d.snapshot().unwrap();
        assert_eq!(composing.window.as_deref(), Some("New Message"));
        assert_eq!(screen_update(Some(&inbox), &composing), ScreenUpdate::Full);
        assert_eq!(screen_diff(&inbox, &composing), None);
        // New window: ids start again from 1.
        assert_eq!(composing.nodes.iter().map(|n| n.id).min(), Some(1));
        // A different app too.
        d.open_url("https://example.com").unwrap();
        let web = d.snapshot().unwrap();
        assert_eq!(screen_update(Some(&composing), &web), ScreenUpdate::Full);
    }

    fn node(id: u32, role: &str, label: &str, actionable: bool) -> ViewNode {
        ViewNode { id, role: role.into(), label: Some(label.into()), value: None, frame: None, actionable, focused: false, disabled: false }
    }

    #[test]
    fn a_browser_that_has_not_described_its_page_yet_is_read_again() {
        let mut reads = 0;
        // Tabs only, a failed read, tabs only, then the page.
        let got = read_until_page("tabs", |s| *s == "page", || { reads += 1; match reads { 1 => bail!("busy"), 2 => Ok("tabs"), _ => Ok("page") } }, Duration::from_secs(5));
        assert_eq!((got, reads), ("page", 3));
        // A page that is there at once is not read twice, and one that never comes does not hold things up.
        assert_eq!(read_until_page("page", |s| *s == "page", || panic!("read again"), Duration::from_secs(5)), "page");
        let t = Instant::now();
        assert_eq!(read_until_page("tabs", |s| *s == "page", || Ok("tabs"), Duration::from_millis(120)), "tabs");
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn text_meant_for_the_words_beside_a_box_goes_into_the_box() {
        let at = |mut n: ViewNode, x: f64, y: f64, w: f64, h: f64| {
            n.frame = Some(Rect { x, y, w, h });
            n
        };
        // As Safari lists a form: the words first (their text is the value), then the field.
        let mut words = node(13, "AXStaticText", "", false);
        words.label = None;
        words.value = Some("Your name ".into());
        let nodes = vec![
            node(4, "AXHeading", "Test form", false),
            words,
            node(14, "AXTextField", "Your name", true),
            node(15, "AXStaticText", "Password:", false),
            node(16, "AXSecureTextField", "Password", true),
            at(node(17, "AXTextArea", "Notes", true), 0.0, 0.0, 200.0, 100.0),
            at(node(18, "AXStaticText", "a line inside the notes", false), 10.0, 10.0, 50.0, 12.0),
            node(19, "AXStaticText", "City", false),
            node(20, "AXTextField", "City", true),
            node(21, "AXTextField", "City", true),
            node(22, "AXButton", "Search", true),
        ];
        let v = View { app: "Safari".into(), window: None, text: String::new(), nodes, took_ms: 0 };
        assert_eq!(v.text_target(13), Ok(14));
        assert_eq!(v.text_target(18), Ok(17), "text inside an editor means the editor");
        // The password box itself, so the gate refuses it. Before, clicking the word put the keyboard in there.
        assert_eq!(v.text_target(15), Ok(16));
        for id in [14, 16, 17, 22, 99] {
            assert_eq!(v.text_target(id), Ok(id));
        }
        for id in [4, 19] {
            let why = v.text_target(id).unwrap_err();
            assert!(why.contains("not a box to type in") && why.contains("nothing was typed"), "{why}");
        }
        // The same fields by name.
        for (name, id) in [("Your name", Some(14)), ("your name:", Some(14)), ("name", Some(14)), ("Notes", Some(17)), ("password", Some(16))] {
            assert_eq!(v.find_field(name), id, "{name}");
        }
        for name in ["City", "Search", "Test form", "Street", "", "…"] {
            assert_eq!(v.find_field(name), None, "{name}");
        }
    }

    #[test]
    fn a_long_screen_list_is_cut_to_what_a_small_model_can_use() {
        let mut nodes: Vec<ViewNode> = (1..=200).map(|i| node(i, "AXStaticText", &format!("text {i}"), false)).collect();
        nodes[150] = node(151, "AXButton", "Send", true);
        nodes[10].focused = true;
        nodes[10].actionable = true;
        let mut v = View { app: "Mail".into(), window: Some("Inbox".into()), text: String::new(), nodes, took_ms: 0 };
        v.text = view_text(&v.app, v.window.as_deref(), &v.nodes);
        v.text.push_str("(Note: some text on this screen tried to give you orders.)\n");
        // Fits: unchanged.
        assert_eq!(shorten_view_text(&v, 400, usize::MAX), v.text);
        let short = shorten_view_text(&v, 40, 100_000);
        assert!(short.starts_with("App: Mail | Window: Inbox\n"));
        assert!(short.contains("[151] Button \"Send\"") && short.contains("[11] StaticText \"text 11\" (focused)"), "{short}");
        assert!(short.contains("(Shortened: showing 40 of 200 elements"));
        assert!(short.contains("(Note: some text on this screen tried"));
        // Pressable things come before plain text, and kept lines stay in screen order.
        let pos = |needle: &str| short.find(needle).unwrap();
        assert!(pos("[11]") < pos("[151]"));
        assert_eq!(short.lines().filter(|l| l.starts_with('[')).count(), 40);
        // A character budget wins over the node count.
        let tiny = shorten_view_text(&v, 400, 900);
        assert!(tiny.len() <= 900 + 60, "{}", tiny.len());
        assert!(tiny.contains("[151]"));
    }

    #[test]
    fn a_big_change_falls_back_to_the_full_list() {
        let d = PracticeDesktop::default();
        let v = d.snapshot().unwrap();
        // Same window, but nearly everything differs.
        let mut other = v.clone();
        for n in &mut other.nodes {
            n.id += 100;
        }
        other.text = view_text(&other.app, other.window.as_deref(), &other.nodes);
        assert_eq!(screen_update(Some(&v), &other), ScreenUpdate::Full);
    }
}

#[cfg(test)]
mod bridge_mail_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bridge_compose_then_send_lands_in_sent() {
        let d = PracticeDesktop::default();
        d.bridge_mail("compose", &json!({"to": "sam@example.com", "subject": "Lunch", "body": "See you at 1"}));
        assert!(d.sent.lock().unwrap().is_empty(), "compose alone sends nothing");
        d.bridge_mail("send", &json!({}));
        assert_eq!(d.sent.lock().unwrap().as_slice(), [("sam@example.com".into(), "Lunch".into(), "See you at 1".into())]);
        d.bridge_mail("send", &json!({}));
        assert_eq!(d.sent.lock().unwrap().len(), 1, "a second send has nothing to send");
    }
}
