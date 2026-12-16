//! The drawing layer's brain: shapes the agent puts on the screen (circle,
//! arrow, label, bubble, highlight), the Show-vs-Do intent of a task, and the
//! tools that create them. Pure functions: the agent loop only emits the events
//! this module returns, and the overlay window (app/ui/overlay.js) draws them.
//!
//! All coordinates are global screen points, the same space Accessibility uses.

use crate::desktop::{View, ViewNode};
use crate::events::Event;
use mm_ax::Rect;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU32, Ordering};

pub const ACCENT: &str = "#1f63e0";
/// Answers shorter than this also appear as a bubble near the cursor.
pub const BUBBLE_MAX: usize = 140;
/// Drawings that nobody closes fade out by themselves after this long.
pub const DEFAULT_TTL_MS: u64 = 45_000;

pub const DRAW_TOOLS: &[&str] = &["draw_circle", "draw_arrow", "say_bubble", "label", "clear_drawings"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeIntent {
    Show,
    Do,
}

impl ModeIntent {
    pub fn as_str(self) -> &'static str {
        match self {
            ModeIntent::Show => "show",
            ModeIntent::Do => "do",
        }
    }
    pub fn parse(s: &str) -> Option<ModeIntent> {
        match s.trim().to_lowercase().as_str() {
            "show" => Some(ModeIntent::Show),
            "do" => Some(ModeIntent::Do),
            _ => None,
        }
    }
}

/// Instant rule: does the wording alone say "show me" or "do it"? `None` means
/// "ask the model" (it calls `set_mode_intent`; until then the task is Do).
pub fn detect_intent(task: &str) -> Option<ModeIntent> {
    const SHOW: &[&str] = &[
        "show me", "where is", "where are", "where s", "where do i", "where can i", "where would i", "how do i", "how can i",
        "how would i", "how to", "point to", "point at", "point out", "walk me through", "which button", "which one is", "help me find",
    ];
    const FILLER: &[&str] = &["hey", "hi", "ok", "okay", "marsmelo", "please", "pls", "so", "and", "can", "could", "you", "would", "just", "quickly", "now"];
    let words: Vec<String> = task
        .to_lowercase()
        .replace(['\u{2019}', '\''], " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    let lead: Vec<&str> = words.iter().map(String::as_str).skip_while(|w| FILLER.contains(w)).collect();
    // A show phrase must open the request: "open Mail and show me" is a Do.
    let head = lead.iter().take(4).copied().collect::<Vec<_>>().join(" ");
    if SHOW.iter().any(|p| head.starts_with(p)) {
        return Some(ModeIntent::Show);
    }
    // "Show me where..." with a leading filler word the list does not know.
    let early = lead.iter().take(7).copied().collect::<Vec<_>>().join(" ");
    if (early.contains("show me where") || early.contains("show me how") || early.contains("point to")) && !early.contains(" then ") {
        return Some(ModeIntent::Show);
    }
    None
}

/// What the model is told about drawing, and about Show mode when it applies.
pub fn prompt_note(intent: Option<ModeIntent>) -> String {
    let mut s = String::from(
        "\nPointing: draw_circle / draw_arrow / label take a `target` (the [id] of an element on the screen list) and put a \
shape on that exact control; say_bubble puts a short note near the cursor; clear_drawings wipes them. \
Use them to show where something is. When you cannot tell whether the person wants you to do the task or only show them \
how, call set_mode_intent once with \"show\" or \"do\".\n",
    );
    if intent == Some(ModeIntent::Show) {
        s.push_str(
            "\nThis task is in SHOW mode: the person wants to be shown, not have it done. Nothing you click or type will actually \
happen: press, click, set_text, type_text and key calls are turned into a circle and a bubble on the real control. \
Use draw_circle, label and say_bubble yourself, one control at a time, then call done.\n",
        );
    }
    s
}

static NEXT_ID: AtomicU32 = AtomicU32::new(1);
pub fn next_id() -> String {
    format!("d{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Bubble,
    Circle,
    Arrow,
    Label,
    Highlight,
}

/// One drawing. `x,y,w,h` is the target rectangle (a point has w = h = 0).
/// An arrow also carries `from` (its tail) and `to` (where the head stops, at the control's edge).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Shape {
    pub id: String,
    pub kind: ShapeKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: Option<String>,
    pub color: String,
    /// Fade out after this many milliseconds (None = the default).
    pub ttl_ms: Option<u64>,
    pub from: Option<(f64, f64)>,
    pub to: Option<(f64, f64)>,
}

impl Shape {
    pub fn new(kind: ShapeKind, r: Rect) -> Shape {
        Shape { id: next_id(), kind, x: r.x, y: r.y, w: r.w, h: r.h, text: None, color: ACCENT.into(), ttl_ms: None, from: None, to: None }
    }
    pub fn text(mut self, t: impl Into<String>) -> Shape {
        self.text = Some(t.into());
        self
    }
    pub fn event(&self) -> Event {
        Event::Draw { shape: serde_json::to_value(self).unwrap_or(Value::Null) }
    }
    pub fn rect(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.w, h: self.h }
    }
}

