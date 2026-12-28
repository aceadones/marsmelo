//! mm-input: synthetic mouse and keyboard, plus "is the user moving the mouse?".
//!
//! Every event Marsmelo posts is tagged with a marker in the event's user-data
//! field (macOS) or extra-info field (Windows), so takeover detection can tell
//! Marsmelo's moves from the person's.
//!
//! The pointer path, the glide and the takeover rule are shared; posting the events is
//! `mac.rs` (CGEvent) or `win.rs` (SendInput). Coordinates are in points on both.

pub mod system;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;
mod winkeys;

#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use win as platform;
#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("mm-input supports macOS and Windows only");

pub use platform::{
    click, click_to_pid, default_browser, idle_seconds, key_combo, key_combo_to_pid, mouse_location, open_app, open_app_quietly, scroll, scroll_to_pid, type_text,
    type_text_to_pid,
};
#[cfg(target_os = "macos")]
pub use mac::{keycode, parse_combo};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Marker written into EVENT_SOURCE_USER_DATA on Marsmelo's own events.
pub const MARSMELO_EVENT_TAG: i64 = 0x4D4152534D454C; // "MARSMEL"

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MouseSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
    Instant,
}

impl MouseSpeed {
    fn glide_ms(self, distance: f64) -> u64 {
        let base = match self {
            MouseSpeed::Slow => 520.0,
            MouseSpeed::Normal => 260.0,
            MouseSpeed::Fast => 110.0,
            MouseSpeed::Instant => 0.0,
        };
        if base == 0.0 { 0 } else { (base * (0.45 + (distance / 1400.0).min(1.0) * 0.55)) as u64 }
    }
}

static LAST_POST_MS: AtomicU64 = AtomicU64::new(0);
static LAST_SET_POS: Mutex<Option<(f64, f64)>> = Mutex::new(None);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Text in pieces of at most `max` UTF-16 units, with every line break on its own (it becomes a
/// Return key) and no emoji cut in half: half of one is not a character any app can show.
/// (Windows takes the halves one after the other, so only the Mac needs this.)
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn text_pieces(text: &str, max: usize) -> Vec<String> {
    let (mut out, mut cur, mut units) = (Vec::new(), String::new(), 0);
    for c in text.replace("\r\n", "\n").chars() {
        if c == '\n' || c == '\r' || (units > 0 && units + c.len_utf16() > max) {
            if units > 0 {
                out.push(std::mem::take(&mut cur));
            }
            units = 0;
        }
        if c == '\n' || c == '\r' {
            out.push("\n".into());
        } else {
            cur.push(c);
            units += c.len_utf16();
        }
    }
    if units > 0 {
        out.push(cur);
    }
    out
}

/// Remember that Marsmelo just posted an event (so a moving pointer is not mistaken for the person).
pub(crate) fn mark_posted() {
    LAST_POST_MS.store(now_ms(), Ordering::Relaxed);
}

/// When Marsmelo itself last pressed Esc for a task.
static OWN_ESC_MS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn mark_own_esc() {
    OWN_ESC_MS.store(now_ms(), Ordering::Relaxed);
}

/// Two presses of Esc this close together mean "stop".
const ESC_ESC_MS: u64 = 600;
/// An Esc seen this soon after our own is ours.
const OWN_ESC_GRACE_MS: u64 = 150;

/// Notices the person pressing Esc twice, whichever app is in front. It only reads whether that
/// one key is down; it sees no other key and takes nothing away from the app in front.
#[derive(Default)]
pub struct EscEsc {
    down: bool,
    last: Option<u64>,
}

impl EscEsc {
    /// Call every 15 to 25 ms while a task runs. True once per double press.
    pub fn poll(&mut self) -> bool {
        let now = now_ms();
        let own = now.saturating_sub(OWN_ESC_MS.load(Ordering::Relaxed)) < OWN_ESC_GRACE_MS;
        self.feed(now, platform::escape_down(), own)
    }

    fn feed(&mut self, now: u64, down: bool, own: bool) -> bool {
        let pressed = down && !self.down;
        self.down = down;
        if !pressed || own {
            return false;
        }
        if self.last.is_some_and(|l| now.saturating_sub(l) <= ESC_ESC_MS) {
            self.last = None;
            return true;
        }
        self.last = Some(now);
        false
    }
}

fn move_raw(x: f64, y: f64) -> Result<()> {
    platform::move_pointer(x, y)?;
    // The system keeps the pointer on a display, so a target that is partly off the screen
    // ends up at the edge. Remember that spot, or the person seems to have moved the mouse.
    *LAST_SET_POS.lock().unwrap() = Some(nearest_on(&platform::displays(), x, y));
    Ok(())
}

/// The point of these displays (x, y, width, height) closest to (x, y); the point itself when none are known.
fn nearest_on(displays: &[(f64, f64, f64, f64)], x: f64, y: f64) -> (f64, f64) {
    displays
        .iter()
        .map(|&(dx, dy, w, h)| (x.clamp(dx, dx + (w - 1.0).max(0.0)), y.clamp(dy, dy + (h - 1.0).max(0.0))))
        .min_by(|a, b| {
            let far = |p: &(f64, f64)| (p.0 - x).powi(2) + (p.1 - y).powi(2);
            far(a).total_cmp(&far(b))
        })
        .unwrap_or((x, y))
}

/// Ease-in-out glide from the current spot to (x, y). `on_step` gets each
/// intermediate point (used to draw Marsmelo's own cursor in the overlay).
pub fn glide_to(x: f64, y: f64, speed: MouseSpeed, mut on_step: impl FnMut(f64, f64)) -> Result<()> {
    let (sx, sy) = mouse_location().unwrap_or((x, y));
    let dist = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
    let total = speed.glide_ms(dist);
    if total < 16 || dist < 3.0 {
        on_step(x, y);
        return move_raw(x, y);
    }
    let steps = (total / 8).max(4);
    let start = Instant::now();
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
        // A slight arc so it reads as a hand, not a teleport.
        let arc = (std::f64::consts::PI * t).sin() * (dist * 0.04).min(28.0);
        let px = sx + (x - sx) * e;
        let py = sy + (y - sy) * e - arc;
        on_step(px, py);
        move_raw(px, py)?;
        let target = Duration::from_millis(total * i / steps);
        if let Some(rest) = target.checked_sub(start.elapsed()) {
            sleep(rest);
        }
    }
    on_step(x, y);
    move_raw(x, y)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
}

