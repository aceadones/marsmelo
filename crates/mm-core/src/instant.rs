//! Instant commands: requests that mm-instant can handle run here, locally,
//! with no model and no API key, through the same safety checks as every
//! other action (risky ones wait for the confirm countdown) and the same
//! desktop (practice mode records instead of acting).

use crate::agent::{Emit, Outcome};
use crate::desktop::Desktop;
use crate::events::{Event, RunStatus, StepStatus};
use crate::tools;
use crate::{Reservation, Runtime, Settings};
use anyhow::{Result, anyhow};
use mm_instant::apps::AppIndex;
use mm_instant::{Action, Ctx, Instant};
use std::sync::Arc;

/// What the runtime remembers between instant commands.
#[derive(Default)]
pub struct InstantState {
    /// The last one that ran, for "again" and "a little more".
    pub last: Option<Instant>,
    apps: Option<Arc<AppIndex>>,
}

impl Runtime {
    /// Use this app list instead of scanning the Mac (tests, previews).
    pub fn set_app_index(&self, idx: AppIndex) {
        self.instant.lock().unwrap().apps = Some(Arc::new(idx));
    }

    /// The installed-app index, read from the cache or scanned the first time.
    pub async fn app_index(&self) -> Arc<AppIndex> {
        if let Some(a) = self.instant.lock().unwrap().apps.clone() {
            return a;
        }
        let cache = self.data_dir.join("apps.json");
        let idx = Arc::new(tokio::task::spawn_blocking(move || AppIndex::load_or_scan(&cache)).await.unwrap_or_default());
        self.instant.lock().unwrap().apps.get_or_insert(idx).clone()
    }