/// `target` may arrive as a number or a numeric string ("12", "[12]").
pub fn parse_target(args: &Value) -> Result<u32, String> {
    let t = &args["target"];
    let n = match t {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().trim_matches(|c| c == '[' || c == ']').parse::<u64>().ok(),
        _ => None,
    };
    n.and_then(|n| u32::try_from(n).ok()).ok_or_else(|| "`target` must be the [id] of an element on the screen list".to_string())
}

/// Resolve an Accessibility element id from the snapshot to its screen rectangle.
pub fn target_rect(view: &View, id: u32) -> Result<Rect, String> {
    let node = view.node(id).ok_or_else(|| format!("Element [{id}] is not on the current screen. Look at the screen list and use one of its ids."))?;
    node_rect(node).ok_or_else(|| format!("Element [{id}] has no position on screen. Pick another element or use find_on_screen."))
}

pub fn node_rect(n: &ViewNode) -> Option<Rect> {
    n.frame.filter(|f| f.w > 0.0 && f.h > 0.0 && f.x.is_finite() && f.y.is_finite())
}

/// The ellipse that circles `r`: a little larger than the control, never tiny.
pub fn circle_rect(r: Rect) -> Rect {
    let pad_x = (r.w * 0.22).max(10.0);
    let pad_y = (r.h * 0.45).max(10.0);
    Rect { x: r.x - pad_x, y: r.y - pad_y, w: (r.w + 2.0 * pad_x).max(36.0), h: (r.h + 2.0 * pad_y).max(36.0) }
}

/// Where an arrow's tail starts: up and to the left of the target when there is
/// room, else down and to the right, so it points at the control.
pub fn arrow_tail(r: Rect) -> (f64, f64) {
    let (cx, cy) = r.center();
    if r.x >= 150.0 && r.y >= 100.0 { (cx - 120.0 - r.w * 0.2, cy - 80.0 - r.h * 0.2) } else { (cx + 120.0 + r.w * 0.2, cy + 80.0 + r.h * 0.2) }
}

/// Where a line from `from` to the centre of `r` first touches `r` grown by `gap`.
pub fn edge_point(r: Rect, from: (f64, f64), gap: f64) -> (f64, f64) {
    let (cx, cy) = r.center();
    let (dx, dy) = (from.0 - cx, from.1 - cy);
    if dx == 0.0 && dy == 0.0 {
        return (cx, cy);
    }
    let (hw, hh) = (r.w / 2.0 + gap, r.h / 2.0 + gap);
    let t = (hw / dx.abs().max(1e-9)).min(hh / dy.abs().max(1e-9)).min(1.0);
    (cx + dx * t, cy + dy * t)
}

fn ttl_from(args: &Value) -> Option<u64> {
    args["ttl"].as_f64().filter(|t| *t > 0.0).map(|t| (t.min(600.0) * 1000.0) as u64)
}

fn color_from(args: &Value) -> Option<String> {
    args["color"].as_str().map(color_name_to_hex).filter(|c| !c.is_empty())
}

