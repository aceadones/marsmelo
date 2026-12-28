//! Bots: tasks that run beside the person, several at once. Each one works in its own app in the
//! background, or hands its job to Claude Code or Codex. They never take the screen, keep out of the app
//! the person's own task is in, and always wait for a click before anything risky.

use crate::agent::{Emit, Inbox, Outcome};
use crate::desktop::{Desktop, MacDesktop, PracticeDesktop};
use crate::events::{Control, Event, RunStatus, StepStatus};
use crate::{Reservation, RunOrigin, Runtime, tools};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Bots at work at the same time. More would only wait for each other's apps, and for the model.
pub const MAX_WORKING: usize = 3;
/// Bots waiting for a turn.
const MAX_WAITING: usize = 12;
/// Finished bots kept on the page (all of them are on the Timeline).
const MAX_FINISHED: usize = 20;

/// Who does the work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Worker {
    /// MarsMelo itself, in the apps on this computer.
    #[default]
    Apps,
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BotState {
    Waiting,
    Working,
    NeedsYou,
    Done,
    Failed,
    Stopped,
}

impl BotState {
    fn over(self) -> bool {
        matches!(self, BotState::Done | BotState::Failed | BotState::Stopped)
    }
}

/// What a bot wants to know, or wants a yes for.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BotAsk {
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Set for a risky step: the number of the step to say yes or no to.
    pub confirm: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Bot {
    pub id: u32,
    pub task: String,
    pub worker: Worker,
    pub state: BotState,
    /// The app it is in.
    pub app: Option<String>,
    /// What it is doing, or how it ended.
    pub line: String,
    pub ask: Option<BotAsk>,
    pub steps: u32,
    pub cost_usd: f64,
    /// The run on the Timeline.
    pub run_id: Option<i64>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

struct Seat {
    bot: Bot,
    folder: String,
    inbox: Arc<Inbox>,
}

#[derive(Default)]
pub(crate) struct Bots {
    last_id: u32,
    seats: Vec<Seat>,
    /// Told about every change: the app, for its windows and notices.
    emit: Option<Emit>,
}

impl Bots {
    fn count(&self, states: &[BotState]) -> usize {
        self.seats.iter().filter(|s| states.contains(&s.bot.state)).count()
    }
}

/// "in the background, sort my downloads", "meanwhile check my mail", "book it in the background": the job
/// for a bot. "Play music in the background" is not one.
pub fn asked(text: &str) -> Option<String> {
    const BEFORE: &[&str] = &[
        "in the background", "on the side", "meanwhile", "in the meantime", "while you do that", "while you're doing that", "while that runs", "at the same time",
        "start a bot to", "start a bot that will", "make a bot to", "send a bot to", "have a bot", "get a bot to", "ask a bot to", "tell a bot to",
    ];
    const AFTER: &[&str] = &["in the background", "in the meantime", "with a bot", "using a bot"];
    /// Things that are themselves in the background, or questions about one.
    const NOT: &[&str] = &["play", "put", "set", "change", "make", "keep", "run", "leave", "remove", "blur", "add", "what", "what's", "who", "which", "is", "are", "why", "how"];
    let t = text.trim().trim_end_matches(['.', '!']).trim_end();
    let low = t.to_lowercase();
    if low.len() != t.len() {
        return None; // letters that change length: the cuts below would be in the wrong place
    }
    let job = if let Some(b) = BEFORE.iter().find(|b| low.strip_prefix(**b).is_some_and(|r| r.starts_with([' ', ',', ':']))) {
        t[b.len()..].trim_start_matches([' ', ',', ':'])
    } else {
        let a = AFTER.iter().find(|a| low.strip_suffix(**a).is_some_and(|r| r.ends_with([' ', ','])))?;
        let job = t[..t.len() - a.len()].trim_end_matches([' ', ',']);
        if NOT.contains(&low.split_whitespace().next()?) {
            return None;
        }
        job
    };
    (job.split_whitespace().count() >= 2).then(|| job.to_string())
}

/// "~/code/site" as a full path.
pub fn home_path(folder: &str) -> String {
    crate::agent::shellexpand(folder.trim())
}

impl Runtime {
    pub fn bots(&self) -> Vec<Bot> {
        self.bots.lock().unwrap().seats.iter().map(|s| s.bot.clone()).collect()
    }

    /// Who is told when something changes about a bot.
    pub fn on_bots(&self, emit: Emit) {
        self.bots.lock().unwrap().emit = Some(emit);
    }

    /// Give a bot a job. It starts now, or when one of the others is finished.
    pub fn start_bot(self: &Arc<Self>, task: &str, worker: Worker, folder: &str) -> Result<Bot> {
        let task = task.trim();
        if task.is_empty() {
            bail!("a bot needs something to do");
        }
        if worker != Worker::Apps && self.settings().local_only {
            bail!("Local only is on, and Claude Code and Codex work in the cloud");
        }
        let bot = {
            let mut b = self.bots.lock().unwrap();
            if b.count(&[BotState::Waiting]) >= MAX_WAITING {
                bail!("{MAX_WAITING} bots are waiting already. Stop one first");
            }
            b.last_id += 1;
            let bot = Bot {
                id: b.last_id,
                task: task.into(),
                worker,
                state: BotState::Waiting,
                app: None,
                line: "Waiting for a turn".into(),
                ask: None,
                steps: 0,
                cost_usd: 0.0,
                run_id: None,
                started_at: chrono::Utc::now().timestamp(),
                ended_at: None,
            };
            b.seats.push(Seat { bot: bot.clone(), folder: folder.into(), inbox: Arc::default() });
            while b.seats.len() - b.count(&[BotState::Waiting, BotState::Working, BotState::NeedsYou]) > MAX_FINISHED {
                let Some(i) = b.seats.iter().position(|s| s.bot.state.over()) else { break };
                b.seats.remove(i);
            }
            bot
        };
        self.next_bots();
        Ok(self.bot(bot.id).unwrap_or(bot))
    }

    pub fn bot(&self, id: u32) -> Option<Bot> {
        self.bots.lock().unwrap().seats.iter().find(|s| s.bot.id == id).map(|s| s.bot.clone())
    }

    /// Start waiting bots while there is room.
    fn next_bots(self: &Arc<Self>) {
        loop {
            let (id, inbox, task, worker, folder) = {
                let mut b = self.bots.lock().unwrap();
                if b.count(&[BotState::Working, BotState::NeedsYou]) >= MAX_WORKING {
                    return;
                }
                let Some(s) = b.seats.iter_mut().find(|s| s.bot.state == BotState::Waiting) else { return };
                s.bot.state = BotState::Working;
                s.bot.line = "Starting".into();
                (s.bot.id, s.inbox.clone(), s.bot.task.clone(), s.bot.worker, s.folder.clone())
            };
            self.tell(id, |_| {});
            let rt = self.clone();
            tokio::spawn(async move {
                let out = match worker {
                    Worker::Apps => rt.bot_in_apps(id, inbox, &task).await,
                    w => rt.bot_in_terminal(id, inbox, &task, w, &folder).await,
                };
                rt.bot_over(id, out);
                rt.next_bots();
            });
        }
    }

    /// Change what is known about a bot, and tell the windows.
    fn tell(&self, id: u32, change: impl FnOnce(&mut Bot)) {
        let (bot, emit) = {
            let mut b = self.bots.lock().unwrap();
            let Some(s) = b.seats.iter_mut().find(|s| s.bot.id == id) else { return };
            change(&mut s.bot);
            (s.bot.clone(), b.emit.clone())
        };
        let e = Event::Bot { bot: Box::new(bot) };
        let _ = self.events.send(e.clone());
        if let Some(emit) = emit {
            emit(e);
        }
    }

    fn bot_over(&self, id: u32, out: Result<Outcome>) {
        self.tell(id, |b| {
            let (state, line) = match out {
                Ok(o) => {
                    b.cost_usd = o.usage.cost_usd;
                    let s = match o.status {
                        RunStatus::Done | RunStatus::Answered => BotState::Done,
                        RunStatus::Stopped => BotState::Stopped,
                        RunStatus::Failed | RunStatus::GaveUp => BotState::Failed,
                    };
                    (s, o.summary)
                }
                Err(e) => (BotState::Failed, format!("{e:#}")),
            };
            b.state = state;
            b.line = if line.trim().is_empty() { "Finished".into() } else { line };
            b.ask = None;
            b.ended_at = Some(chrono::Utc::now().timestamp());
        });
    }

    async fn bot_in_apps(self: &Arc<Self>, id: u32, inbox: Arc<Inbox>, task: &str) -> Result<Outcome> {
        let mut settings = self.settings();
        settings.mode = crate::Mode::Background;
        settings.always_ask = true;
        let desktop: Arc<dyn Desktop> = if settings.practice { Arc::new(PracticeDesktop::default()) } else { Arc::new(MacDesktop::for_bot(id, inbox.clone())) };
        let rt = Arc::downgrade(self);
        let emit: Emit = Arc::new(move |e: Event| {
            if let Some(rt) = rt.upgrade() {
                rt.bot_event(id, &e);
            }
        });
        // Its steps are on the Timeline like those of any other task.
        let emit = crate::timeline::record(self.store.clone(), emit);
        let slot = Reservation { rt: self.clone(), inbox, bot: Some(id) };
        let out = self.run_with_model(slot, desktop.clone(), settings, RunOrigin::Bot, task, None, emit).await;
        desktop.end_task();
        out
    }

    /// What a bot's run says, turned into its line on the Bots page. Nothing of it reaches the pill, the
    /// cursor or the voice, which belong to the person's own task.
    fn bot_event(&self, id: u32, e: &Event) {
        match e {
            Event::RunStarted { run_id, .. } => {
                let r = *run_id;
                self.tell(id, |b| b.run_id = Some(r));
            }
            Event::Screen { app, .. } => {
                let app = app.clone();
                self.tell(id, |b| b.app = (!app.is_empty()).then_some(app));
            }
            Event::Step { label, status: StepStatus::Running, .. } => {
                let l = label.clone();
                self.tell(id, |b| {
                    b.steps += 1;
                    b.line = l;
                    b.state = BotState::Working;
                    b.ask = None;
                });
            }
            Event::Say { text } => {
                let t = tools::short(text, 200);
                self.tell(id, |b| b.line = t);
            }
            Event::AskUser { question, options } => {
                let ask = BotAsk { text: question.clone(), options: options.clone(), confirm: None };
                self.tell(id, |b| (b.state, b.ask) = (BotState::NeedsYou, Some(ask)));
            }
            Event::Confirm { id: step, reason, .. } => {
                let ask = BotAsk { text: reason.clone(), options: vec![], confirm: Some(*step) };
                self.tell(id, |b| (b.state, b.ask) = (BotState::NeedsYou, Some(ask)));
            }
            Event::ConfirmResolved { .. } => self.tell(id, |b| (b.state, b.ask) = (BotState::Working, None)),
            // At the daily cap it waits for "Continue anyway", which is asked once for all of them.
            Event::Budget { message, paused: true, .. } => {
                let m = message.clone();
                self.tell(id, |b| b.line = m);
            }
            Event::Usage { cost_usd, .. } => {
                let c = *cost_usd;
                self.tell(id, |b| b.cost_usd = c);
            }
            _ => {}
        }
    }

    async fn bot_in_terminal(&self, id: u32, inbox: Arc<Inbox>, task: &str, worker: Worker, folder: &str) -> Result<Outcome> {
        let kind = if worker == Worker::Claude { mm_agents::AgentKind::ClaudeCode } else { mm_agents::AgentKind::Codex };
        let agents = self.agents().await;
        let Some(info) = agents.iter().find(|a| a.kind == kind) else { bail!("{} is not installed on this computer", kind.label()) };
        let settings = self.settings();
        let run_id = self.store.start_run(None, task, kind.label(), kind.label())?;
        let _ = self.store.set_run_origin(run_id, RunOrigin::Bot.as_str());
        self.tell(id, |b| (b.run_id, b.app, b.line) = (Some(run_id), Some(kind.label().into()), "Thinking".into()));
        let opts = mm_agents::RunOpts {
            cwd: (!folder.trim().is_empty()).then(|| std::path::PathBuf::from(home_path(folder))),
            allow_writes: settings.delegate_writes,
            model: None,
            timeout_secs: Some(1800),
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let handle = mm_agents::run(info, task, opts, move |ev| {
            let line = match ev {
                mm_agents::AgentEvent::Text { text } => text,
                mm_agents::AgentEvent::Tool { name, detail } => format!("{name}: {detail}"),
                mm_agents::AgentEvent::Error { message } => message,
                _ => return,
            };
            let _ = tx.send(line);
        })?;
        let canceller = handle.canceller();
        let mut wait = std::pin::pin!(handle.wait());
        let mut stop = tokio::time::interval(std::time::Duration::from_millis(300));
        let mut asked_to_stop = false;
        let (ok, text) = loop {
            tokio::select! {
                r = &mut wait => break r?,
                Some(line) = rx.recv() => self.tell(id, |b| { b.steps += 1; b.line = tools::short(line.trim(), 200); }),
                _ = stop.tick(), if !asked_to_stop => if inbox.stopped() { asked_to_stop = true; canceller.cancel(); },
            }
        };
        let status = if asked_to_stop { RunStatus::Stopped } else if ok { RunStatus::Done } else { RunStatus::Failed };
        let summary = if asked_to_stop { "Stopped".to_string() } else { tools::short(text.trim(), 6000) };
        let _ = self.store.finish_run(run_id, status.as_str(), &summary, 0, 0.0, 0, 0);
        Ok(Outcome { status, summary, steps: 0, usage: Default::default() })
    }

    /// Stop one bot, or all of them. Says how many were stopped.
    pub fn stop_bots(&self, id: Option<u32>) -> usize {
        let ids: Vec<(u32, bool)> = {
            let b = self.bots.lock().unwrap();
            let mine = b.seats.iter().filter(|s| !s.bot.state.over() && id.is_none_or(|i| i == s.bot.id));
            mine.map(|s| {
                s.inbox.push(Control::Stop);
                (s.bot.id, s.bot.state == BotState::Waiting)
            })
            .collect()
        };
        for (id, waiting) in &ids {
            if *waiting {
                // It has no run to end by itself.
                self.bot_over(*id, Ok(Outcome { status: RunStatus::Stopped, summary: "Stopped before it began".into(), steps: 0, usage: Default::default() }));
            } else {
                self.tell(*id, |b| b.line = "Stopping".into());
            }
        }
        ids.len()
    }

    /// Answer a bot's question, or say yes or no to its risky step. False: it is not asking that.
    pub fn answer_bot(&self, id: u32, answer: Control) -> bool {
        let inbox = {
            let b = self.bots.lock().unwrap();
            let Some(s) = b.seats.iter().find(|s| s.bot.id == id && s.bot.state == BotState::NeedsYou) else { return false };
            let fits = match (&answer, s.bot.ask.as_ref().map(|a| a.confirm)) {
                (Control::Answer { text }, Some(None)) => !text.trim().is_empty(),
                (Control::Approve { id } | Control::Cancel { id }, Some(Some(step))) => *id == step,
                _ => false,
            };
            if !fits {
                return false;
            }
            s.inbox.clone()
        };
        inbox.push(answer);
        self.tell(id, |b| (b.state, b.ask) = (BotState::Working, None));
        true
    }

    /// Take a finished bot (or all finished ones) off the page. The Timeline keeps the run.
    pub fn clear_bots(&self, id: Option<u32>) {
        self.bots.lock().unwrap().seats.retain(|s| !s.bot.state.over() || id.is_some_and(|i| i != s.bot.id));
    }
}

/// What a bot's instructions say on top of the usual ones.
pub(crate) const PROMPT: &str = "\nYou are a bot: you work in the background, beside the person, who is busy with something else. \
No app is open for you at the start: open the one you need with open_app or open_url first. It stays behind the person's windows. \
Work in one app at a time, and use ready-made bridge actions when they fit. If an app is in use by the person or another task, do another part first or wait. \
Do not talk to the person with say, and ask only when you cannot go on without the answer. End with done and a summary they can read later: what you did, what you found, what is left.\n";

/// Tools that need the screen or the person's attention: not for bots.
pub(crate) fn fits_a_bot(tool: &str) -> bool {
    !crate::draw::DRAW_TOOLS.contains(&tool) && !matches!(tool, "say" | "set_setting" | "open_page" | "start_bot" | "set_mode_intent")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[test]
    fn a_job_for_a_bot_is_told_from_background_music() {
        for (said, job) in [
            ("In the background, sort my downloads by type", "sort my downloads by type"),
            ("meanwhile check my mail for invoices.", "check my mail for invoices"),
            ("start a bot to watch the build", "watch the build"),
            ("find three flights to Goa in the background", "find three flights to Goa"),
        ] {
            assert_eq!(asked(said).as_deref(), Some(job), "{said}");
        }
        for not in ["play some jazz in the background", "change the picture in the background", "what is that in the background", "meanwhile", "in the backgrounds folder open a file", "open Mail"] {
            assert_eq!(asked(not), None, "{not}");
        }
    }

    fn practice() -> (Arc<Runtime>, Arc<Mutex<Vec<Bot>>>) {
        let rt = Runtime::open_in_memory().unwrap();
        let mut s = rt.settings();
        (s.practice, s.provider) = (true, "demo".into());
        rt.save_settings(&s).unwrap();
        let seen: Arc<Mutex<Vec<Bot>>> = Arc::default();
        let log = seen.clone();
        let emit: Emit = Arc::new(move |e| {
            if let Event::Bot { bot } = e {
                log.lock().unwrap().push(*bot);
            }
        });
        rt.on_bots(emit);
        (rt, seen)
    }

    async fn until(rt: &Runtime, what: &str, f: impl Fn() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < Duration::from_secs(8), "waited too long for {what}: {:#?}", rt.bots());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn three_work_at_once_beside_the_persons_own_task() {
        let (rt, seen) = practice();
        let own = rt.try_reserve().unwrap(); // the person's own task holds its slot all along
        for _ in 0..5 {
            rt.start_bot("click New Message, then click Send", Worker::Apps, "").unwrap();
        }
        let states = |s: BotState| rt.bots().iter().filter(|b| b.state == s).count();
        assert!(states(BotState::Waiting) >= 2, "{:?}", rt.bots());
        // Sending needs a click, always: nobody else says yes for the person.
        until(&rt, "a question", || states(BotState::NeedsYou) > 0).await;
        assert!(states(BotState::Working) + states(BotState::NeedsYou) <= MAX_WORKING);
        until(&rt, "all of them", || {
            for b in rt.bots() {
                if let Some(step) = b.ask.as_ref().and_then(|a| a.confirm) {
                    rt.answer_bot(b.id, Control::Approve { id: step });
                }
            }
            rt.bots().iter().all(|b| b.state.over())
        })
        .await;
        assert_eq!(states(BotState::Done), 5, "{:?}", rt.bots());
        assert!(rt.bots().iter().all(|b| b.run_id.is_some() && b.steps > 0));
        assert!(rt.is_running(), "a bot that ends does not free the person's own slot");
        drop(own);
        assert!(!rt.is_running());
        assert!(!seen.lock().unwrap().is_empty());
        rt.clear_bots(None);
        assert!(rt.bots().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stopped_bot_stops_and_a_wrong_answer_is_refused() {
        let (rt, _) = practice();
        let ids: Vec<u32> = (0..4).map(|_| rt.start_bot("click New Message, then click Send", Worker::Apps, "").unwrap().id).collect();
        until(&rt, "a question", || rt.bots().iter().any(|b| b.state == BotState::NeedsYou)).await;
        let b = rt.bots().into_iter().find(|b| b.state == BotState::NeedsYou).unwrap();
        let step = b.ask.unwrap().confirm.unwrap();
        assert!(!rt.answer_bot(b.id, Control::Approve { id: step + 1 }), "another step");
        assert!(!rt.answer_bot(b.id, Control::Answer { text: "yes".into() }), "a yes in words is not a click");
        assert!(!rt.answer_bot(999, Control::Approve { id: step }));
        assert_eq!(rt.stop_bots(None), 4);
        until(&rt, "the end", || rt.bots().iter().all(|b| b.state.over())).await;
        assert!(ids.iter().all(|i| rt.bot(*i).unwrap().state == BotState::Stopped), "{:?}", rt.bots());
    }
}
