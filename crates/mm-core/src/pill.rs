//! Cursor pill: short live labels, where the pill sits next to the cursor,
//! and the pure policy for what gets spoken.

use serde_json::Value;

/// The longest text the pill shows.
pub const PILL_MAX: usize = 28;

/// Cut to at most `PILL_MAX` characters, ending in an ellipsis when cut.
pub fn clip(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= PILL_MAX {
        s
    } else {
        let mut t: String = s.chars().take(PILL_MAX - 1).collect();
        while t.ends_with(' ') {
            t.pop();
        }
        t.push('…');
        t
    }
}

/// Fit "Verb + target": the verb always survives, the target is clipped.
fn with_target(verb: &str, target: Option<&str>) -> String {
    match target.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            let room = PILL_MAX.saturating_sub(verb.chars().count() + 1);
            if room < 2 {
                return clip(verb);
            }
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let t = if t.chars().count() > room {
                let mut c: String = t.chars().take(room - 1).collect();
                while c.ends_with(' ') {
                    c.pop();
                }
                c.push('…');
                c
            } else {
                t
            };
            format!("{verb} {t}")
        }
        None => verb.to_string(),
    }
}

fn host(url: &str) -> String {
    let u = url.trim().trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    u.split(['/', '?', '#']).next().unwrap_or("").to_string()
}

/// Short label for the pill, from the tool and the element it works on:
/// "Clicking Send", "Typing in Subject", "Opening Spotify", "Scrolling".
pub fn pill_label(tool: &str, args: &Value, target: Option<&str>) -> String {
    let s = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
    match tool {
        "press" | "click" | "click_at" => with_target("Clicking", target),
        "set_text" => with_target("Typing in", target),
        "type_text" => "Typing…".into(),
        "key" => {
            let c = s("combo");
            if c.is_empty() { "Pressing keys".into() } else { with_target("Pressing", Some(&c)) }
        }
        "scroll" => "Scrolling".into(),
        "open_app" => with_target("Opening", Some(&s("name"))),
        "open_url" => with_target("Opening", Some(&host(&s("url")))),
        "wait" => "Waiting…".into(),
        "find_on_screen" => "Looking…".into(),
        "say" => "Working…".into(),
        "remember" => "Remembering".into(),
        "ask_user" => "Asking you".into(),
        "done" => "Done".into(),
        "delegate" => with_target("Handing to", Some(&s("agent"))),
        "bridge" => clip(&mm_bridge::pill(args)),
        "repeat" => "Repeating".into(),
        "watch" => "Setting up a watch".into(),
        other => clip(&format!("Using {}", other.replace('_', " "))),
    }
}

/// "Sending", "Deleting"… for the countdown pill, from the reason the risk
/// check gave ("This will send: \"Send\"", "This shortcut usually sends a message").
pub fn confirm_action(reason: &str) -> String {
    let r = reason.trim();
    let word = if let Some(rest) = r.strip_prefix("This will ") {
        rest.split(':').next().unwrap_or("").trim().to_lowercase()
    } else if r.contains("sends") {
        "send".into()
    } else if r.contains("deletes") {
        "delete".into()
    } else if r.contains("quits") {
        "quit".into()
    } else if r.contains("coding agent") {
        "hand off".into()
    } else {
        String::new()
    };
    if word.is_empty() {
        return "Going ahead".into();
    }
    let mut parts = word.splitn(2, ' ');
    let first = parts.next().unwrap_or("");
    let rest = parts.next();
    let ing = gerund(first);
    let mut out = ing;
    if let Some(r) = rest {
        out.push(' ');
        out.push_str(r);
    }
    let mut c = out.chars();
    match c.next() {
        Some(f) => clip(&(f.to_uppercase().collect::<String>() + c.as_str())),
        None => "Going ahead".into(),
    }
}

fn gerund(v: &str) -> String {
    match v {
        "quit" => "quitting".into(),
        "hand" => "handing".into(),
        "pay" => "paying".into(),
        "buy" => "buying".into(),
        "order" => "ordering".into(),
        "post" => "posting".into(),
        "submit" => "submitting".into(),
        "transfer" => "transferring".into(),
        "format" => "formatting".into(),
        "sign" => "signing".into(),
        "log" => "logging".into(),
        v if v.ends_with("ie") => format!("{}ying", &v[..v.len() - 2]),
        v if v.ends_with('e') => format!("{}ing", &v[..v.len() - 1]),
        v => format!("{v}ing"),
    }
}

/// Where the pill goes, in screen points. It sits bottom-right of the cursor
/// and flips to the left and/or above when it would run off the screen.
/// Returns the top-left corner.
pub fn pill_origin(cursor: (f64, f64), pill: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    const DX: f64 = 18.0;
    const DY: f64 = 22.0;
    const EDGE: f64 = 6.0;
    let mut x = cursor.0 + DX;
    let mut y = cursor.1 + DY;
    if x + pill.0 > screen.0 - EDGE {
        x = cursor.0 - DX - pill.0 + 6.0;
    }
    if y + pill.1 > screen.1 - EDGE {
        y = cursor.1 - 10.0 - pill.1;
    }
    (x.clamp(EDGE, (screen.0 - pill.0 - EDGE).max(EDGE)), y.clamp(EDGE, (screen.1 - pill.1 - EDGE).max(EDGE)))
}

/// Transparent padding around the command bar's card (points), so its shadow is
/// never cut off by the window edge.
pub const BAR_PAD: f64 = 36.0;
/// Width of the command bar's visible card (points).
pub const BAR_CARD_W: f64 = 640.0;

/// A rectangle on the desktop: x, y, width, height (points).
pub type Rect = (f64, f64, f64, f64);

