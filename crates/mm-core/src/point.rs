//! "Where is the time on the screen?": a rectangle around the thing and a small label, at once and
//! with no model. What cannot be found by name goes to the model, which can look at the picture.

use crate::draw::{Shape, ShapeKind};
use crate::events::{Event, RunStatus};
use crate::{Reservation, Runtime};
use anyhow::Result;
use mm_ax::Rect;
use std::sync::Arc;

/// What is asked for. `sure`: the wording can only mean a place on the screen ("where is ...", "point
/// to ..."), so names in the front window count too; "show me ..." only covers the fixed things.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub name: String,
    pub sure: bool,
}

/// Names for the fixed things, and the key they go by.
const KNOWN: &[(&[&str], &str)] = &[
    (&["time", "clock", "date", "day"], "clock"),
    (&["wifi", "wi fi", "wireless", "internet", "network"], "wifi"),
    (&["battery", "battery percentage", "battery level", "charge"], "battery"),
    (&["control center", "control centre"], "controlcenter"),
    (&["bluetooth"], "bluetooth"),
    (&["sound", "volume"], "sound"),
    (&["spotlight"], "spotlight"),
    (&["apple menu", "apple logo", "apple"], "apple"),
    (&["dock"], "dock"),
    (&["trash", "bin", "trash can"], "trash"),
];

pub fn wanted(task: &str) -> Option<Wanted> {
    const FILLER: &[&str] = &["hey", "hi", "ok", "okay", "marsmelo", "mellow", "please", "pls", "so", "and", "bro", "um", "uh", "can", "could", "you", "just", "tell", "me"];
    let low = task.to_lowercase().replace(['\u{2019}', '\''], " ").replace(['-', '\u{2011}'], " ");
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // "show me" keeps its "me": only skip fillers in front of it.
    let start = words.iter().position(|w| !FILLER.contains(w))?;
    let lead = words[start..].join(" ");
    const SURE: &[&str] = &["show me where the ", "show me where ", "where is ", "where s ", "where are ", "point to ", "point at ", "point out ", "highlight ", "show where "];
    let (mut rest, sure) = match SURE.iter().find_map(|h| lead.strip_prefix(h)) {
        Some(r) => (r.trim(), true),
        None => (lead.strip_prefix("show me ")?.trim(), false),
    };
    loop {
        let before = rest;
        for lead in ["the ", "a ", "an ", "is ", "are ", "that ", "this "] {
            rest = rest.strip_prefix(lead).unwrap_or(rest);
        }
        for tail in [" on the screen", " on my screen", " in the screen", " in my screen", " on screen", " in this app", " in this window", " on this page", " on my mac", " in my mac", " here", " at", " located", " now", " right now", " please", " is", " are", " button", " icon", " bro"] {
            rest = rest.strip_suffix(tail).unwrap_or(rest).trim();
        }
        if rest == before {
            break;
        }
    }
    let n = rest.split_whitespace().count();
    (1..=4).contains(&n).then(|| Wanted { name: rest.to_string(), sure })
}

/// The key of a fixed thing, for "the time" or "wifi".
pub fn known(name: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(names, _)| names.contains(&name)).map(|(_, k)| *k)
}

pub struct Found {
    pub name: String,
    pub rect: Rect,
    /// What to tell the person.
    pub answer: String,
}

/// Rectangle and mini pill.
pub fn shapes(f: &Found) -> Vec<Event> {
    let r = Rect { x: f.rect.x - 4.0, y: (f.rect.y - 3.0).max(0.0), w: f.rect.w + 8.0, h: f.rect.h + 6.0 };
    [Shape::new(ShapeKind::Highlight, r), Shape::new(ShapeKind::Label, r).text(f.name.clone())]
        .into_iter()
        .map(|mut s| {
            s.ttl_ms = Some(9_000);
            s.event()
        })
        .collect()
}