    /// Would the local commands handle this request? (No side effects.)
    pub async fn plan_instant(&self, text: &str) -> Option<Instant> {
        // Long, chatty requests are never instant; skip the app index for them.
        if text.split_whitespace().count() > 40 {
            return None;
        }
        // Shortcuts the person saved match before everything else.
        if let Some(i) = self.shortcut_for(text) {
            return Some(i);
        }
        let apps = self.app_index().await;
        let last = self.instant.lock().unwrap().last.clone();
        let mut plan = mm_instant::parse(text, &Ctx { apps: &apps, last: last.as_ref() })?;
        // "Make it bigger" is about Marsmelo's drawings only while there are any.
        let restyles = plan.actions.iter().any(|a| matches!(a, Action::System { op } if op.starts_with("draw_") && op != "draw_clear"));
        if restyles && self.drawings.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            return None;
        }
        // "click on X" first thing: X must be on screen now, otherwise the model decides.
        // (After "open Spotify and ..." the name is looked for once Spotify is up.)
        if let Some(Action::PressLabel { label }) = plan.actions.first() {
            let desktop = self.desktop(&self.settings());
            if desktop.kind() == "practice" {
                return None;
            }
            let label = label.clone();
            let hit = tokio::task::spawn_blocking(move || desktop.snapshot().ok().and_then(|v| v.find_label(&label))).await.ok().flatten();
            let hit = hit?;
            // From here on it goes by its full name, so "click all" on "Delete all" asks first.
            if let Some(Action::PressLabel { label }) = plan.actions.first_mut()
                && hit.asks_more_than(label)
            {
                *label = hit.label().to_string();
            }
        }
        Some(plan)
    }

    /// Run a planned instant command as a normal run: events, stored run, chat messages.
    pub(crate) async fn run_instant(
        self: &Arc<Self>,
        reservation: Reservation,
        plan: Instant,
        task: &str,
        chat_id: Option<i64>,
        emit: Emit,
        context: (Settings, crate::RunOrigin),
    ) -> Result<Outcome> {
        let (settings, origin) = context;
        let desktop = self.desktop(&settings);
        let inbox = reservation.inbox.clone();
        let run_id = self.store.start_run(chat_id, task, "instant", "instant")?;
        self.store.set_run_origin(run_id, origin.as_str())?;
        if let Some(a) = self.active.lock().unwrap().as_mut() {
            a.run_id = run_id;
            a.chat_id = chat_id;
        }
        let _slot = reservation;
        if let Some(c) = chat_id {
            let _ = self.store.add_message(c, "user", task, None);
        }
        emit(Event::RunStarted { run_id, chat_id, task: task.into(), brain: "Instant (no AI)".into(), desktop: desktop.kind().into() });

        let started = std::time::Instant::now();
        let multi = plan.actions.len() > 1;
        let step_label = |a: &Action| if multi { a.describe() } else { plan.label.clone() };
        let step = |index: u32, a: &Action, status, detail: Option<String>| Event::Step {
            index,
            tool: a.tool().0.to_string(),
            label: step_label(a),
            pill: crate::pill::clip(&plan.label),
            status,
            detail,
            progress: None,
        };

        let mut done = 0u32;
        let mut status = RunStatus::Done;
        let mut summary = plan.reply.clone();

        let n = plan.actions.len();
        for (i, action) in plan.actions.iter().enumerate() {
            let index = i as u32 + 1;
            if inbox.stopped() {
                emit(step(index, action, StepStatus::Cancelled, None));
                status = RunStatus::Stopped;
                summary = "Stopped.".into();
                break;
            }
            let (tool, args) = action.tool();
            let gated = crate::rules::gate_seen(&desktop, self.app_rules(), tool, &args, None).await;
            let gate_reason = match &gated.verdict {
                crate::rules::Verdict::Allow => None,
                crate::rules::Verdict::Block { reason, code } => {
                    emit(Event::Blocked { code: (*code).into(), reason: reason.clone() });
                    emit(step(index, action, StepStatus::Failed, Some(reason.clone())));
                    status = RunStatus::Failed;
                    summary = reason.clone();
                    break;
                }
                crate::rules::Verdict::Ask { reason, .. } => Some(reason.clone()),
            };
            let label = match action {
                Action::PressLabel { label } => Some(label.as_str()),
                _ => None,
            };
            let risk = plan.risk.clone().or_else(|| tools::risk(tool, &args, label)).or_else(|| match action {
                Action::System { op } if op == "empty_recycle_bin" => Some("This empties the Recycle Bin".into()),
                Action::Key { combo } if matches!(combo.as_str(), "delete" | "shift+delete") => Some("This shortcut deletes".into()),
                _ => None,
            }).or(gate_reason);
            match crate::away::decide(settings.away, origin, tool, risk.as_deref(), &args) {
                crate::away::Decision::Run => {},
                crate::away::Decision::Skip { reason } => {
                    emit(step(index, action, StepStatus::Skipped, Some(reason)));
                    continue;
                }
                crate::away::Decision::Queue { question, reason } => {
                    self.store.add_pending_question(Some(run_id), &question, &reason)?;
                    emit(Event::Queued { question, reason: reason.clone() });
                    emit(step(index, action, StepStatus::Skipped, Some(reason.clone())));
                    status = RunStatus::Stopped;
                    summary = reason;
                    break;
                }
            }
            emit(step(index, action, StepStatus::Running, None));
            if let Some(reason) = risk {
                let secs = settings.confirm_seconds.max(1);
                let needs_click = settings.always_ask || origin.needs_click();
                let dialog = origin.needs_click() && desktop.kind() != "practice";
                let approved = if dialog {
                    // The webview and remote callers cannot simulate this OS dialog's answer.
                    let message = format!("{} request: {}\n{}", origin.as_str(), action.describe(), reason);
                    let inbox = inbox.clone();
                    tokio::task::spawn_blocking(move || mm_sys::native_confirm_unless("Approve Marsmelo action?", &message, || inbox.stopped())).await.unwrap_or(false)
                } else {
                    inbox.expect(index);
                    let verb = crate::pill::confirm_action(&reason);
                    emit(Event::Confirm { id: index, reason, seconds: secs, needs_click, action: verb });
                    let approved = inbox.countdown(index, secs, needs_click).await;
                    emit(Event::ConfirmResolved { id: index, approved });
                    approved
                };
                if !approved || inbox.stopped() {
                    emit(step(index, action, StepStatus::Cancelled, Some("cancelled by you".into())));
                    status = RunStatus::Stopped;
                    summary = "Cancelled.".into();
                    break;
                }
                let again = if dialog {
                    crate::rules::gate_after_dialog(&desktop, self.app_rules(), tool, &args, None, &gated).await
                } else {
                    crate::rules::gate_seen(&desktop, self.app_rules(), tool, &args, None).await
                };
                if again.seen != gated.seen || again.verdict != gated.verdict {
                    let reason = "The target or rules changed while you were deciding.".to_string();
                    emit(step(index, action, StepStatus::Cancelled, Some(reason.clone())));
                    status = RunStatus::Stopped;
                    summary = reason;
                    break;
                }
            }
            // Drawings are the overlay's business, not the desktop's.
            if let Action::System { op } = action
                && let Some(ev) = crate::draw::instant_event(op)
            {
                emit(ev);
                done += 1;
                emit(step(index, action, StepStatus::Ok, None));
                continue;
            }
            let d = desktop.clone();
            let a = action.clone();
            let res = tokio::task::spawn_blocking(move || run_action(&*d, &a)).await.map_err(|e| anyhow!("{e}")).and_then(|r| r);
            match res {
                Ok(()) => {
                    done += 1;
                    emit(step(index, action, StepStatus::Ok, None));
                    // The next step must land in the app that was just opened, not the one before it.
                    if let Some(next) = plan.actions.get(i + 1).filter(|_| matches!(action, Action::OpenApp { .. })) {
                        let d = desktop.clone();
                        let ready = tokio::task::spawn_blocking(move || d.settle_opened()).await.map_err(|e| anyhow!("{e}")).and_then(|r| r).unwrap_or(true);
                        if !ready && lands_in_front(next) {
                            let name = match action {
                                Action::OpenApp { name, .. } => name.as_str(),
                                _ => "The app",
                            };
                            summary = format!("{name} is still opening, so I stopped there. Ask again once it is up.");
                            emit(step(index + 1, next, StepStatus::Cancelled, Some(summary.clone())));
                            status = RunStatus::Stopped;
                            break;
                        }
                    }
                    if i + 1 < n && matches!(action, Action::OpenUrl { .. }) && desktop.kind() == "mac" {
                        tokio::time::sleep(std::time::Duration::from_millis(450)).await;
                    }
                }
                Err(e) => {
                    emit(step(index, action, StepStatus::Failed, Some(format!("{e:#}"))));
                    status = RunStatus::Failed;
                    summary = format!("That did not work: {e:#}");
                    break;
                }
            }
        }

        if status == RunStatus::Done {
            self.instant.lock().unwrap().last = Some(plan.clone());
        }
        let ms = started.elapsed().as_millis() as u64;
        let _ = self.store.finish_run(run_id, status.as_str(), &summary, done as i64, 0.0, 0, 0);
        if let Some(c) = chat_id {
            let meta = serde_json::json!({"run_id": run_id, "status": status, "steps": done, "cost_usd": 0.0, "ms": ms, "instant": plan.id});
            let _ = self.store.add_message(c, "assistant", &summary, Some(&meta));
        }
        emit(Event::Finished { run_id, status, summary: summary.clone(), steps: done, cost_usd: 0.0, ms });
        Ok(Outcome { status, summary, steps: done, usage: Default::default() })
    }
}

