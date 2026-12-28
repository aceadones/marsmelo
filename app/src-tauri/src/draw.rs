//! The overlay's drawing layer, native side.
//!
//! * One click-through overlay window per display (the main one is built in
//!   main.rs; the others are made here), all showing the same shapes: each
//!   window draws only the shapes whose anchor lies on its own display.
//! * The shapes' small "x" buttons are the only thing that takes the mouse.
//!   The overlay windows ignore the mouse; the web side reports where its x
//!   buttons are (global screen points) with `draw_hits`, and a light poller
//!   turns mouse events on for a window only while the pointer is over one of
//!   them (and off again the moment it leaves). One window, no extra windows
//!   per button, nothing to focus.
//! * Drawings outlive the run that made them, so the overlay stays up while any
//!   shape exists.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

type Hits = HashMap<String, Vec<[f64; 4]>>;

fn hits() -> &'static Mutex<Hits> {
    static H: OnceLock<Mutex<Hits>> = OnceLock::new();
    H.get_or_init(Default::default)
}

static SHAPES: AtomicUsize = AtomicUsize::new(0);
static POLLER: AtomicBool = AtomicBool::new(false);

/// Is anything drawn right now? (Keeps the overlay visible after a run ends.)
pub fn has_shapes() -> bool {
    SHAPES.load(Ordering::SeqCst) > 0
}

/// Called by the web layer whenever its set of x buttons changes.
#[tauri::command]
pub fn draw_hits(app: AppHandle, label: String, mut rects: Vec<[f64; 4]>, shapes: usize) {
    // Only the overlay windows report here, with a bounded number of areas.
    if !crate::guard::is_overlay_label(&label) {
        return;
    }
    rects.truncate(256);
    rects.retain(|r| r.iter().all(|v| v.is_finite()));
    let shapes = shapes.min(100_000);
    {
        let mut h = hits().lock().unwrap();
        if rects.is_empty() {
            h.remove(&label);
        } else {
            h.insert(label.clone(), rects);
        }
        // Shape count across all displays: each window reports its own.
    }
    SHAPE_COUNTS.lock().unwrap().insert(label.clone(), shapes);
    let total: usize = SHAPE_COUNTS.lock().unwrap().values().sum();
    SHAPES.store(total, Ordering::SeqCst);
    app.state::<crate::AppState>().rt.drawings.store(total, Ordering::SeqCst);
    if total > 0 {
        ensure_poller(&app);
    } else {
        // The last drawing went away: let the overlay hide if no run needs it.
        crate::show_overlay(&app, false);
    }
}

static SHAPE_COUNTS: Mutex<Counts> = Mutex::new(Counts::new());
struct Counts(Vec<(String, usize)>);
impl Counts {
    const fn new() -> Counts {
        Counts(Vec::new())
    }
    fn insert(&mut self, k: String, v: usize) {
        self.0.retain(|(n, _)| *n != k);
        if v > 0 {
            self.0.push((k, v));
        }
    }
    fn values(&self) -> impl Iterator<Item = &usize> {
        self.0.iter().map(|(_, v)| v)
    }
}

/// Pointer position in global logical points (the space the shapes use).
pub(crate) fn pointer(app: &AppHandle) -> Option<(f64, f64)> {
    let c = app.cursor_position().ok()?;
    for m in app.available_monitors().ok()? {
        let sf = m.scale_factor();
        let p = m.position().to_logical::<f64>(sf);
        let s = m.size().to_logical::<f64>(sf);
        let (x, y) = (c.x / sf, c.y / sf);
        if x >= p.x && x < p.x + s.width && y >= p.y && y < p.y + s.height {
            return Some((x, y));
        }
    }
    None
}

fn inside(rects: &[[f64; 4]], (x, y): (f64, f64)) -> bool {
    rects.iter().any(|r| x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3])
}