impl Runtime {
    /// Find it now, or None (then the model gets the question).
    pub(crate) async fn plan_point(&self, task: &str) -> Option<Found> {
        let want = wanted(task)?;
        let desktop = self.desktop(&self.settings());
        let key = known(&want.name);
        if key.is_none() && !want.sure {
            return None;
        }
        tokio::task::spawn_blocking(move || {
            let fixed = desktop.fixed_items();
            let hit = match key {
                Some(k) => fixed.iter().find(|f| f.key == k).or_else(|| fixed.iter().find(|f| f.key.replace(' ', "").contains(k))),
                // An app in the Dock, or a menu, by its exact name.
                None => fixed.iter().find(|f| f.key == want.name),
            };
            if let Some(f) = hit {
                let (name, answer) = match key {
                    Some("clock") => {
                        let now = chrono::Local::now().format("%H:%M").to_string();
                        (now.clone(), format!("It is {now}. The clock is at the right end of the menu bar."))
                    }
                    _ => (f.name.clone(), format!("{} is here.", f.name)),
                };
                return Some(Found { name, rect: f.rect, answer });
            }
            let view = desktop.snapshot().ok()?;
            let hit = view.find_label(&want.name)?;
            let label = hit.label().to_string();
            let rect = view.nodes.iter().filter(|n| n.label.as_deref() == Some(label.as_str())).find_map(crate::draw::node_rect)?;
            Some(Found { answer: format!("“{}” is here, in {}.", crate::tools::short(&label, 40), view.app), name: crate::tools::short(&label, 32), rect })
        })
        .await
        .ok()
        .flatten()
    }

    pub(crate) async fn run_point(self: &Arc<Self>, reservation: Reservation, found: Found, task: &str, chat_id: Option<i64>, emit: crate::agent::Emit) -> Result<crate::agent::Outcome> {
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: "mac".into() });
        emit(Event::DrawClear { id: None });
        for e in shapes(&found) {
            emit(e);
        }
        let summary = found.answer;
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": "answered", "steps": 0, "cost_usd": 0.0, "ms": 0, "instant": "point"});
            let _ = self.store.add_message(c, "assistant", &summary, Some(&meta));
        }
        let _ = self.store.finish_run(run_id, "answered", &summary, 0, 0.0, 0, 0);
        emit(Event::Finished { run_id, status: RunStatus::Answered, summary: summary.clone(), steps: 0, cost_usd: 0.0, ms: 0 });
        Ok(crate::agent::Outcome { status: RunStatus::Answered, summary, steps: 0, usage: Default::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for() {
        let sure = |n: &str| Some(Wanted { name: n.into(), sure: true });
        for (t, n) in [
            ("Where is the time in the screen?", "time"),
            ("where's the time on my screen", "time"),
            ("hey marsmelo, can you show me where the save button is", "save"),
            ("point to the Wi-Fi icon", "wi fi"),
            ("where is the export button in this app", "export"),
            ("where are the liked songs", "liked songs"),
        ] {
            assert_eq!(wanted(t), sure(n), "{t}");
        }
        assert_eq!(wanted("show me the battery"), Some(Wanted { name: "battery".into(), sure: false }));
        for t in ["where do I change my password", "what time is it", "open the clock", "where is the best place to eat near the station", "how do I export this"] {
            assert!(wanted(t).is_none_or(|w| known(&w.name).is_none()), "{t}");
        }
        assert_eq!((known("time"), known("wi fi"), known("save")), (Some("clock"), Some("wifi"), None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_points_at_a_real_control_without_a_model() {
        let rt = Runtime::open_in_memory().unwrap();
        rt.save_settings(&crate::Settings { practice: true, ..Default::default() }).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        let s2 = seen.clone();
        let out = rt.run_task("where is the new message button?", None, Arc::new(move |e| s2.lock().unwrap().push(e))).await.unwrap();
        assert_eq!(out.status, RunStatus::Answered);
        let kinds: Vec<String> = seen.lock().unwrap().iter().filter_map(|e| if let Event::Draw { shape } = e { shape["kind"].as_str().map(String::from) } else { None }).collect();
        assert_eq!(kinds, ["highlight", "label"]);
        assert!(rt.plan_point("where is the unicorn button").await.is_none(), "not there: the model gets the question");
    }
}