/// Does this step act on whatever app is in front (so the right one has to be there)?
fn lands_in_front(a: &Action) -> bool {
    matches!(a, Action::Type { .. } | Action::Key { .. } | Action::PressLabel { .. } | Action::Scroll { .. })
        || matches!(a, Action::System { op } if op == "zoom_window")
}

/// Carry out one action on a desktop.
fn run_action(d: &dyn Desktop, a: &Action) -> Result<()> {
    let mac = d.kind() == "mac";
    match a {
        Action::Key { combo } => d.key(combo),
        Action::Type { text } => {
            // "type hello" with the cursor nowhere: into the window's main text box.
            crate::desktop::ready_to_type(d, text);
            d.type_text(text)
        }
        Action::Scroll { dx, dy } => d.scroll(*dx, *dy),
        Action::OpenApp { name, bundle } => d.system("open_app", if mac { bundle.as_deref().unwrap_or(name) } else { name }),
        Action::OpenUrl { url, app: None } => crate::rules::open_url_scheme_ok(url).map_err(|e| anyhow!(e)).and_then(|_| d.system("open_url", url)),
        Action::OpenUrl { url, app: Some(app) } => crate::rules::open_url_scheme_ok(url).map_err(|e| anyhow!(e)).and_then(|_| d.system("open_url_in", &format!("{app}\n{url}"))),
        Action::QuitApp { name, bundle } => d.system("quit_app", if mac { bundle.as_deref().unwrap_or(name) } else { name }),
        Action::HideApp { name, bundle } => d.system("hide_app", if mac { bundle.as_deref().unwrap_or(name) } else { name }),
        Action::Media { key } => d.system("media", key.name()),
        Action::SetVolume { level } => d.system("set_volume", &level.to_string()),
        Action::System { op } => d.system(op, ""),
        Action::PressLabel { label } => crate::desktop::press_label(d, label, 2500).map(|_| ()),
    }
}