/// Default spot of the command bar window: card centred, a fifth down the monitor.
pub fn default_bar_origin(monitor: Rect, win_w: f64) -> (f64, f64) {
    (monitor.0 + (monitor.2 - win_w) / 2.0, monitor.1 + monitor.3 * 0.22 - BAR_PAD)
}

/// Keep the bar's card (the window minus its padding) fully on the monitor and
/// below the menu bar. `pos` is the window's top-left.
pub fn clamp_bar_origin(pos: (f64, f64), win: (f64, f64), monitor: Rect) -> (f64, f64) {
    const MENU: f64 = 30.0;
    const EDGE: f64 = 8.0;
    let (mx, my, mw, mh) = monitor;
    let min_x = mx + EDGE - BAR_PAD;
    let max_x = (mx + mw - win.0 + BAR_PAD - EDGE).max(min_x);
    let min_y = my + MENU - BAR_PAD;
    let max_y = (my + mh - win.1 + BAR_PAD - EDGE).max(min_y);
    (pos.0.clamp(min_x, max_x), pos.1.clamp(min_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn labels_are_short_and_readable() {
        assert_eq!(pill_label("press", &json!({}), Some("Send")), "Clicking Send");
        assert_eq!(pill_label("set_text", &json!({}), Some("Subject")), "Typing in Subject");
        assert_eq!(pill_label("type_text", &json!({"text": "hello"}), None), "Typing…");
        assert_eq!(pill_label("scroll", &json!({"direction": "down"}), None), "Scrolling");
        assert_eq!(pill_label("open_app", &json!({"name": "Spotify"}), None), "Opening Spotify");
        assert_eq!(pill_label("open_url", &json!({"url": "https://www.apple.com/mac?x=1"}), None), "Opening apple.com");
        assert_eq!(pill_label("click", &json!({}), None), "Clicking");
        assert_eq!(pill_label("done", &json!({}), None), "Done");
    }

    #[test]
    fn labels_never_exceed_the_limit() {
        let long = "A very long button title that goes on and on forever";
        for tool in ["press", "click", "click_at", "set_text", "open_app", "key", "delegate", "some_tool_with_a_long_name_here"] {
            let l = pill_label(tool, &json!({"name": long, "combo": long, "agent": long}), Some(long));
            assert!(l.chars().count() <= PILL_MAX, "{tool}: {l}");
        }
        assert!(pill_label("press", &json!({}), Some(long)).starts_with("Clicking A very"));
        assert!(pill_label("press", &json!({}), Some(long)).ends_with('…'));
        assert_eq!(clip("  a   b "), "a b");
    }

    #[test]
    fn confirm_actions() {
        assert_eq!(confirm_action("This will send: \"Send\""), "Sending");
        assert_eq!(confirm_action("This will delete: \"Delete\""), "Deleting");
        assert_eq!(confirm_action("This will sign out: \"Sign out\""), "Signing out");
        assert_eq!(confirm_action("This will reply all: \"Reply All\""), "Replying all");
        assert_eq!(confirm_action("This will pay: \"Pay\""), "Paying");
        assert_eq!(confirm_action("This shortcut usually sends a message"), "Sending");
        assert_eq!(confirm_action("This quits the app"), "Quitting");
        assert_eq!(confirm_action("something else"), "Going ahead");
    }

    #[test]
    fn pill_sits_bottom_right_and_flips_at_edges() {
        let pill = (160.0, 30.0);
        let screen = (1440.0, 900.0);
        assert_eq!(pill_origin((100.0, 100.0), pill, screen), (118.0, 122.0));
        let (x, _) = pill_origin((1400.0, 100.0), pill, screen);
        assert!(x + pill.0 <= screen.0, "flipped left: {x}");
        assert!(x < 1400.0);
        let (_, y) = pill_origin((100.0, 880.0), pill, screen);
        assert!(y + pill.1 <= screen.1 && y < 880.0, "flipped up: {y}");
        let (x, y) = pill_origin((1439.0, 899.0), pill, screen);
        assert!(x >= 0.0 && y >= 0.0 && x + pill.0 <= screen.0 && y + pill.1 <= screen.1);
        // Off-screen cursor (hidden) still gives an on-screen spot.
        let (x, y) = pill_origin((-100.0, -100.0), pill, screen);
        assert!(x >= 0.0 && y >= 0.0);
    }

    #[test]
    fn bar_default_spot_and_clamping() {
        let mon = (0.0, 0.0, 1512.0, 982.0);
        let win = (BAR_CARD_W + 2.0 * BAR_PAD, 100.0);
        let (x, y) = default_bar_origin(mon, win.0);
        assert!((x + win.0 / 2.0 - 756.0).abs() < 0.01, "centred: {x}");
        assert!(y > 100.0 && y < 300.0);
        // A remembered spot that is now off-screen (monitor unplugged) is pulled back in.
        let (x, y) = clamp_bar_origin((5000.0, 5000.0), win, mon);
        assert!(x + win.0 - BAR_PAD <= mon.2 && y + win.1 - BAR_PAD <= mon.3, "{x},{y}");
        let (x, y) = clamp_bar_origin((-900.0, -900.0), win, mon);
        assert!(x + BAR_PAD >= 0.0 && y + BAR_PAD >= 24.0, "{x},{y}");
        // A spot that is already fine is kept.
        assert_eq!(clamp_bar_origin((300.0, 200.0), win, mon), (300.0, 200.0));
        // A second monitor to the right keeps its own offsets.
        let mon2 = (1512.0, 0.0, 1920.0, 1080.0);
        assert_eq!(clamp_bar_origin((2000.0, 300.0), win, mon2), (2000.0, 300.0));
    }
}
