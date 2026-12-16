//! Writes the Timeline as a run goes: every step, what the agent saw, Show or Do.

use crate::agent::Emit;
use crate::events::Event;
use mm_store::Store;
use std::sync::{Arc, Mutex};

/// Wrap `inner` so the events of the run it carries are also stored.
pub fn record(store: Store, inner: Emit) -> Emit {
    let run: Mutex<Option<i64>> = Mutex::new(None);
    Arc::new(move |e: Event| {
        {
            let mut cur = run.lock().unwrap();
            if let Event::RunStarted { run_id, .. } = &e {
                *cur = Some(*run_id);
            }
            if let Some(id) = *cur {
                match &e {
                    Event::Step { index, tool, label, status, detail, .. } => {
                        let st = serde_json::to_value(status).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
                        let _ = store.upsert_step(id, *index as i64, tool, label, &st, detail.as_deref().unwrap_or(""));
                    }
                    Event::Screen { app, window, elements, .. } => {
                        let line = match window.as_deref().filter(|w| !w.is_empty()) {
                            Some(w) => format!("{app}: {w} ({elements} elements)"),
                            None => format!("{app} ({elements} elements)"),
                        };
                        let _ = store.append_saw(id, &line);
                    }
                    Event::ModeIntent { intent, .. } => {
                        let _ = store.set_run_mode_intent(id, intent);
                    }
                    _ => {}
                }
            }
            if matches!(e, Event::Finished { .. }) {
                *cur = None;
            }
        }
        inner(e);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{RunStatus, StepStatus};

    fn ev_step(i: u32, st: StepStatus, d: Option<&str>) -> Event {
        Event::Step { index: i, tool: "press".into(), label: "Press OK".into(), pill: String::new(), status: st, detail: d.map(String::from), progress: None }
    }

    #[test]
    fn steps_screens_and_intent_land_in_the_store() {
        let store = Store::open_in_memory().unwrap();
        let id = store.start_run(None, "t", "p", "m").unwrap();
        let seen = Arc::new(Mutex::new(0usize));
        let s2 = seen.clone();
        let emit = record(store.clone(), Arc::new(move |_| *s2.lock().unwrap() += 1));
        emit(Event::RunStarted { run_id: id, chat_id: None, task: "t".into(), brain: "b".into(), desktop: "mac".into() });
        emit(Event::Screen { app: "Mail".into(), window: Some("Inbox".into()), elements: 42, ms: 5 });
        emit(Event::ModeIntent { intent: "show".into(), source: "rule".into() });
        emit(ev_step(1, StepStatus::Running, None));
        emit(ev_step(1, StepStatus::Failed, Some("not on screen")));
        emit(Event::Finished { run_id: id, status: RunStatus::Failed, summary: String::new(), steps: 1, cost_usd: 0.0, ms: 1 });
        emit(ev_step(2, StepStatus::Ok, None)); // after the run: ignored
        assert_eq!(*seen.lock().unwrap(), 7, "events still reach the UI");
        let r = store.timeline_run(id).unwrap().unwrap();
        assert_eq!(r.mode_intent, "show");
        assert_eq!(r.saw, vec!["Mail: Inbox (42 elements)".to_string()]);
        let steps = store.run_steps(id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!((steps[0].status.as_str(), steps[0].detail.as_str()), ("failed", "not on screen"));
    }
}