/// The real (Mac or Windows) side of `Desktop::system`.
pub(crate) fn mac_system(op: &str, arg: &str) -> Result<()> {
    use mm_input::system as sys;
    match op {
        "open_app" => mm_input::open_app(arg),
        "open_url" => crate::rules::open_url_scheme_ok(arg).map_err(|e| anyhow!(e)).and_then(|_| mm_input::open_url(arg)),
        "open_url_in" => {
            let (app, url) = arg.split_once('\n').ok_or_else(|| anyhow!("bad open_url_in"))?;
            crate::rules::open_url_scheme_ok(url).map_err(|e| anyhow!(e))?;
            sys::open_url_in(app, url)
        }
        "quit_app" => sys::quit_app(arg),
        "hide_app" => sys::hide_app(arg),
        "media" => sys::media_key(sys::MediaKey::from_name(arg).ok_or_else(|| anyhow!("unknown media key {arg}"))?),
        "set_volume" => sys::set_volume(arg.parse().map_err(|_| anyhow!("bad volume {arg}"))?),
        "mute" => sys::set_muted(true),
        "unmute" => sys::set_muted(false),
        "dark_mode" => sys::set_dark(true),
        "light_mode" => sys::set_dark(false),
        "zoom_window" => zoom_window(),
        #[cfg(windows)]
        "empty_recycle_bin" => sys::empty_recycle_bin(),
        other => Err(anyhow!("unknown system command {other}")),
    }
}

/// Maximise (or restore) the front window.
#[cfg(windows)]
fn zoom_window() -> Result<()> {
    let (pid, _) = mm_ax::focused_app()?;
    let pid = if pid == std::process::id() as i32 { crate::desktop::last_other_app().unwrap_or(pid) } else { pid };
    mm_input::system::toggle_zoom(pid)
}

/// Press the green zoom button of the front window (Accessibility).
#[cfg(not(windows))]
fn zoom_window() -> Result<()> {
    if !mm_ax::is_trusted(false) {
        return Err(anyhow!("Marsmelo needs the Accessibility permission to zoom a window"));
    }
    let (pid, _) = mm_ax::focused_app()?;
    let pid = if pid == std::process::id() as i32 { crate::desktop::last_other_app().unwrap_or(pid) } else { pid };
    let app = mm_ax::Element::application(pid);
    let win = app.attr_element("AXFocusedWindow").or_else(|| app.attr_element("AXMainWindow")).ok_or_else(|| anyhow!("no window to zoom"))?;
    let btn = win.attr_element("AXZoomButton").ok_or_else(|| anyhow!("this window cannot be zoomed"))?;
    if mm_ax::press(&btn)? { Ok(()) } else { Err(anyhow!("this window cannot be zoomed")) }
}