/// Poll the pointer (about 30 times a second, only while something is drawn)
/// and let each overlay window take the mouse only while over one of its x buttons.
fn ensure_poller(app: &AppHandle) {
    if POLLER.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut state: HashMap<String, bool> = HashMap::new();
        let mut last_assert = Instant::now();
        loop {
            if !has_shapes() {
                // Hand every window back to click-through and stop polling.
                for (label, over) in state.drain() {
                    if over && let Some(w) = app.get_webview_window(&label) {
                        let _ = w.set_ignore_cursor_events(true);
                    }
                }
                POLLER.store(false, Ordering::SeqCst);
                // A shape may have arrived between the check and the store.
                if has_shapes() && !POLLER.swap(true, Ordering::SeqCst) {
                    continue;
                }
                return;
            }
            let p = pointer(&app);
            let snapshot = hits().lock().unwrap().clone();
            let reassert = last_assert.elapsed() > Duration::from_millis(600);
            for label in overlay_labels(&app) {
                let over = p.is_some_and(|p| snapshot.get(&label).is_some_and(|r| inside(r, p)));
                let was = state.insert(label.clone(), over).unwrap_or(false);
                if (over != was || (over && reassert))
                    && let Some(w) = app.get_webview_window(&label)
                {
                    let _ = w.set_ignore_cursor_events(!over);
                }
            }
            if reassert {
                last_assert = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(33));
        }
    });
}

/// "overlay" plus one window per extra display.
fn overlay_labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows().into_keys().filter(|l| l == "overlay" || l.starts_with("overlay-")).collect()
}

/// Logical rectangles (x, y, w, h) of the displays other than the main one (origin 0,0).
fn secondary_displays(app: &AppHandle) -> Vec<(f64, f64, f64, f64)> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let sf = m.scale_factor();
            let p = m.position().to_logical::<f64>(sf);
            let s = m.size().to_logical::<f64>(sf);
            (p.x, p.y, s.width, s.height)
        })
        .filter(|r| r.0.abs() > 0.5 || r.1.abs() > 0.5)
        .collect()
}

fn label_for(r: (f64, f64, f64, f64)) -> String {
    format!("overlay-{}_{}", r.0.round() as i64, r.1.round() as i64)
}

/// Make sure every extra display has a draw-only overlay window, and drop the
/// ones whose display was unplugged. Safe to call often (it only builds what is missing).
pub fn sync_windows(app: &AppHandle) {
    let wanted = secondary_displays(app);
    let want_labels: Vec<String> = wanted.iter().map(|r| label_for(*r)).collect();
    for label in overlay_labels(app) {
        if label != "overlay" && !want_labels.contains(&label) && let Some(w) = app.get_webview_window(&label) {
            let _ = w.destroy();
        }
    }
    for r in wanted {
        let label = label_for(r);
        if app.get_webview_window(&label).is_some() {
            continue;
        }
        let url = format!("overlay.html?drawonly=1&ox={}&oy={}&label={}", r.0, r.1, label);
        let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
            .title("Marsmelo overlay")
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .focusable(false)
            .accept_first_mouse(true)
            .position(r.0, r.1)
            .inner_size(r.2, r.3)
            .visible(false)
            .build();
        if let Ok(w) = built {
            let _ = w.set_ignore_cursor_events(true);
        }
    }
}

/// Show or hide the draw-only windows together with the main overlay.
pub fn show_secondary(app: &AppHandle, on: bool) {
    let app2 = app.clone();
    // Windows must be built and shown on the main thread.
    let _ = app.run_on_main_thread(move || {
        if on {
            sync_windows(&app2);
        }
        for label in overlay_labels(&app2).into_iter().filter(|l| l != "overlay") {
            if let Some(w) = app2.get_webview_window(&label) {
                if on {
                    let _ = w.show();
                    let _ = w.set_ignore_cursor_events(true);
                } else {
                    let _ = w.hide();
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_hit_test() {
        let r = [[100.0, 100.0, 20.0, 20.0]];
        assert!(inside(&r, (110.0, 110.0)));
        assert!(inside(&r, (100.0, 120.0)));
        assert!(!inside(&r, (99.0, 110.0)));
        assert!(!inside(&[], (0.0, 0.0)));
        // A display left of the main one has negative global coordinates.
        assert!(inside(&[[-1500.0, 200.0, 20.0, 20.0]], (-1490.0, 210.0)));
    }

    #[test]
    fn labels_are_stable_per_display() {
        assert_eq!(label_for((1512.0, 0.0, 1920.0, 1080.0)), "overlay-1512_0");
        assert_eq!(label_for((-1920.0, -200.0, 1920.0, 1080.0)), "overlay-1920_-200".replace("1920_", "-1920_"));
    }

    #[test]
    fn counts_sum_across_windows() {
        let mut c = Counts::new();
        c.insert("a".into(), 2);
        c.insert("b".into(), 3);
        c.insert("a".into(), 0);
        assert_eq!(c.values().sum::<usize>(), 3);
    }
}