/// Detects the person taking over: the real pointer moved away from where
/// Marsmelo last put it, while Marsmelo was not posting.
pub struct TakeoverWatch {
    tolerance: f64,
}

impl Default for TakeoverWatch {
    fn default() -> Self {
        // Resting a hand on the trackpad or bumping the mouse while talking is not
        // taking over, so it must not skip the step the run was about to do.
        TakeoverWatch { tolerance: 24.0 }
    }
}

impl TakeoverWatch {
    /// Forget the last position (call at the start of a run).
    pub fn reset(&self) {
        *LAST_SET_POS.lock().unwrap() = mouse_location().ok();
    }

    pub fn user_moved(&self) -> bool {
        let since_post = now_ms().saturating_sub(LAST_POST_MS.load(Ordering::Relaxed));
        if since_post < 120 {
            return false;
        }
        let Some((lx, ly)) = *LAST_SET_POS.lock().unwrap() else { return false };
        match mouse_location() {
            Ok((x, y)) => ((x - lx).powi(2) + (y - ly).powi(2)).sqrt() > self.tolerance,
            Err(_) => false,
        }
    }
}

/// Show a folder or file with the system's file manager (Finder, File Explorer).
pub fn open_path(path: &std::path::Path) -> Result<()> {
    platform::open_target(&path.to_string_lossy())
}

/// Open one of the operating system's own settings pages (`ms-settings:...`, Windows only).
pub fn open_system_page(uri: &str) -> Result<()> {
    if !uri.starts_with("ms-settings:") {
        return Err(anyhow::anyhow!("only Windows settings pages can be opened this way"));
    }
    platform::open_target(uri)
}

pub fn open_url(url: &str) -> Result<()> {
    openable(url)?;
    platform::open_target(url)
}