/// "red" -> "#e5484d"; "#1f63e0" stays; anything else is dropped.
pub fn color_name_to_hex(c: &str) -> String {
    match c.trim().to_lowercase().as_str() {
        "red" => "#e5484d".into(),
        "blue" => ACCENT.into(),
        "green" => "#18a058".into(),
        "orange" => "#f08c1a".into(),
        "purple" => "#7c4dff".into(),
        "navy" | "black" => "#0b2350".into(),
        h if h.len() == 7 && h.starts_with('#') && h[1..].chars().all(|c| c.is_ascii_hexdigit()) => h.to_string(),
        _ => String::new(),
    }
}

fn styled(mut s: Shape, args: &Value) -> Shape {
    s.ttl_ms = ttl_from(args);
    if let Some(c) = color_from(args) {
        s.color = c;
    }
    s
}

/// A bubble beside the cursor; without one it is placed at (-1, -1), which the
/// overlay reads as "top centre of the display with the front window".
pub fn bubble(text: &str, cursor: Option<(f64, f64)>) -> Shape {
    let (x, y) = cursor.unwrap_or((-1.0, -1.0));
    Shape::new(ShapeKind::Bubble, Rect { x, y, w: 0.0, h: 0.0 }).text(clip(text, 220))
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

/// A short answer also shown as a bubble near the cursor.
pub fn answer_bubble(text: &str, cursor: Option<(f64, f64)>) -> Option<Event> {
    let t = text.trim();
    (!t.is_empty() && t.chars().count() < BUBBLE_MAX).then(|| bubble(t, cursor).event())
}

/// The tools that only draw; nothing else is touched.
pub fn is_draw_tool(name: &str) -> bool {
    DRAW_TOOLS.contains(&name)
}

pub struct ToolOut {
    pub events: Vec<Event>,
    pub text: String,
}

/// Run a drawing tool against the current screen. `Err` is text for the model.
pub fn run_tool(name: &str, args: &Value, view: &View, cursor: Option<(f64, f64)>) -> Result<ToolOut, String> {
    let done = |events: Vec<Event>, text: &str| Ok(ToolOut { events, text: text.into() });
    match name {
        "draw_circle" => {
            let r = target_rect(view, parse_target(args)?)?;
            let kind = if args["style"].as_str() == Some("highlight") { ShapeKind::Highlight } else { ShapeKind::Circle };
            let shape = styled(Shape::new(kind, if kind == ShapeKind::Circle { circle_rect(r) } else { r }), args);
            let ev = shape.event();
            done(vec![ev], "circled")
        }
        "draw_arrow" => {
            let r = target_rect(view, parse_target(args)?)?;
            let tail = arrow_tail(r);
            let mut shape = styled(Shape::new(ShapeKind::Arrow, r), args);
            shape.from = Some(tail);
            shape.to = Some(edge_point(r, tail, 8.0));
            let ev = shape.event();
            done(vec![ev], "arrow drawn")
        }
        "label" => {
            let r = target_rect(view, parse_target(args)?)?;
            let text = args["text"].as_str().unwrap_or("").trim();
            if text.is_empty() {
                return Err("label needs `text`".into());
            }
            let shape = styled(Shape::new(ShapeKind::Label, r).text(clip(text, 80)), args);
            let ev = shape.event();
            done(vec![ev], "labelled")
        }
        "say_bubble" => {
            let text = args["text"].as_str().unwrap_or("").trim();
            if text.is_empty() {
                return Err("say_bubble needs `text`".into());
            }
            let shape = styled(bubble(text, cursor), args);
            let ev = shape.event();
            done(vec![ev], "bubble shown")
        }
        "clear_drawings" => done(vec![Event::DrawClear { id: None }], "cleared"),
        other => Err(format!("{other} is not a drawing tool")),
    }
}

/// Tools whose real effect is replaced by a drawing in Show mode.
pub fn show_converts(tool: &str) -> bool {
    matches!(tool, "press" | "click" | "click_at" | "set_text" | "type_text" | "key")
}

/// What Show mode draws instead of clicking or typing.
pub fn show_shapes(tool: &str, args: &Value, node: Option<&ViewNode>, cursor: Option<(f64, f64)>) -> Vec<Shape> {
    let label = node.and_then(|n| n.label.as_deref()).filter(|l| !l.is_empty());
    let target = node.and_then(node_rect);
    let say = match tool {
        "press" | "click" | "click_at" => match label {
            Some(l) => format!("Click “{}”", clip(l, 40)),
            None => "Click here".to_string(),
        },
        "set_text" => format!("Type “{}” here", clip(args["text"].as_str().unwrap_or(""), 40)),
        "type_text" => format!("Type “{}”", clip(args["text"].as_str().unwrap_or(""), 40)),
        "key" => format!("Press {}", pretty_combo(args["combo"].as_str().unwrap_or(""))),
        _ => String::new(),
    };
    let point = (tool == "click_at").then(|| (args["x"].as_f64().unwrap_or(0.0), args["y"].as_f64().unwrap_or(0.0)));
    let rect = target.or_else(|| point.map(|(x, y)| Rect { x: x - 14.0, y: y - 14.0, w: 28.0, h: 28.0 }));
    let mut out = vec![];
    match rect {
        Some(r) if tool != "key" && tool != "type_text" => {
            out.push(Shape::new(ShapeKind::Circle, circle_rect(r)));
            out.push(Shape::new(ShapeKind::Label, r).text(say));
        }
        _ => out.push(bubble(&say, cursor)),
    }
    out
}

/// "cmd+shift+t" -> "⌘⇧T".
pub fn pretty_combo(c: &str) -> String {
    let n = crate::tools::normalize_combo(c);
    n.split('+')
        .map(|p| match p {
            "cmd" => "⌘".to_string(),
            "shift" => "⇧".into(),
            "alt" => "⌥".into(),
            "ctrl" => "⌃".into(),
            "return" => "↩".into(),
            "esc" => "⎋".into(),
            "tab" => "⇥".into(),
            k => k.to_uppercase(),
        })
        .collect()
}

/// An instant command ("draw_clear", "draw_bigger", "draw_color:red") as an event.
pub fn instant_event(op: &str) -> Option<Event> {
    match op {
        "draw_clear" => Some(Event::DrawClear { id: None }),
        "draw_bigger" => Some(Event::DrawStyle { scale: Some(1.25), color: None }),
        "draw_smaller" => Some(Event::DrawStyle { scale: Some(0.8), color: None }),
        o => {
            let c = o.strip_prefix("draw_color:")?;
            let hex = color_name_to_hex(c);
            (!hex.is_empty()).then_some(Event::DrawStyle { scale: None, color: Some(hex) })
        }
    }
}

/// The tool specs (name, description, JSON schema) the model sees.
pub fn tool_specs() -> Vec<(&'static str, &'static str, Value)> {
    let target = json!({"type": "integer", "description": "the [id] of an element on the screen list"});
    let ttl = json!({"type": "number", "description": "seconds until it fades out (default 45)"});
    let color = json!({"type": "string", "description": "red, blue, green, orange or purple (default blue)"});
    vec![
        ("draw_circle", "Draw a hand-drawn circle around element [target] so the person sees where it is. style \"highlight\" fills it softly instead.",
         json!({"type": "object", "properties": {"target": target, "style": {"type": "string", "enum": ["circle", "highlight"]}, "color": color, "ttl": ttl}, "required": ["target"], "additionalProperties": false})),
        ("draw_arrow", "Draw a curved arrow pointing at element [target].",
         json!({"type": "object", "properties": {"target": target, "color": color, "ttl": ttl}, "required": ["target"], "additionalProperties": false})),
        ("label", "Put a short text label (a few words) next to element [target].",
         json!({"type": "object", "properties": {"target": target, "text": {"type": "string"}, "color": color, "ttl": ttl}, "required": ["target", "text"], "additionalProperties": false})),
        ("say_bubble", "Show a short speech bubble near the pointer: a tip or answer, one or two sentences.",
         json!({"type": "object", "properties": {"text": {"type": "string"}, "color": color, "ttl": ttl}, "required": ["text"], "additionalProperties": false})),
        ("clear_drawings", "Remove every circle, arrow, label and bubble you drew.",
         json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false})),
        ("set_mode_intent", "Say whether the person wants to be SHOWN how (point at things, nothing is clicked) or wants it DONE. Call once, early, only when the wording is unclear.",
         json!({"type": "object", "properties": {"intent": {"type": "string", "enum": ["show", "do"]}}, "required": ["intent"], "additionalProperties": false})),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, label: &str, f: Option<Rect>) -> ViewNode {
        ViewNode { id, role: "AXButton".into(), label: Some(label.into()), value: None, frame: f, actionable: true, focused: false, disabled: false }
    }
    fn view() -> View {
        View {
            app: "Mail".into(),
            window: None,
            text: String::new(),
            nodes: vec![
                node(1, "Send", Some(Rect { x: 600.0, y: 300.0, w: 80.0, h: 30.0 })),
                node(2, "Ghost", None),
                node(3, "Flat", Some(Rect { x: 10.0, y: 10.0, w: 0.0, h: 0.0 })),
            ],
            took_ms: 0,
        }
    }

    #[test]
    fn target_maps_to_the_elements_rect() {
        let v = view();
        let r = target_rect(&v, 1).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (600.0, 300.0, 80.0, 30.0));
        assert!(target_rect(&v, 2).unwrap_err().contains("no position"));
        assert!(target_rect(&v, 3).is_err());
        assert!(target_rect(&v, 99).unwrap_err().contains("not on the current screen"));
    }

    #[test]
    fn target_argument_forms() {
        assert_eq!(parse_target(&json!({"target": 7})), Ok(7));
        assert_eq!(parse_target(&json!({"target": "[12]"})), Ok(12));
        assert!(parse_target(&json!({"target": -1})).is_err());
        assert!(parse_target(&json!({})).is_err());
        assert!(parse_target(&json!({"target": 4294967297u64})).is_err());
    }

    #[test]
    fn circle_surrounds_the_control_on_the_right_display() {
        // A control on a second display to the left of the main one keeps its global coordinates.
        let r = Rect { x: -1500.0, y: 200.0, w: 100.0, h: 40.0 };
        let c = circle_rect(r);
        assert!(c.x < r.x && c.y < r.y && c.x + c.w > r.x + r.w && c.y + c.h > r.y + r.h);
        assert_eq!(circle_rect(Rect { x: 5.0, y: 5.0, w: 2.0, h: 2.0 }).w, 36.0);
    }

    #[test]
    fn arrow_tail_flips_when_there_is_no_room() {
        let near_corner = Rect { x: 20.0, y: 20.0, w: 40.0, h: 20.0 };
        let t = arrow_tail(near_corner);
        assert!(t.0 > near_corner.x && t.1 > near_corner.y);
        let roomy = Rect { x: 600.0, y: 400.0, w: 40.0, h: 20.0 };
        let t = arrow_tail(roomy);
        assert!(t.0 < roomy.x && t.1 < roomy.y);
        // The head stops at the control's edge, not inside it.
        let e = edge_point(roomy, t, 6.0);
        assert!(e.0 < roomy.x && e.1 <= roomy.center().1);
    }

    #[test]
    fn tools_build_events() {
        let v = view();
        let out = run_tool("draw_circle", &json!({"target": 1, "color": "red", "ttl": 5}), &v, None).unwrap();
        let Event::Draw { shape } = &out.events[0] else { panic!() };
        assert_eq!(shape["kind"], "circle");
        assert_eq!(shape["color"], "#e5484d");
        assert_eq!(shape["ttl_ms"], 5000);
        let out = run_tool("draw_arrow", &json!({"target": 1}), &v, None).unwrap();
        let Event::Draw { shape } = &out.events[0] else { panic!() };
        assert_eq!(shape["kind"], "arrow");
        assert!(shape["from"].is_array() && shape["to"].is_array());
        assert!(run_tool("label", &json!({"target": 1}), &v, None).is_err());
        let out = run_tool("label", &json!({"target": 1, "text": "Click to send"}), &v, None).unwrap();
        let Event::Draw { shape } = &out.events[0] else { panic!() };
        assert_eq!(shape["text"], "Click to send");
        let out = run_tool("say_bubble", &json!({"text": "Here"}), &v, Some((50.0, 60.0))).unwrap();
        let Event::Draw { shape } = &out.events[0] else { panic!() };
        assert_eq!((shape["x"].as_f64(), shape["y"].as_f64()), (Some(50.0), Some(60.0)));
        assert!(matches!(run_tool("clear_drawings", &json!({}), &v, None).unwrap().events[0], Event::DrawClear { id: None }));
        assert!(run_tool("draw_circle", &json!({"target": 2}), &v, None).is_err());
    }

    #[test]
    fn intent_rule() {
        use ModeIntent::*;
        for t in ["show me where the share button is", "Where is the Wi-Fi menu?", "how do I change the wallpaper", "point to the save button", "Hey Marsmelo, how do I turn on dark mode", "where's the trash", "please show me how to export a PDF"] {
            assert_eq!(detect_intent(t), Some(Show), "{t}");
        }
        for t in ["open mail and show me the inbox", "send an email to sam", "click the save button", "turn on dark mode", "what is the weather", "write how to guide in notes"] {
            assert_eq!(detect_intent(t), None, "{t}");
        }
        assert_eq!(ModeIntent::parse("SHOW"), Some(Show));
        assert_eq!(ModeIntent::parse("maybe"), None);
    }

    #[test]
    fn show_mode_converts_actions_to_drawings() {
        let v = view();
        let n = v.node(1);
        let s = show_shapes("press", &json!({"id": 1}), n, None);
        assert_eq!(s[0].kind, ShapeKind::Circle);
        assert_eq!(s[1].text.as_deref(), Some("Click “Send”"));
        let s = show_shapes("type_text", &json!({"text": "hello"}), None, Some((5.0, 6.0)));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, ShapeKind::Bubble);
        let s = show_shapes("key", &json!({"combo": "cmd+shift+t"}), None, None);
        assert_eq!(s[0].text.as_deref(), Some("Press ⇧⌘T"));
        let s = show_shapes("click_at", &json!({"x": 100.0, "y": 100.0}), None, None);
        assert_eq!(s[0].kind, ShapeKind::Circle);
        assert!(show_converts("press") && !show_converts("scroll") && !show_converts("open_app"));
    }

    #[test]
    fn short_answers_become_bubbles() {
        assert!(answer_bubble("It is 3 pm.", None).is_some());
        assert!(answer_bubble(&"x".repeat(140), None).is_none());
        assert!(answer_bubble("  ", None).is_none());
    }

    #[test]
    fn instant_ops() {
        assert!(matches!(instant_event("draw_clear"), Some(Event::DrawClear { .. })));
        assert!(matches!(instant_event("draw_bigger"), Some(Event::DrawStyle { scale: Some(s), .. }) if s > 1.0));
        assert!(matches!(instant_event("draw_color:red"), Some(Event::DrawStyle { color: Some(c), .. }) if c == "#e5484d"));
        assert!(instant_event("draw_color:plaid").is_none());
        assert!(instant_event("mute").is_none());
    }

    #[test]
    fn tool_schemas_are_valid_and_complete() {
        let specs = tool_specs();
        let names: Vec<_> = specs.iter().map(|s| s.0).collect();
        for t in DRAW_TOOLS {
            assert!(names.contains(t), "{t}");
        }
        assert!(names.contains(&"set_mode_intent"));
        for (n, d, p) in specs {
            assert!(!d.is_empty());
            assert_eq!(p["type"], "object", "{n}");
            assert_eq!(p["additionalProperties"], false, "{n}");
            for r in p["required"].as_array().unwrap() {
                assert!(p["properties"][r.as_str().unwrap()].is_object(), "{n} requires unknown {r}");
            }
        }
    }
}
