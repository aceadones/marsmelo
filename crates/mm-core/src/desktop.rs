//! The desktop the agent acts on. `MacDesktop` is the real Mac
//! (Accessibility + synthetic input). `PracticeDesktop` is a pretend screen
//! for demos, tests and running before permissions are granted.

use anyhow::{Result, anyhow, bail};
use mm_ax::Rect;
use mm_input::{Button, MouseSpeed};
use serde::Serialize;
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub struct ViewNode {
    pub id: u32,
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub frame: Option<Rect>,
    pub actionable: bool,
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
}

/// Everything the agent loop needs from a computer. All calls are blocking;
/// the loop runs them on a blocking thread.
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
    /// Label of whatever is at a screen point (for safety checks on raw clicks).
    fn label_at(&self, _x: f64, _y: f64) -> Option<String> {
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

pub fn request_permissions() -> Permissions {
    mm_ax::is_trusted(true);
    if !mm_capture::screen_recording_allowed() {
        mm_capture::request_screen_recording();
    }
    permissions()
}

// ---------------------------------------------------------------- real Mac

#[derive(Default)]
pub struct MacDesktop {
    last: Mutex<Option<mm_ax::Snapshot>>,
    watch: mm_input::TakeoverWatch,
}

impl MacDesktop {
    fn with_el<T>(&self, id: u32, f: impl FnOnce(&mm_ax::Node, &mm_ax::Element) -> Result<T>) -> Result<T> {
        let guard = self.last.lock().unwrap();
        let snap = guard.as_ref().ok_or_else(|| anyhow!("no screen snapshot yet"))?;
        let (node, el) = snap.node(id).ok_or_else(|| anyhow!("element [{id}] is not on the current screen"))?;
        f(node, el)
    }
}

/// Our own process id, so the snapshot never reads Marsmelo's windows.
fn own_pid() -> i32 {
    std::process::id() as i32
}

impl Desktop for MacDesktop {
    fn kind(&self) -> &'static str {
        "mac"
    }

    fn snapshot(&self) -> Result<View> {
        if !mm_ax::is_trusted(false) {
            bail!("Marsmelo needs the Accessibility permission (System Settings → Privacy & Security → Accessibility)");
        }
        let (pid, _) = mm_ax::focused_app()?;
        let target = if pid == own_pid() { last_other_app().unwrap_or(pid) } else { pid };
        if target != own_pid() {
            remember_other_app(target);
        }
        let snap = mm_ax::snapshot(Some(target), &Default::default())?;
        let view = View {
            app: snap.app.clone(),
            window: snap.window.clone(),
            text: snap.to_prompt(),
            nodes: snap
                .nodes
                .iter()
                .map(|n| ViewNode {
                    id: n.id,
                    role: n.role.clone(),
                    label: n.label.clone(),
                    value: n.value.clone(),
                    frame: n.frame,
                    actionable: n.actionable,
                })
                .collect(),
            took_ms: snap.took_ms,
        };
        *self.last.lock().unwrap() = Some(snap);
        Ok(view)
    }

    fn press(&self, id: u32) -> Result<bool> {
        self.with_el(id, |_, el| mm_ax::press(el))
    }

    fn set_text(&self, id: u32, text: &str) -> Result<bool> {
        self.with_el(id, |_, el| mm_ax::set_value(el, text))
    }

    fn focus(&self, id: u32) -> Result<()> {
        self.with_el(id, |_, el| mm_ax::focus(el))
    }

    fn move_mouse(&self, x: f64, y: f64, speed: MouseSpeed, on_step: &mut dyn FnMut(f64, f64)) -> Result<()> {
        mm_input::glide_to(x, y, speed, on_step)
    }

    fn click(&self, x: f64, y: f64, button: Button, count: u32) -> Result<()> {
        mm_input::click(x, y, button, count)
    }

    fn type_text(&self, text: &str) -> Result<()> {
        bring_target_front();
        mm_input::type_text(text, None)
    }

    fn key(&self, combo: &str) -> Result<()> {
        bring_target_front();
        mm_input::key_combo(combo)
    }

    fn scroll(&self, dx: i32, dy: i32) -> Result<()> {
        mm_input::scroll(dx, dy)
    }

    fn open_app(&self, name: &str) -> Result<()> {
        mm_input::open_app(name)?;
        std::thread::sleep(std::time::Duration::from_millis(700));
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<()> {
        mm_input::open_url(url)?;
        std::thread::sleep(std::time::Duration::from_millis(900));
        Ok(())
    }

    fn mouse(&self) -> Option<(f64, f64)> {
        mm_input::mouse_location().ok()
    }

    fn label_at(&self, x: f64, y: f64) -> Option<String> {
        mm_ax::element_at(x, y).and_then(|(_, l)| l)
    }

    fn user_moved(&self) -> bool {
        self.watch.user_moved()
    }

    fn reset_takeover(&self) {
        self.watch.reset();
    }

    fn screenshot(&self) -> Result<(String, Rect, (u32, u32))> {
        let frame = self
            .last
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.window_frame)
            .unwrap_or_else(|| {
                let (w, h) = mm_capture::main_display_size().unwrap_or((1512.0, 982.0));
                Rect { x: 0.0, y: 0.0, w, h }
            });
        let shot = mm_capture::capture_region(frame.x, frame.y, frame.w, frame.h, 1280)?;
        Ok((shot.data_url(), frame, (shot.px_w, shot.px_h)))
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
    pub log: Mutex<Vec<String>>,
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
    focused: Option<u32>,
    mouse: (f64, f64),
}

impl Default for PracticeDesktop {
    fn default() -> Self {
        PracticeDesktop {
            state: Mutex::new(PracticeState { app: "Mail".into(), mouse: (700.0, 500.0), ..Default::default() }),
            log: Mutex::new(vec![]),
        }
    }
}

impl PracticeDesktop {
    fn nodes(&self, s: &PracticeState) -> Vec<ViewNode> {
        let n = |id, role: &str, label: &str, value: Option<String>, x, y, w, h| ViewNode {
            id,
            role: role.into(),
            label: Some(label.into()),
            value,
            frame: Some(Rect { x, y, w, h }),
            actionable: role != "AXStaticText",
        };
        if let Some(url) = &s.url {
            return vec![
                n(1, "AXTextField", "Address and search bar", Some(url.clone()), 360.0, 92.0, 720.0, 30.0),
                n(2, "AXStaticText", "Page loaded", Some(url.clone()), 380.0, 300.0, 600.0, 40.0),
            ];
        }
        let mut v = vec![
            n(1, "AXButton", "New Message", None, 250.0, 120.0, 90.0, 28.0),
            n(2, "AXSearchField", "Search", None, 1000.0, 120.0, 220.0, 28.0),
            n(3, "AXRow", "Inbox — Weekly update from Riya", None, 240.0, 200.0, 420.0, 54.0),
            n(4, "AXRow", "Inbox — Invoice December", None, 240.0, 256.0, 420.0, 54.0),
        ];
        if s.compose_open {
            v.extend([
                n(5, "AXTextField", "To:", Some(s.to.clone()), 720.0, 210.0, 480.0, 26.0),
                n(6, "AXTextField", "Subject:", Some(s.subject.clone()), 720.0, 244.0, 480.0, 26.0),
                n(7, "AXTextArea", "Message body", Some(s.body.clone()), 720.0, 290.0, 480.0, 260.0),
                n(8, "AXButton", "Send", None, 1150.0, 170.0, 60.0, 28.0),
            ]);
        }
        if s.sent {
            v.push(n(9, "AXStaticText", "Message sent", None, 720.0, 580.0, 200.0, 24.0));
        }
        v
    }

    fn note(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }
}

fn view_text(app: &str, window: &str, nodes: &[ViewNode]) -> String {
    let mut out = format!("App: {app} | Window: {window}\n");
    for n in nodes {
        let role = n.role.strip_prefix("AX").unwrap_or(&n.role);
        let mut line = format!("[{}] {role}", n.id);
        if let Some(l) = &n.label {
            line.push_str(&format!(" \"{l}\""));
        }
        if let Some(v) = n.value.as_ref().filter(|v| !v.is_empty()) {
            line.push_str(&format!(" = \"{v}\""));
        }
        if !n.actionable {
            line.push_str(" (text)");
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

impl Desktop for PracticeDesktop {
    fn kind(&self) -> &'static str {
        "practice"
    }

    fn snapshot(&self) -> Result<View> {
        let s = self.state.lock().unwrap();
        let nodes = self.nodes(&s);
        let window = if s.url.is_some() { "Safari" } else if s.compose_open { "New Message" } else { "Inbox" };
        let app = if s.url.is_some() { "Safari" } else { s.app.as_str() };
        Ok(View { app: app.into(), window: Some(window.into()), text: view_text(app, window, &nodes), nodes, took_ms: 3 })
    }

    fn press(&self, id: u32) -> Result<bool> {
        let mut s = self.state.lock().unwrap();
        let label = self.nodes(&s).into_iter().find(|n| n.id == id).and_then(|n| n.label);
        let Some(label) = label else { bail!("element [{id}] is not on the current screen") };
        match label.as_str() {
            "New Message" => s.compose_open = true,
            "Send" => {
                s.sent = true;
                s.compose_open = false;
            }
            _ => s.focused = Some(id),
        }
        drop(s);
        self.note(format!("press {label}"));
        Ok(true)
    }

    fn set_text(&self, id: u32, text: &str) -> Result<bool> {
        let mut s = self.state.lock().unwrap();
        match id {
            5 if s.compose_open => s.to = text.into(),
            6 if s.compose_open => s.subject = text.into(),
            7 if s.compose_open => s.body = text.into(),
            1 if s.url.is_some() => s.url = Some(text.into()),
            _ => return Ok(false),
        }
        drop(s);
        self.note(format!("set [{id}] = {text}"));
        Ok(true)
    }

    fn focus(&self, id: u32) -> Result<()> {
        self.state.lock().unwrap().focused = Some(id);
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
        match hit {
            Some(n) => {
                self.press(n.id)?;
            }
            None => self.note(format!("click {x:.0},{y:.0}")),
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        match s.focused {
            Some(5) => s.to.push_str(text),
            Some(6) => s.subject.push_str(text),
            Some(7) => s.body.push_str(text),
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

    fn user_moved(&self) -> bool {
        false
    }

    fn reset_takeover(&self) {}

    fn screenshot(&self) -> Result<(String, Rect, (u32, u32))> {
        Err(anyhow!("screenshots are not available in practice mode"))
    }
}