/// [`open_url`] without bringing the browser to the front.
pub fn open_url_quietly(url: &str) -> Result<()> {
    openable(url)?;
    platform::open_target_quietly(url)
}

fn openable(url: &str) -> Result<()> {
    if ["http://", "https://", "mailto:"].iter().any(|s| url.starts_with(s)) {
        return Ok(());
    }
    Err(anyhow::anyhow!("only http(s) and mailto links can be opened"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_keeps_emoji_whole_and_line_breaks_apart() {
        // The old pieces were 16 units whatever was in them: this emoji sits on units 16 and 17.
        let t = "see you at noon😀 ok";
        assert_eq!(t.encode_utf16().take(16).last(), Some(0xD83D));
        assert_eq!(text_pieces(t, 16), ["see you at noon", "😀 ok"]);
        assert_eq!(text_pieces("a😀b", 1), ["a", "😀", "b"]);
        // "Use a line break for Return": each one is a key press, wherever it stands.
        assert_eq!(text_pieces("ls\npwd\r\n", 16), ["ls", "\n", "pwd", "\n"]);
        assert_eq!(text_pieces("", 16), Vec::<String>::new());
        let long = "héllo wörld, ".repeat(20);
        assert_eq!(text_pieces(&long, 16).concat(), long);
        assert!(text_pieces(&long, 16).iter().all(|p| p.encode_utf16().count() <= 16));
    }

    /// Presses at these times (key down 60 ms each), polled every 20 ms: when does it say stop?
    fn stops(presses: &[u64], own: &[u64]) -> Vec<u64> {
        let mut e = EscEsc::default();
        (0..3000).step_by(20).filter(|&t| {
            let held = |at: &[u64]| at.iter().any(|p| (*p..*p + 60).contains(&t));
            let ours = own.iter().any(|p| t >= *p && t - p < OWN_ESC_GRACE_MS);
            e.feed(t, held(presses) || held(own), ours)
        }).collect()
    }

    #[test]
    fn esc_esc_is_two_quick_presses_by_the_person() {
        assert_eq!(stops(&[100, 400], &[]), vec![400]);
        assert!(stops(&[100], &[]).is_empty(), "one press closes a menu, nothing more");
        assert!(stops(&[100, 900], &[]).is_empty(), "too far apart");
        assert_eq!(stops(&[100, 900, 1200], &[]), vec![1200]);
        assert_eq!(stops(&[100, 300, 500], &[]), vec![300], "a third press is a new start");
        assert_eq!(stops(&[100, 300, 500, 700], &[]).len(), 2);
    }

    #[test]
    fn marsmelos_own_esc_never_counts() {
        assert!(stops(&[], &[100, 300]).is_empty());
        assert!(stops(&[400], &[100]).is_empty(), "ours, then one of theirs");
        assert_eq!(stops(&[400, 700], &[100]), vec![700]);
    }

    #[test]
    fn a_held_key_is_one_press() {
        let mut e = EscEsc::default();
        assert!(!(0..1000).step_by(20).any(|t| e.feed(t, true, false)));
    }

    #[test]
    fn a_target_off_the_screen_is_remembered_where_the_pointer_really_stops() {
        let two = [(0.0, 0.0, 1512.0, 982.0), (1512.0, -200.0, 1920.0, 1080.0)];
        assert_eq!(nearest_on(&two, 700.0, 500.0), (700.0, 500.0));
        assert_eq!(nearest_on(&two, 700.0, 1100.0), (700.0, 981.0), "below the main display");
        assert_eq!(nearest_on(&two, 4000.0, 100.0), (3431.0, 100.0), "right of the second one");
        assert_eq!(nearest_on(&two, 1600.0, -100.0), (1600.0, -100.0), "on the second one");
        assert_eq!(nearest_on(&[], 9000.0, 9000.0), (9000.0, 9000.0), "displays unknown: as asked");
    }

    #[test]
    fn glide_durations() {
        assert_eq!(MouseSpeed::Instant.glide_ms(800.0), 0);
        assert!(MouseSpeed::Slow.glide_ms(800.0) > MouseSpeed::Fast.glide_ms(800.0));
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(open_url("file:///etc/passwd").is_err());
        assert!(open_url("javascript:alert(1)").is_err());
    }
}
