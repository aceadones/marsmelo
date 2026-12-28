//! Local SQLite store for Marsmelo: chats, memory, skills, schedules, runs, settings, connectors.

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Local};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};

mod appnotes;
pub mod early;
mod memory;
pub mod schedule;
pub mod secrets;
pub mod timeline;
mod text;
mod trust;

pub use appnotes::{KnownApp, Trap};
pub use schedule::Spec;
pub use secrets::{SECRET_MARKER, SecretBackend};
pub use trust::{AppRule, ModelRequest};
pub use timeline::{PendingQuestion, RunFilter, StepRec, TimelineRun};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub chat_id: i64,
    pub role: String,
    pub content: String,
    pub meta: Option<serde_json::Value>,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryKind {
    User,
    Note,
}

impl MemoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryKind::User => "user",
            MemoryKind::Note => "note",
        }
    }
}

impl FromStr for MemoryKind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_lowercase().as_str() {
            "user" => Ok(MemoryKind::User),
            "note" => Ok(MemoryKind::Note),
            other => bail!("unknown memory kind \"{other}\" (expected user or note)"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Memory {
    pub id: i64,
    pub kind: MemoryKind,
    pub content: String,
    pub source: String,
    pub uses: i64,
    pub created_at: i64,
    pub last_used: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Skill {
    pub id: i64,
    pub name: String,
    pub trigger: String,
    pub steps_json: String,
    pub uses: i64,
    pub successes: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    pub id: i64,
    pub name: String,
    pub task: String,
    pub spec: String,
    pub human: String,
    pub enabled: bool,
    pub next_run: Option<i64>,
    pub last_run: Option<i64>,
    pub last_status: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub id: i64,
    pub chat_id: Option<i64>,
    pub task: String,
    pub provider: String,
    pub model: String,
    pub status: String,
    pub summary: String,
    pub steps: i64,
    pub cost_usd: f64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// Milliseconds from the first heard word (or the run start) to the first action.
    pub time_to_first_action_ms: Option<i64>,
    /// The early-start path fired for this run.
    pub early: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpendSummary {
    pub days: i64,
    pub runs: i64,
    pub cost_usd: f64,
    pub tokens_in: i64,
    pub tokens_out: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Connector {
    pub id: i64,
    pub name: String,
    /// "mcp-stdio" | "mcp-http" | "agent". For "mcp-http", `command` is the server's address, `args`
    /// says where its key goes and `env` holds `API_KEY` or `OAUTH`.
    pub kind: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub enabled: bool,
    pub created_at: i64,
}

/// Never prints an env value: those are tokens.
impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connector")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("command", &self.command)
            .field("args", &self.args)
            .field("env_keys", &self.env.keys().collect::<Vec<_>>())
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl Connector {
    /// The same connector with every env value blanked, safe to hand to the screen.
    /// Saving it back keeps the stored secrets (an empty value means "keep what is saved").
    pub fn redacted(&self) -> Connector {
        let mut c = self.clone();
        for v in c.env.values_mut() {
            v.clear();
        }
        c
    }
}

/// What a run (and its chat) says when Marsmelo closed or crashed in the middle of it.
pub const CUT_OFF: &str = "Marsmelo closed before this was finished. Ask again to carry on.";

const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE chats (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    meta TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX idx_messages_chat ON messages(chat_id, id);
CREATE TABLE memories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    content TEXT NOT NULL,
    norm TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT '',
    uses INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_used INTEGER
);
CREATE INDEX idx_memories_kind_norm ON memories(kind, norm);
CREATE TABLE skills (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    trigger TEXT NOT NULL,
    norm_trigger TEXT NOT NULL UNIQUE,
    steps_json TEXT NOT NULL,
    uses INTEGER NOT NULL DEFAULT 0,
    successes INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE schedules (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    task TEXT NOT NULL,
    spec TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    next_run INTEGER,
    last_run INTEGER,
    last_status TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_id INTEGER REFERENCES chats(id) ON DELETE SET NULL,
    task TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running',
    summary TEXT NOT NULL DEFAULT '',
    steps INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL NOT NULL DEFAULT 0,
    tokens_in INTEGER NOT NULL DEFAULT 0,
    tokens_out INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL,
    finished_at INTEGER
);
CREATE INDEX idx_runs_started ON runs(started_at);
CREATE TABLE connectors (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    command TEXT NOT NULL,
    args TEXT NOT NULL DEFAULT '[]',
    env TEXT NOT NULL DEFAULT '{}',
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);
"#,
// Where a run came from: local | scheduled | phone | telegram.
"ALTER TABLE runs ADD COLUMN origin TEXT NOT NULL DEFAULT 'local';",
// Timeline: per-step history, what it saw, queued questions (see timeline.rs).
timeline::MIGRATION,
];

pub(crate) fn now_ts() -> i64 {
    Local::now().timestamp()
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
    /// Where connector tokens live (the Keychain). None keeps them in the database (tests only).
    secrets: Option<Arc<dyn SecretBackend>>,
}

impl Store {
    /// Open the database with connector tokens kept in the database itself (tests, tools).
    pub fn open(path: &std::path::Path) -> Result<Store> {
        Self::open_inner(path, None)
    }

    /// Open the database with connector tokens kept in `secrets` (the Keychain). Tokens an older
    /// version left in the database are moved there now.
    pub fn open_with_secrets(path: &std::path::Path, secrets: Arc<dyn SecretBackend>) -> Result<Store> {
        Self::open_inner(path, Some(secrets))
    }

    fn open_inner(path: &std::path::Path, secrets: Option<Arc<dyn SecretBackend>>) -> Result<Store> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        // The database is for this user only; SQLite gives its journal files the same mode.
        mm_sys::fsperm::create_private_file(path)?;
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))?;
        for ext in ["db-wal", "db-shm", "sqlite-wal", "sqlite-shm"] {
            let _ = mm_sys::fsperm::private_file(&path.with_extension(ext));
        }
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let mut shm = path.as_os_str().to_owned();
        shm.push("-shm");
        let _ = mm_sys::fsperm::private_file(std::path::Path::new(&wal));
        let _ = mm_sys::fsperm::private_file(std::path::Path::new(&shm));
        let store = Self::init(conn, secrets)?;
        store.move_connector_secrets()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?, None)
    }

    /// An in-memory store with its own secret backend (tests).
    pub fn open_in_memory_with_secrets(secrets: Arc<dyn SecretBackend>) -> Result<Store> {
        Self::init(Connection::open_in_memory()?, Some(secrets))
    }

    fn init(mut conn: Connection, secrets: Option<Arc<dyn SecretBackend>>) -> Result<Store> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        // Deleted and replaced content is zeroed, so an old token does not linger in free pages.
        conn.pragma_update(None, "secure_delete", true)?;
        migrate(&mut conn)?;
        trust::ensure(&conn)?;
        early::ensure_schema(&conn)?;
        Ok(Store { conn: Arc::new(Mutex::new(conn)), secrets })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---------- settings ----------

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------- chats ----------

    pub fn create_chat(&self, title: &str) -> Result<Chat> {
        let now = now_ts();
        let c = self.lock();
        c.execute(
            "INSERT INTO chats(title,created_at,updated_at) VALUES(?1,?2,?2)",
            params![title, now],
        )?;
        Ok(Chat { id: c.last_insert_rowid(), title: title.to_string(), created_at: now, updated_at: now })
    }

    pub fn get_chat(&self, id: i64) -> Result<Option<Chat>> {
        let c = self.lock();
        let mut st = c.prepare("SELECT id,title,created_at,updated_at FROM chats WHERE id=?1")?;
        let mut rows = st.query_map([id], |r| {
            Ok(Chat { id: r.get(0)?, title: r.get(1)?, created_at: r.get(2)?, updated_at: r.get(3)? })
        })?;
        Ok(rows.next().transpose()?)
    }

    /// The last `limit` messages of a chat, oldest first.
    pub fn recent_messages(&self, chat_id: i64, limit: usize) -> Result<Vec<Message>> {
        let mut m = self.messages(chat_id)?;
        let n = m.len().saturating_sub(limit);
        Ok(m.split_off(n))
    }

    pub fn list_chats(&self, limit: usize) -> Result<Vec<Chat>> {
        let c = self.lock();
        let mut st = c.prepare(
            "SELECT id,title,created_at,updated_at FROM chats ORDER BY updated_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(Chat { id: r.get(0)?, title: r.get(1)?, created_at: r.get(2)?, updated_at: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn rename_chat(&self, id: i64, title: &str) -> Result<()> {
        self.lock().execute("UPDATE chats SET title=?2 WHERE id=?1", params![id, title])?;
        Ok(())
    }

    pub fn delete_chat(&self, id: i64) -> Result<()> {
        let mut c = self.lock();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM messages WHERE chat_id=?1", [id])?;
        tx.execute("DELETE FROM chats WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn add_message(
        &self,
        chat_id: i64,
        role: &str,
        content: &str,
        meta: Option<&serde_json::Value>,
    ) -> Result<Message> {
        let now = now_ts();
        let meta_text = meta.map(serde_json::to_string).transpose()?;
        let mut c = self.lock();
        let tx = c.transaction()?;
        let bumped = tx.execute("UPDATE chats SET updated_at=?2 WHERE id=?1", params![chat_id, now])?;
        if bumped == 0 {
            bail!("chat {chat_id} not found");
        }
        tx.execute(
            "INSERT INTO messages(chat_id,role,content,meta,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![chat_id, role, content, meta_text, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Message {
            id,
            chat_id,
            role: role.to_string(),
            content: content.to_string(),
            meta: meta.cloned(),
            created_at: now,
        })
    }

    pub fn messages(&self, chat_id: i64) -> Result<Vec<Message>> {
        let c = self.lock();
        let mut st = c.prepare(
            "SELECT id,chat_id,role,content,meta,created_at FROM messages WHERE chat_id=?1 ORDER BY id ASC",
        )?;
        let rows = st.query_map([chat_id], |r| {
            let meta: Option<String> = r.get(4)?;
            Ok(Message {
                id: r.get(0)?,
                chat_id: r.get(1)?,
                role: r.get(2)?,
                content: r.get(3)?,
                meta: meta.and_then(|s| serde_json::from_str(&s).ok()),
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- schedules ----------

    pub fn add_schedule(&self, name: &str, task: &str, spec: &str) -> Result<Schedule> {
        if task.trim().is_empty() {
            bail!("a routine needs something to do");
        }
        let parsed = schedule::parse(spec)?;
        let now = Local::now();
        let next = schedule::next_after(&parsed, now);
        if next.is_none() {
            bail!("that time is already in the past: {parsed}");
        }
        let canonical = parsed.canonical();
        let c = self.lock();
        c.execute(
            "INSERT INTO schedules(name,task,spec,enabled,next_run,created_at) VALUES(?1,?2,?3,1,?4,?5)",
            params![name, task, canonical, next.map(|d| d.timestamp()), now.timestamp()],
        )?;
        get_schedule(&c, c.last_insert_rowid())
    }

    pub fn list_schedules(&self) -> Result<Vec<Schedule>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("{SCHEDULE_SELECT} ORDER BY id ASC"))?;
        let rows = st.query_map([], schedule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_schedule_enabled(&self, id: i64, enabled: bool) -> Result<()> {
        let c = self.lock();
        if enabled {
            let s = get_schedule(&c, id)?;
            let Some(next) = schedule::next_after(&schedule::parse(&s.spec)?, Local::now()) else {
                // On but never due again: it would look alive and never run.
                anyhow::bail!("The time of this one-time routine has passed. Add it again with a new time, or use Run now.");
            };
            let next = next.timestamp();
            c.execute("UPDATE schedules SET enabled=1,next_run=?2 WHERE id=?1", params![id, next])?;
        } else {
            c.execute("UPDATE schedules SET enabled=0 WHERE id=?1", [id])?;
        }
        Ok(())
    }

    pub fn delete_schedule(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM schedules WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn due_schedules(&self, now: DateTime<Local>) -> Result<Vec<Schedule>> {
        let c = self.lock();
        let mut st = c.prepare(&format!(
            "{SCHEDULE_SELECT} WHERE enabled=1 AND next_run IS NOT NULL AND next_run<=?1 ORDER BY next_run ASC, id ASC"
        ))?;
        let rows = st.query_map([now.timestamp()], schedule_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Atomically take a due occurrence so two tickers never run it twice.
    /// Moves next_run forward (or disables a one-shot) only if it still equals
    /// `expected_next`. Returns false if someone else claimed it first.
    pub fn claim_schedule(&self, id: i64, now: DateTime<Local>, expected_next: i64) -> Result<bool> {
        let c = self.lock();
        let s = get_schedule(&c, id)?;
        let spec = schedule::parse(&s.spec)?;
        let n = match schedule::next_after(&spec, now) {
            Some(next) => c.execute(
                "UPDATE schedules SET last_run=?2,last_status='running',next_run=?3 WHERE id=?1 AND next_run=?4",
                params![id, now.timestamp(), next.timestamp(), expected_next],
            )?,
            None => c.execute(
                "UPDATE schedules SET last_run=?2,last_status='running',next_run=NULL,enabled=0 WHERE id=?1 AND next_run=?3",
                params![id, now.timestamp(), expected_next],
            )?,
        };
        Ok(n == 1)
    }

    pub fn set_schedule_status(&self, id: i64, status: &str) -> Result<()> {
        self.lock().execute("UPDATE schedules SET last_status=?2 WHERE id=?1", params![id, status])?;
        Ok(())
    }

    /// Manual "Run now": record the time and outcome together, leaving next_run alone.
    pub fn mark_schedule_manual_run(&self, id: i64, now: DateTime<Local>, status: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE schedules SET last_run=?2,last_status=?3 WHERE id=?1",
            params![id, now.timestamp(), status],
        )?;
        Ok(())
    }

    /// Schedules still marked "running" long after they were claimed belong to a
    /// ticker or app that was killed: show them as "interrupted". A one-shot
    /// stays disabled (its occurrence is not silently re-run: the outside effect
    /// is unknown), but now says what happened.
    pub fn interrupt_stale_schedules(&self, older_than_secs: i64) -> Result<usize> {
        let cutoff = chrono::Local::now().timestamp() - older_than_secs;
        Ok(self.lock().execute(
            "UPDATE schedules SET last_status='interrupted' WHERE last_status='running' AND (last_run IS NULL OR last_run < ?1)",
            [cutoff],
        )?)
    }

    /// Runs started more than `older_than_secs` ago that never ended are marked interrupted.
    pub fn close_stale_runs(&self, older_than_secs: i64) -> Result<usize> {
        self.cut_off_runs("started_at < ?1", chrono::Local::now().timestamp() - older_than_secs)
    }

    /// Every run that never ended is marked interrupted. Only right when no other
    /// Marsmelo process can still be working on one.
    pub fn close_unfinished_runs(&self) -> Result<usize> {
        self.cut_off_runs("started_at <= ?1", chrono::Local::now().timestamp())
    }

    /// Marsmelo is closing while this run is still going.
    pub fn cut_off_run(&self, id: i64) -> Result<bool> {
        Ok(self.cut_off_runs("id = ?1", id)? > 0)
    }

    /// Close runs that were cut off: the run and its open step say so, the run ends when its
    /// last step did, and its chat gets an answer (otherwise the next request in that chat
    /// would find the old task still open and might do it again).
    fn cut_off_runs(&self, which: &str, arg: i64) -> Result<usize> {
        let mut c = self.lock();
        let tx = c.transaction()?;
        let runs: Vec<(i64, Option<i64>)> = tx
            .prepare(&format!("SELECT id,chat_id FROM runs WHERE finished_at IS NULL AND {which}"))?
            .query_map([arg], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, chat) in &runs {
            tx.execute(
                "UPDATE run_steps SET status='failed',detail=?2,finished_at=started_at WHERE run_id=?1 AND finished_at IS NULL",
                params![id, "cut off: Marsmelo closed"],
            )?;
            tx.execute(
                "UPDATE runs SET status='interrupted',summary=CASE WHEN summary='' THEN ?2 ELSE summary END,
                   steps=MAX(steps,(SELECT COUNT(*) FROM run_steps WHERE run_id=?1 AND status='ok')),
                   finished_at=MAX(started_at,COALESCE((SELECT MAX(finished_at) FROM run_steps WHERE run_id=?1),started_at))
                 WHERE id=?1",
                params![id, CUT_OFF],
            )?;
            let Some(chat) = chat else { continue };
            let last: Option<String> = tx
                .query_row("SELECT role FROM messages WHERE chat_id=?1 ORDER BY id DESC LIMIT 1", [chat], |r| r.get(0))
                .optional()?;
            if last.as_deref() == Some("user") {
                let meta = serde_json::json!({"run_id": id, "status": "interrupted"}).to_string();
                tx.execute(
                    "INSERT INTO messages(chat_id,role,content,meta,created_at) VALUES(?1,'assistant',?2,?3,?4)",
                    params![chat, CUT_OFF, meta, now_ts()],
                )?;
            }
        }
        tx.commit()?;
        Ok(runs.len())
    }

    pub fn mark_schedule_ran(&self, id: i64, now: DateTime<Local>, status: &str) -> Result<()> {
        let c = self.lock();
        let s = get_schedule(&c, id)?;
        let spec = schedule::parse(&s.spec)?;
        match schedule::next_after(&spec, now) {
            Some(next) => c.execute(
                "UPDATE schedules SET last_run=?2,last_status=?3,next_run=?4 WHERE id=?1",
                params![id, now.timestamp(), status, next.timestamp()],
            )?,
            None => c.execute(
                "UPDATE schedules SET last_run=?2,last_status=?3,next_run=NULL,enabled=0 WHERE id=?1",
                params![id, now.timestamp(), status],
            )?,
        };
        Ok(())
    }

    // ---------- runs ----------

    pub fn start_run(&self, chat_id: Option<i64>, task: &str, provider: &str, model: &str) -> Result<i64> {
        let c = self.lock();
        c.execute(
            "INSERT INTO runs(chat_id,task,provider,model,status,started_at) VALUES(?1,?2,?3,?4,'running',?5)",
            params![chat_id, task, provider, model, now_ts()],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Record where a run came from (local, scheduled, phone, telegram).
    pub fn set_run_origin(&self, id: i64, origin: &str) -> Result<()> {
        self.lock().execute("UPDATE runs SET origin=?1 WHERE id=?2", params![origin, id])?;
        Ok(())
    }

    pub fn run_origin(&self, id: i64) -> Result<String> {
        Ok(self.lock().query_row("SELECT origin FROM runs WHERE id=?1", [id], |r| r.get(0))?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_run(
        &self,
        id: i64,
        status: &str,
        summary: &str,
        steps: i64,
        cost_usd: f64,
        tokens_in: i64,
        tokens_out: i64,
    ) -> Result<()> {
        let n = self.lock().execute(
            "UPDATE runs SET status=?2,summary=?3,steps=?4,cost_usd=?5,tokens_in=?6,tokens_out=?7,finished_at=?8 WHERE id=?1",
            params![id, status, summary, steps, cost_usd, tokens_in, tokens_out, now_ts()],
        )?;
        if n == 0 {
            bail!("run {id} not found");
        }
        Ok(())
    }

    /// Add what was spent on a run after it was finished (learning from it).
    pub fn add_run_cost(&self, id: i64, cost_usd: f64, tokens_in: i64, tokens_out: i64) -> Result<()> {
        self.lock().execute("UPDATE runs SET cost_usd=cost_usd+?2,tokens_in=tokens_in+?3,tokens_out=tokens_out+?4 WHERE id=?1", params![id, cost_usd, tokens_in, tokens_out])?;
        Ok(())
    }

    pub fn list_runs(&self, limit: usize) -> Result<Vec<Run>> {
        let c = self.lock();
        let mut st = c.prepare(
            "SELECT runs.id,chat_id,task,provider,model,status,summary,steps,cost_usd,tokens_in,tokens_out,started_at,finished_at,e.ttfa_ms,COALESCE(e.early,0)
             FROM runs LEFT JOIN run_early e ON e.run_id=runs.id ORDER BY started_at DESC, runs.id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(Run {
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
                time_to_first_action_ms: r.get(13)?,
                early: r.get::<_, i64>(14)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn spend_summary(&self, days: i64) -> Result<SpendSummary> {
        let since = now_ts() - days.max(0) * 86_400;
        let (runs, cost_usd, tokens_in, tokens_out) = self.lock().query_row(
            "SELECT COUNT(*), COALESCE(SUM(cost_usd),0.0), COALESCE(SUM(tokens_in),0), COALESCE(SUM(tokens_out),0)
             FROM runs WHERE started_at>=?1",
            [since],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
        )?;
        Ok(SpendSummary { days, runs, cost_usd, tokens_in, tokens_out })
    }

    // ---------- connectors ----------

    pub fn delete_connector(&self, id: i64) -> Result<()> {
        let keys = self.stored_env_keys(id);
        self.lock().execute("DELETE FROM connectors WHERE id=?1", [id])?;
        self.forget_connector_secrets(id, keys.iter().map(String::as_str));
        Ok(())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if v as usize > MIGRATIONS.len() {
        bail!("database schema v{v} is newer than this build supports (v{})", MIGRATIONS.len());
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(v as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

const SCHEDULE_SELECT: &str =
    "SELECT id,name,task,spec,enabled,next_run,last_run,last_status,created_at FROM schedules";

fn schedule_row(r: &Row<'_>) -> rusqlite::Result<Schedule> {
    let spec: String = r.get(3)?;
    let human = schedule::parse(&spec).map(|s| s.to_string()).unwrap_or_else(|_| spec.clone());
    Ok(Schedule {
        id: r.get(0)?,
        name: r.get(1)?,
        task: r.get(2)?,
        spec,
        human,
        enabled: r.get(4)?,
        next_run: r.get(5)?,
        last_run: r.get(6)?,
        last_status: r.get(7)?,
        created_at: r.get(8)?,
    })
}

fn get_schedule(c: &Connection, id: i64) -> Result<Schedule> {
    c.query_row(&format!("{SCHEDULE_SELECT} WHERE id=?1"), [id], schedule_row)
        .optional()?
        .ok_or_else(|| anyhow!("schedule {id} not found"))
}

const CONNECTOR_SELECT: &str = "SELECT id,name,kind,command,args,env,enabled,created_at FROM connectors";

fn connector_row(r: &Row<'_>) -> rusqlite::Result<Connector> {
    let args: String = r.get(4)?;
    let env: String = r.get(5)?;
    Ok(Connector {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: r.get(2)?,
        command: r.get(3)?,
        args: serde_json::from_str(&args).unwrap_or_default(),
        env: serde_json::from_str(&env).unwrap_or_default(),
        enabled: r.get(6)?,
        created_at: r.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn store_is_send_sync_clone() {
        fn check<T: Send + Sync + Clone>() {}
        check::<Store>();
    }

    #[test]
    fn open_creates_dirs_and_persists() {
        let dir = std::env::temp_dir().join(format!("mm-store-test-{}-{}", std::process::id(), now_ts()));
        let path = dir.join("nested/db.sqlite");
        {
            let s = Store::open(&path).unwrap();
            s.set_setting("k", "v").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get_setting("k").unwrap().as_deref(), Some("v"));
        let v: i64 = s.lock().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn settings_roundtrip() {
        let s = store();
        assert_eq!(s.get_setting("a").unwrap(), None);
        s.set_setting("a", "1").unwrap();
        s.set_setting("a", "2").unwrap();
        assert_eq!(s.get_setting("a").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn chats_and_messages() {
        let s = store();
        let a = s.create_chat("first").unwrap();
        let b = s.create_chat("second").unwrap();
        // make `a` clearly older, then add a message to bump it
        s.lock().execute("UPDATE chats SET updated_at=updated_at-100", []).unwrap();
        assert_eq!(s.list_chats(10).unwrap()[0].id, b.id);
        let meta = serde_json::json!({"tool": "click"});
        let m = s.add_message(a.id, "user", "hello", Some(&meta)).unwrap();
        s.add_message(a.id, "assistant", "hi", None).unwrap();
        assert_eq!(m.meta.as_ref(), Some(&meta));
        let chats = s.list_chats(10).unwrap();
        assert_eq!(chats[0].id, a.id, "message bumps chat to the top");
        assert_eq!(s.list_chats(1).unwrap().len(), 1);
        let msgs = s.messages(a.id).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].content, "hello");
        assert_eq!(msgs[0].meta.as_ref(), Some(&meta));
        assert!(msgs[1].meta.is_none());
        s.rename_chat(a.id, "renamed").unwrap();
        assert_eq!(s.list_chats(10).unwrap()[0].title, "renamed");
        s.delete_chat(a.id).unwrap();
        assert!(s.messages(a.id).unwrap().is_empty());
        assert_eq!(s.list_chats(10).unwrap().len(), 1);
        assert!(s.add_message(a.id, "user", "x", None).is_err());
    }

    #[test]
    fn a_cut_off_run_is_closed_everywhere_and_a_finished_one_is_left_alone() {
        let s = store();
        let chat = s.create_chat("c").unwrap().id;
        let done = s.start_run(Some(chat), "first", "p", "m").unwrap();
        s.add_message(chat, "user", "first", None).unwrap();
        s.add_message(chat, "assistant", "did it", None).unwrap();
        s.finish_run(done, "done", "did it", 1, 0.0, 0, 0).unwrap();
        let cut = s.start_run(Some(chat), "second", "p", "m").unwrap();
        s.add_message(chat, "user", "second", None).unwrap();
        s.upsert_step(cut, 0, "open_app", "Open Notes", "ok", "").unwrap();
        s.upsert_step(cut, 1, "wait", "Wait 20s", "running", "").unwrap();
        // Another process may still be on it: a fresh run is only closed when we know we are alone.
        assert_eq!(s.close_stale_runs(7200).unwrap(), 0);
        assert_eq!(s.close_unfinished_runs().unwrap(), 1);
        assert_eq!(s.close_unfinished_runs().unwrap(), 0, "closed once");
        let runs = s.list_runs(10).unwrap();
        let run = runs.iter().find(|r| r.id == cut).unwrap();
        assert_eq!((run.status.as_str(), run.summary.as_str(), run.steps), ("interrupted", CUT_OFF, 1));
        assert!(run.finished_at.is_some());
        assert_eq!(runs.iter().find(|r| r.id == done).unwrap().status, "done");
        let steps = s.run_steps(cut).unwrap();
        assert_eq!((steps[0].status.as_str(), steps[1].status.as_str()), ("ok", "failed"));
        assert!(steps[1].finished_at.is_some() && steps[1].detail.contains("closed"));
        // The chat has an answer, so the next request there does not find the old task still open.
        let msgs = s.recent_messages(chat, 10).unwrap();
        assert_eq!(msgs.len(), 4);
        assert_eq!((msgs[3].role.as_str(), msgs[3].content.as_str()), ("assistant", CUT_OFF));
    }

    #[test]
    fn manual_run_keeps_next_run_and_stale_claims_become_interrupted() {
        let s = store();
        let sc = s.add_schedule("r", "open Mail", "every 2h").unwrap();
        let now = Local::now();
        s.mark_schedule_manual_run(sc.id, now, "running").unwrap();
        let a = s.list_schedules().unwrap().remove(0);
        assert_eq!((a.last_run, a.last_status.as_deref(), a.next_run), (Some(now.timestamp()), Some("running"), sc.next_run));
        // Fresh claims are left alone; old ones are interrupted.
        assert_eq!(s.interrupt_stale_schedules(7200).unwrap(), 0);
        s.mark_schedule_manual_run(sc.id, now - Duration::hours(3), "running").unwrap();
        assert_eq!(s.interrupt_stale_schedules(7200).unwrap(), 1);
        assert_eq!(s.list_schedules().unwrap()[0].last_status.as_deref(), Some("interrupted"));

        // A one-shot whose ticker died stays disabled but says so.
        let one = s.add_schedule("once", "open Mail", "every 2h").unwrap();
        s.claim_schedule(one.id, now - Duration::hours(3), one.next_run.unwrap()).unwrap();
        s.lock().execute("UPDATE schedules SET next_run=NULL, enabled=0 WHERE id=?1", [one.id]).unwrap();
        s.interrupt_stale_schedules(7200).unwrap();
        let o = s.list_schedules().unwrap().into_iter().find(|x| x.id == one.id).unwrap();
        assert!(!o.enabled && o.next_run.is_none());
        assert_eq!(o.last_status.as_deref(), Some("interrupted"));
    }

    #[test]
    fn schedule_due_and_mark_flow() {
        let s = store();
        let sc = s.add_schedule("Standup", "open slack", "every 30m").unwrap();
        assert!(sc.enabled);
        assert_eq!(sc.human, "Every 30 minutes");
        assert_eq!(sc.spec, "every 30m");
        let next = sc.next_run.unwrap();
        assert!((next - (now_ts() + 1800)).abs() <= 2);

        let now = Local::now();
        assert!(s.due_schedules(now).unwrap().is_empty());
        let later = now + Duration::minutes(31);
        let due = s.due_schedules(later).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, sc.id);

        s.mark_schedule_ran(sc.id, later, "ok").unwrap();
        assert!(s.due_schedules(later).unwrap().is_empty());
        let after = &s.list_schedules().unwrap()[0];
        assert_eq!(after.last_run, Some(later.timestamp()));
        assert_eq!(after.last_status.as_deref(), Some("ok"));
        assert_eq!(after.next_run, Some((later + Duration::minutes(30)).timestamp()));

        // disabled schedules are never due; re-enabling recomputes next_run from now
        s.set_schedule_enabled(sc.id, false).unwrap();
        assert!(s.due_schedules(later + Duration::days(1)).unwrap().is_empty());
        s.set_schedule_enabled(sc.id, true).unwrap();
        let past = s.add_schedule("x", "open Mail", "in 1m").unwrap();
        s.set_schedule_enabled(past.id, false).unwrap();
        s.lock().execute("UPDATE schedules SET spec='once 2026-01-05 09:00' WHERE id=?1", [past.id]).unwrap();
        let e = s.set_schedule_enabled(past.id, true).unwrap_err().to_string();
        assert!(e.contains("has passed"), "{e}");
        assert!(!s.list_schedules().unwrap().iter().any(|r| r.id == past.id && r.enabled));
        s.delete_schedule(past.id).unwrap();
        let re = &s.list_schedules().unwrap()[0];
        assert!(re.enabled);
        assert!((re.next_run.unwrap() - (now_ts() + 1800)).abs() <= 2);

        s.delete_schedule(sc.id).unwrap();
        assert!(s.list_schedules().unwrap().is_empty());
    }

    #[test]
    fn once_schedule_finishes_and_disables() {
        let s = store();
        let sc = s.add_schedule("Remind", "ping", "in 20m").unwrap();
        assert!(sc.spec.starts_with("once "));
        assert!(sc.human.starts_with("Once on "));
        let fire = Local.timestamp_opt(sc.next_run.unwrap(), 0).unwrap();
        assert_eq!(s.due_schedules(fire).unwrap().len(), 1);
        s.mark_schedule_ran(sc.id, fire, "ok").unwrap();
        let after = &s.list_schedules().unwrap()[0];
        assert!(!after.enabled);
        assert_eq!(after.next_run, None);
        assert!(s.due_schedules(fire + Duration::days(1)).unwrap().is_empty());
    }

    #[test]
    fn schedule_validation() {
        let s = store();
        assert!(s.add_schedule("x", "y", "whenever").is_err());
        assert!(s.add_schedule("x", "y", "once 2001-01-01 09:00").is_err());
        let sc = s.add_schedule("x", "y", "every monday at 10am").unwrap();
        assert_eq!(sc.human, "Mondays at 10:00 AM");
        assert_eq!(sc.spec, "mon 10:00");
    }

    #[test]
    fn runs_and_spend() {
        let s = store();
        let chat = s.create_chat("c").unwrap();
        let r1 = s.start_run(Some(chat.id), "task one", "anthropic", "sonnet").unwrap();
        let r2 = s.start_run(None, "task two", "openai", "gpt").unwrap();
        let old = s.start_run(None, "ancient", "openai", "gpt").unwrap();
        s.finish_run(r1, "done", "did it", 5, 0.25, 1000, 200).unwrap();
        s.finish_run(r2, "failed", "oops", 2, 0.10, 500, 50).unwrap();
        s.finish_run(old, "done", "old", 1, 9.0, 9000, 900).unwrap();
        s.lock()
            .execute("UPDATE runs SET started_at=?2 WHERE id=?1", params![old, now_ts() - 10 * 86_400])
            .unwrap();

        let runs = s.list_runs(10).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].id, r2, "newest first");
        let first = runs.iter().find(|r| r.id == r1).unwrap();
        assert_eq!(first.status, "done");
        assert_eq!(first.chat_id, Some(chat.id));
        assert!(first.finished_at.is_some());
        assert_eq!(s.list_runs(1).unwrap().len(), 1);

        let sum = s.spend_summary(7).unwrap();
        assert_eq!(sum.runs, 2);
        assert!((sum.cost_usd - 0.35).abs() < 1e-9);
        assert_eq!((sum.tokens_in, sum.tokens_out), (1500, 250));
        let all = s.spend_summary(30).unwrap();
        assert_eq!(all.runs, 3);
        assert!((all.cost_usd - 9.35).abs() < 1e-9);

        // deleting a chat keeps its runs
        s.delete_chat(chat.id).unwrap();
        assert_eq!(s.list_runs(10).unwrap().len(), 3);
    }

    #[test]
    fn connectors_upsert() {
        let s = store();
        let mut env = BTreeMap::new();
        env.insert("TOKEN".to_string(), "abc".to_string());
        let c = Connector {
            id: 0,
            name: "fs".into(),
            kind: "mcp-stdio".into(),
            command: "npx".into(),
            args: vec!["-y".into(), "server-fs".into()],
            env,
            enabled: true,
            created_at: 0,
        };
        let saved = s.upsert_connector(&c).unwrap();
        assert!(saved.id > 0);
        assert_eq!(saved.args, c.args);
        assert_eq!(saved.env.get("TOKEN").map(String::as_str), Some("abc"));
        assert!(saved.created_at > 0);

        let mut upd = saved.clone();
        upd.enabled = false;
        upd.command = "node".into();
        let again = s.upsert_connector(&upd).unwrap();
        assert_eq!(again.id, saved.id);
        assert!(!again.enabled);
        assert_eq!(again.command, "node");

        // inserting by an existing name updates instead of failing
        let by_name = s.upsert_connector(&Connector { command: "bun".into(), ..c.clone() }).unwrap();
        assert_eq!(by_name.id, saved.id);
        assert_eq!(by_name.command, "bun");
        assert_eq!(s.list_connectors().unwrap().len(), 1);

        let other = s
            .upsert_connector(&Connector { name: "claude".into(), kind: "agent".into(), ..c })
            .unwrap();
        assert_eq!(s.list_connectors().unwrap().len(), 2);
        s.delete_connector(other.id).unwrap();
        assert_eq!(s.list_connectors().unwrap().len(), 1);
    }

    #[test]
    fn memory_kind_parse() {
        assert_eq!("user".parse::<MemoryKind>().unwrap(), MemoryKind::User);
        assert_eq!("Note".parse::<MemoryKind>().unwrap(), MemoryKind::Note);
        assert!("x".parse::<MemoryKind>().is_err());
        assert_eq!(serde_json::to_string(&MemoryKind::User).unwrap(), "\"user\"");
    }
}
