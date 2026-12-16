//! The Timeline: per-step history of every run, what it saw, undo records, and the
//! questions Away mode queued for later. Also the markdown export of one run.

use crate::{Run, Store, now_ts};
use anyhow::{Result, bail};
use chrono::{Local, TimeZone};
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};

/// Appended to the migration list: new run columns, `run_steps` and `pending_questions`.
pub(crate) const MIGRATION: &str = r#"
ALTER TABLE runs ADD COLUMN mode_intent TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN early INTEGER NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN saw TEXT NOT NULL DEFAULT '';
CREATE TABLE run_steps (
    run_id INTEGER NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    tool TEXT NOT NULL,
    label TEXT NOT NULL,
    status TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    undo TEXT,
    undone_at INTEGER,
    PRIMARY KEY (run_id, idx)
);
CREATE TABLE pending_questions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id INTEGER REFERENCES runs(id) ON DELETE SET NULL,
    question TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    resolved_at INTEGER,
    answer TEXT
);
CREATE INDEX idx_pending_open ON pending_questions(resolved_at);
"#;

/// Lines of "what it saw" kept per run.
const SAW_LINES: usize = 40;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StepRec {
    pub run_id: i64,
    pub idx: i64,
    pub tool: String,
    pub label: String,
    pub status: String,
    pub detail: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// JSON of a real undo (`{"kind":"untrash",...}`), only for steps that can truly be reversed.
    pub undo: Option<String>,
    pub undone_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimelineRun {
    #[serde(flatten)]
    pub run: Run,
    /// local | scheduled | phone | telegram
    pub origin: String,
    /// "show" | "do" | "" when unknown.
    pub mode_intent: String,
    /// Started while the person was still talking.
    pub early: bool,
    /// What the agent saw, one line per screen read (text only).
    pub saw: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingQuestion {
    pub id: i64,
    pub run_id: Option<i64>,
    pub question: String,
    pub reason: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    pub answer: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RunFilter {
    pub query: String,
    /// all | done | failed | stopped | needs-you
    pub status: String,
    pub limit: usize,
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

const RUN_COLS: &str = "r.id,r.chat_id,r.task,r.provider,r.model,r.status,r.summary,r.steps,r.cost_usd,r.tokens_in,r.tokens_out,r.started_at,r.finished_at,r.origin,r.mode_intent,r.early,r.saw";

fn trun(r: &Row<'_>) -> rusqlite::Result<TimelineRun> {
    let saw: String = r.get(16)?;
    Ok(TimelineRun {
        run: Run {
            id: r.get(0)?,
            chat_id: r.get(1)?,
            task: r.get(2)?,
            provider: r.get(3)?,
            model: r.get(4)?,
            status: r.get(5)?,
            summary: r.get(6)?,
            steps: r.get(7)?,
            cost_usd: r.get(8)?,
            tokens_in: r.get(9)?,
            tokens_out: r.get(10)?,
            started_at: r.get(11)?,
            finished_at: r.get(12)?,
        },
        origin: r.get(13)?,
        mode_intent: r.get(14)?,
        early: r.get::<_, i64>(15)? != 0,
        saw: saw.lines().filter(|l| !l.is_empty()).map(String::from).collect(),
    })
}

fn step_row(r: &Row<'_>) -> rusqlite::Result<StepRec> {
    Ok(StepRec {
        run_id: r.get(0)?,
        idx: r.get(1)?,
        tool: r.get(2)?,
        label: r.get(3)?,
        status: r.get(4)?,
        detail: r.get(5)?,
        started_at: r.get(6)?,
        finished_at: r.get(7)?,
        undo: r.get(8)?,
        undone_at: r.get(9)?,
    })
}

const STEP_COLS: &str = "run_id,idx,tool,label,status,detail,started_at,finished_at,undo,undone_at";

impl Store {
    /// Record a step event: the first call inserts, later calls (running → ok) update.
    pub fn upsert_step(&self, run_id: i64, idx: i64, tool: &str, label: &str, status: &str, detail: &str) -> Result<()> {
        let now = now_ts();
        let done = status != "running";
        self.lock().execute(
            "INSERT INTO run_steps(run_id,idx,tool,label,status,detail,started_at,finished_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(run_id,idx) DO UPDATE SET tool=?3,label=?4,status=?5,detail=?6,finished_at=?8",
            params![run_id, idx, tool, label, status, detail, now, done.then_some(now)],
        )?;
        Ok(())
    }

    pub fn run_steps(&self, run_id: i64) -> Result<Vec<StepRec>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("SELECT {STEP_COLS} FROM run_steps WHERE run_id=?1 ORDER BY idx"))?;
        let rows = st.query_map([run_id], step_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn step(&self, run_id: i64, idx: i64) -> Result<Option<StepRec>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("SELECT {STEP_COLS} FROM run_steps WHERE run_id=?1 AND idx=?2"))?;
        let mut rows = st.query_map(params![run_id, idx], step_row)?;
        Ok(rows.next().transpose()?)
    }

    /// Attach a real undo to the latest recorded step of a run.
    pub fn set_latest_step_undo(&self, run_id: i64, undo_json: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE run_steps SET undo=?2 WHERE run_id=?1 AND idx=(SELECT MAX(idx) FROM run_steps WHERE run_id=?1)",
            params![run_id, undo_json],
        )?;
        Ok(())
    }

    pub fn mark_step_undone(&self, run_id: i64, idx: i64) -> Result<()> {
        self.lock().execute("UPDATE run_steps SET undone_at=?3 WHERE run_id=?1 AND idx=?2", params![run_id, idx, now_ts()])?;
        Ok(())
    }

    /// Add a line to "what it saw" (kept to the last [`SAW_LINES`]).
    pub fn append_saw(&self, run_id: i64, line: &str) -> Result<()> {
        let c = self.lock();
        let cur: String = c.query_row("SELECT saw FROM runs WHERE id=?1", [run_id], |r| r.get(0))?;
        let mut lines: Vec<&str> = cur.lines().collect();
        if lines.last() == Some(&line) {
            return Ok(());
        }
        lines.push(line);
        let skip = lines.len().saturating_sub(SAW_LINES);
        c.execute("UPDATE runs SET saw=?2 WHERE id=?1", params![run_id, lines[skip..].join("\n")])?;
        Ok(())
    }

    pub fn set_run_mode_intent(&self, run_id: i64, intent: &str) -> Result<()> {
        self.lock().execute("UPDATE runs SET mode_intent=?2 WHERE id=?1", params![run_id, intent])?;
        Ok(())
    }

    /// Mark a run as one that started while the person was still talking.
    pub fn set_run_early(&self, run_id: i64, early: bool) -> Result<()> {
        self.lock().execute("UPDATE runs SET early=?2 WHERE id=?1", params![run_id, early as i64])?;
        Ok(())
    }

    pub fn timeline_run(&self, id: i64) -> Result<Option<TimelineRun>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("SELECT {RUN_COLS} FROM runs r WHERE r.id=?1"))?;
        let mut rows = st.query_map([id], trun)?;
        Ok(rows.next().transpose()?)
    }

    /// Runs, newest first, filtered by text (task, summary, step labels) and status.
    pub fn timeline_runs(&self, f: &RunFilter) -> Result<Vec<TimelineRun>> {
        let mut wh: Vec<String> = vec![];
        let mut args: Vec<rusqlite::types::Value> = vec![];
        let q = f.query.trim();
        if !q.is_empty() {
            let pat = format!("%{}%", like_escape(q));
            wh.push(
                "(r.task LIKE ?1 ESCAPE '\\' OR r.summary LIKE ?1 ESCAPE '\\' OR EXISTS (SELECT 1 FROM run_steps s WHERE s.run_id=r.id AND s.label LIKE ?1 ESCAPE '\\'))"
                    .into(),
            );
            args.push(pat.into());
        }
        match f.status.as_str() {
            "done" => wh.push("r.status IN ('done','answered')".into()),
            "failed" => wh.push("r.status IN ('failed','gave_up')".into()),
            "stopped" => wh.push("r.status='stopped'".into()),
            "needs-you" => wh.push("EXISTS (SELECT 1 FROM pending_questions p WHERE p.run_id=r.id AND p.resolved_at IS NULL)".into()),
            "" | "all" => {}
            other => bail!("unknown status filter '{other}'"),
        }
        let sql = format!(
            "SELECT {RUN_COLS} FROM runs r {} ORDER BY r.started_at DESC, r.id DESC LIMIT {}",
            if wh.is_empty() { String::new() } else { format!("WHERE {}", wh.join(" AND ")) },
            if f.limit == 0 { 200 } else { f.limit.min(1000) }
        );
        let c = self.lock();
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args), trun)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_pending_question(&self, run_id: Option<i64>, question: &str, reason: &str) -> Result<i64> {
        let c = self.lock();
        c.execute(
            "INSERT INTO pending_questions(run_id,question,reason,created_at) VALUES(?1,?2,?3,?4)",
            params![run_id, question, reason, now_ts()],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn pending_questions(&self, open_only: bool) -> Result<Vec<PendingQuestion>> {
        let c = self.lock();
        let mut st = c.prepare(&format!(
            "SELECT id,run_id,question,reason,created_at,resolved_at,answer FROM pending_questions {} ORDER BY created_at DESC, id DESC LIMIT 200",
            if open_only { "WHERE resolved_at IS NULL" } else { "" }
        ))?;
        let rows = st.query_map([], |r| {
            Ok(PendingQuestion {
                id: r.get(0)?,
                run_id: r.get(1)?,
                question: r.get(2)?,
                reason: r.get(3)?,
                created_at: r.get(4)?,
                resolved_at: r.get(5)?,
                answer: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Mark a queued question as handled (`answer` is "dismissed" or the person's words).
    pub fn resolve_question(&self, id: i64, answer: &str) -> Result<()> {
        let n = self.lock().execute("UPDATE pending_questions SET resolved_at=?2, answer=?3 WHERE id=?1 AND resolved_at IS NULL", params![id, now_ts(), answer])?;
        if n == 0 {
            bail!("question {id} not found or already handled");
        }
        Ok(())
    }

    /// One run as a markdown document (what the Timeline's export writes and copies).
    pub fn export_run_markdown(&self, id: i64) -> Result<String> {
        let Some(run) = self.timeline_run(id)? else { bail!("run {id} not found") };
        let steps = self.run_steps(id)?;
        Ok(run_markdown(&run, &steps))
    }
}

fn clock(ts: i64) -> String {
    Local.timestamp_opt(ts, 0).single().map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn status_word(s: &str) -> &str {
    match s {
        "done" => "Done",
        "answered" => "Answered",
        "stopped" => "Stopped",
        "failed" => "Failed",
        "gave_up" => "Gave up",
        "running" => "Running",
        other => other,
    }
}

/// The markdown for one run. Pure, so the format is pinned by tests.
pub fn run_markdown(r: &TimelineRun, steps: &[StepRec]) -> String {
    let mut o = String::new();
    o.push_str(&format!("# {}\n\n", one_line(&r.run.task)));
    o.push_str(&format!("- Status: {}\n", status_word(&r.run.status)));
    o.push_str(&format!("- Started: {}\n", clock(r.run.started_at)));
    if let Some(f) = r.run.finished_at {
        o.push_str(&format!("- Duration: {}s\n", (f - r.run.started_at).max(0)));
    }
    o.push_str(&format!("- Model: {} ({})\n", r.run.model, r.run.provider));
    o.push_str(&format!("- Cost: ${:.4}\n", r.run.cost_usd));
    o.push_str(&format!("- Started from: {}\n", r.origin));
    if !r.mode_intent.is_empty() {
        o.push_str(&format!("- Mode: {}\n", if r.mode_intent == "show" { "Show me" } else { "Do it" }));
    }
    if r.early {
        o.push_str("- Started early, while you were still speaking\n");
    }
    if !r.run.summary.trim().is_empty() {
        o.push_str(&format!("\n## Result\n\n{}\n", r.run.summary.trim()));
    }
    if !r.saw.is_empty() {
        o.push_str("\n## What it saw\n\n");
        for l in &r.saw {
            o.push_str(&format!("- {}\n", one_line(l)));
        }
    }
    o.push_str("\n## Steps\n\n");
    if steps.is_empty() {
        o.push_str("No steps were recorded for this run.\n");
    }
    for s in steps {
        let secs = s.finished_at.map(|f| (f - s.started_at).max(0));
        o.push_str(&format!("{}. [{}] {}", s.idx, status_word(&s.status), one_line(&s.label)));
        if let Some(t) = secs.filter(|t| *t > 0) {
            o.push_str(&format!(" ({t}s)"));
        }
        if !s.detail.is_empty() {
            o.push_str(&format!(" - {}", one_line(&s.detail)));
        }
        if s.undone_at.is_some() {
            o.push_str(" - undone");
        }
        o.push('\n');
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn run(s: &Store, task: &str) -> i64 {
        s.start_run(None, task, "openrouter", "m").unwrap()
    }

    #[test]
    fn migration_adds_tables_and_columns_and_is_idempotent_on_reopen() {
        let dir = std::env::temp_dir().join(format!("mm-timeline-{}-{}", std::process::id(), now_ts()));
        let path = dir.join("db.sqlite");
        // An old database: only the first two migrations applied, with a run in it.
        {
            let conn = rusqlite::Connection::open_with_flags(
                {
                    std::fs::create_dir_all(&dir).unwrap();
                    &path
                },
                rusqlite::OpenFlags::default(),
            )
            .unwrap();
            conn.execute_batch(crate::MIGRATIONS[0]).unwrap();
            conn.execute_batch(crate::MIGRATIONS[1]).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute("INSERT INTO runs(task,provider,model,started_at) VALUES('old','p','m',1)", []).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let r = s.timeline_run(1).unwrap().unwrap();
        assert_eq!(r.run.task, "old");
        assert_eq!(r.origin, "local");
        assert!(r.mode_intent.is_empty() && !r.early && r.saw.is_empty());
        s.upsert_step(1, 1, "press", "Press OK", "ok", "").unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.run_steps(1).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn steps_upsert_from_running_to_ok() {
        let s = store();
        let id = run(&s, "t");
        s.upsert_step(id, 1, "press", "Press Send", "running", "").unwrap();
        s.upsert_step(id, 1, "press", "Press Send", "ok", "").unwrap();
        s.upsert_step(id, 2, "bridge", "Move a to the Trash", "failed", "denied").unwrap();
        let st = s.run_steps(id).unwrap();
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].status, "ok");
        assert!(st[0].finished_at.is_some());
        assert_eq!(st[1].detail, "denied");
    }

    #[test]
    fn undo_attaches_to_latest_step_and_marks_once() {
        let s = store();
        let id = run(&s, "t");
        s.upsert_step(id, 1, "bridge", "a", "ok", "").unwrap();
        s.upsert_step(id, 2, "bridge", "b", "ok", "").unwrap();
        s.set_latest_step_undo(id, r#"{"kind":"untrash"}"#).unwrap();
        assert!(s.step(id, 1).unwrap().unwrap().undo.is_none());
        assert!(s.step(id, 2).unwrap().unwrap().undo.is_some());
        s.mark_step_undone(id, 2).unwrap();
        assert!(s.step(id, 2).unwrap().unwrap().undone_at.is_some());
    }

    #[test]
    fn saw_keeps_the_last_lines_and_skips_repeats() {
        let s = store();
        let id = run(&s, "t");
        s.append_saw(id, "Mail - Inbox").unwrap();
        s.append_saw(id, "Mail - Inbox").unwrap();
        for i in 0..60 {
            s.append_saw(id, &format!("screen {i}")).unwrap();
        }
        let r = s.timeline_run(id).unwrap().unwrap();
        assert_eq!(r.saw.len(), SAW_LINES);
        assert_eq!(r.saw.last().unwrap(), "screen 59");
    }

    #[test]
    fn filter_by_text_status_and_needs_you() {
        let s = store();
        let a = run(&s, "Email Sam about 100% of it");
        let b = run(&s, "Tidy Downloads");
        let c = run(&s, "Play music");
        s.finish_run(a, "done", "sent", 3, 0.01, 1, 1).unwrap();
        s.finish_run(b, "failed", "", 2, 0.0, 1, 1).unwrap();
        s.finish_run(c, "stopped", "", 1, 0.0, 1, 1).unwrap();
        s.upsert_step(c, 1, "press", "Press Play button", "ok", "").unwrap();
        let f = |q: &str, st: &str| s.timeline_runs(&RunFilter { query: q.into(), status: st.into(), limit: 0 }).unwrap().into_iter().map(|r| r.run.id).collect::<Vec<_>>();
        assert_eq!(f("", "all"), vec![c, b, a]);
        assert_eq!(f("", "done"), vec![a]);
        assert_eq!(f("", "failed"), vec![b]);
        assert_eq!(f("", "stopped"), vec![c]);
        assert_eq!(f("100%", ""), vec![a]);
        assert_eq!(f("100_", ""), Vec::<i64>::new(), "LIKE wildcards are escaped");
        assert_eq!(f("play button", ""), vec![c], "step labels are searched");
        assert!(s.timeline_runs(&RunFilter { status: "bogus".into(), ..Default::default() }).is_err());
        s.add_pending_question(Some(b), "Which folder?", "needs you").unwrap();
        assert_eq!(f("", "needs-you"), vec![b]);
    }

    #[test]
    fn pending_questions_resolve_once() {
        let s = store();
        let id = s.add_pending_question(None, "Send it?", "confirm").unwrap();
        assert_eq!(s.pending_questions(true).unwrap().len(), 1);
        s.resolve_question(id, "dismissed").unwrap();
        assert!(s.pending_questions(true).unwrap().is_empty());
        assert_eq!(s.pending_questions(false).unwrap()[0].answer.as_deref(), Some("dismissed"));
        assert!(s.resolve_question(id, "again").is_err());
    }

    #[test]
    fn markdown_export_format() {
        let r = TimelineRun {
            run: Run {
                id: 7,
                chat_id: None,
                task: "Email Sam\nthat I am late".into(),
                provider: "openrouter".into(),
                model: "gemini".into(),
                status: "done".into(),
                summary: "Drafted the email.".into(),
                steps: 2,
                cost_usd: 0.0042,
                tokens_in: 1,
                tokens_out: 1,
                started_at: 1_700_000_000,
                finished_at: Some(1_700_000_018),
            },
            origin: "scheduled".into(),
            mode_intent: "do".into(),
            early: true,
            saw: vec!["Mail - Inbox (42 elements)".into()],
        };
        let steps = vec![
            StepRec { run_id: 7, idx: 1, tool: "press".into(), label: "Press New Message".into(), status: "ok".into(), detail: String::new(), started_at: 100, finished_at: Some(102), undo: None, undone_at: None },
            StepRec { run_id: 7, idx: 2, tool: "bridge".into(), label: "Move a.txt to the Trash".into(), status: "ok".into(), detail: String::new(), started_at: 103, finished_at: Some(103), undo: Some("{}".into()), undone_at: Some(200) },
        ];
        let md = run_markdown(&r, &steps);
        for e in [
            "# Email Sam that I am late\n",
            "- Status: Done\n",
            "- Duration: 18s\n",
            "- Model: gemini (openrouter)\n",
            "- Cost: $0.0042\n",
            "- Started from: scheduled\n",
            "- Mode: Do it\n",
            "- Started early, while you were still speaking\n",
            "## Result\n\nDrafted the email.\n",
            "## What it saw\n\n- Mail - Inbox (42 elements)\n",
            "## Steps\n\n1. [ok] Press New Message (2s)\n",
        ] {
            assert!(md.contains(e), "missing {e:?} in\n{md}");
        }
        assert!(md.contains("2. [ok] Move a.txt to the Trash - undone"), "{md}");
    }

    #[test]
    fn export_for_a_run_without_steps_says_so() {
        let s = store();
        let id = run(&s, "Quick one");
        let md = s.export_run_markdown(id).unwrap();
        assert!(md.contains("No steps were recorded"));
        assert!(s.export_run_markdown(999).is_err());
    }
}
