//! Voice commands that restyle or clear Marsmelo's own drawings on screen.

use mm_instant::apps::sample_apps;
use mm_instant::{Action, Ctx, parse};

fn op(text: &str) -> Option<String> {
    let apps = sample_apps();
    let i = parse(text, &Ctx { apps: &apps, last: None })?;
    match i.actions.as_slice() {
        [Action::System { op }] => Some(op.clone()),
        _ => Some(format!("other:{}", i.id)),
    }
}

#[test]
fn clear_and_restyle() {
    assert_eq!(op("clear the screen").as_deref(), Some("draw_clear"));
    assert_eq!(op("hey marsmelo, clear the bubbles").as_deref(), Some("draw_clear"));
    assert_eq!(op("get rid of the arrows").as_deref(), Some("draw_clear"));
    assert_eq!(op("bigger").as_deref(), Some("draw_bigger"));
    assert_eq!(op("make it bigger").as_deref(), Some("draw_bigger"));
    assert_eq!(op("make the bubbles smaller").as_deref(), Some("draw_smaller"));
    assert_eq!(op("make it red").as_deref(), Some("draw_color:red"));
    assert_eq!(op("make the circle blue please").as_deref(), Some("draw_color:blue"));
}

#[test]
fn page_zoom_and_the_desktop_keep_their_own_phrases() {
    assert_eq!(op("make the text bigger").as_deref(), Some("other:zoom_in"));
    assert_eq!(op("zoom in").as_deref(), Some("other:zoom_in"));
    assert_eq!(op("show desktop").as_deref(), Some("other:show_desktop"));
}
