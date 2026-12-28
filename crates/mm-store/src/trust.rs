//! Control and trust tables: per-app rules, the log of what each model request sent,
//! and the helpers behind "Reset memory" and the daily budget.
//!
//! These tables are created with `CREATE TABLE IF NOT EXISTS` (not the numbered
//! migrations) so this module stays independent of other schema work.

use crate::{Store, now_ts};
use anyhow::{Result, bail};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS app_rules (
    key TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    level TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS model_requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id INTEGER,
    ts INTEGER NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    host TEXT NOT NULL DEFAULT '',
    bytes INTEGER NOT NULL DEFAULT 0,
    kinds TEXT NOT NULL DEFAULT '',
    local INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_model_requests_run ON model_requests(run_id, id);
"#;

pub(crate) fn ensure(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(crate::appnotes::SCHEMA)?;
    Ok(())
}

/// How much Marsmelo may do in one app or on one website.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppRule {
    /// A bundle id ("com.apple.Terminal") or a domain ("chase.com", "*.bank.example").
    pub key: String,
    /// "app" or "site".
    pub kind: String,
    /// "allowed" | "ask" | "never".
    pub level: String,
    pub label: String,
    pub is_default: bool,
}

/// One request to a model: what kind of data it carried, never the data itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelRequest {
    pub id: i64,
    pub run_id: Option<i64>,
    pub ts: i64,
    pub provider: String,
    pub model: String,
    pub host: String,
    pub bytes: i64,
    /// Comma-separated: text, ax_tree, screenshot.
    pub kinds: String,
    pub local: bool,
    pub blocked: bool,
}

const KEEP_REQUESTS: i64 = 5000;

impl Store {
    // ---------- app rules ----------

    pub fn list_app_rules(&self) -> Result<Vec<AppRule>> {
        let c = self.lock();
        let mut st = c.prepare("SELECT key,kind,level,label,is_default FROM app_rules ORDER BY kind, lower(label), key")?;
        let rows = st.query_map([], |r| {
            Ok(AppRule { key: r.get(0)?, kind: r.get(1)?, level: r.get(2)?, label: r.get(3)?, is_default: r.get::<_, i64>(4)? != 0 })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Add or change a rule. Editing a default marks it as the person's own choice.
    pub fn upsert_app_rule(&self, key: &str, kind: &str, level: &str, label: &str) -> Result<()> {
        self.put_rule(key, kind, level, label, false)
    }

    fn put_rule(&self, key: &str, kind: &str, level: &str, label: &str, is_default: bool) -> Result<()> {
        let key = key.trim();
        if key.is_empty() {
            bail!("a rule needs an app or a website");
        }
        if !["app", "site"].contains(&kind) {
            bail!("unknown rule kind {kind}");
        }
        if !["allowed", "ask", "never"].contains(&level) {
            bail!("unknown rule level {level}");
        }
        self.lock().execute(
            "INSERT INTO app_rules(key,kind,level,label,is_default,created_at) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(key) DO UPDATE SET kind=?2, level=?3, label=CASE WHEN ?4='' THEN label ELSE ?4 END, is_default=?5",
            params![key, kind, level, label, is_default as i64, now_ts()],
        )?;
        Ok(())
    }

    pub fn delete_app_rule(&self, key: &str) -> Result<()> {
        self.lock().execute("DELETE FROM app_rules WHERE key=?1", [key])?;
        Ok(())
    }

    /// Throw away every rule and write `defaults` (key, kind, level, label) instead.
    pub fn reset_app_rules(&self, defaults: &[(String, String, String, String)]) -> Result<()> {
        self.lock().execute("DELETE FROM app_rules", [])?;
        for (key, kind, level, label) in defaults {
            self.put_rule(key, kind, level, label, true)?;
        }
        Ok(())
    }

    // ---------- model requests ----------

    #[allow(clippy::too_many_arguments)]
    pub fn add_model_request(
        &self,
        run_id: Option<i64>,
        provider: &str,
        model: &str,
        host: &str,
        bytes: i64,
        kinds: &str,
        local: bool,
        blocked: bool,
    ) -> Result<i64> {
        let c = self.lock();
        c.execute(
            "INSERT INTO model_requests(run_id,ts,provider,model,host,bytes,kinds,local,blocked) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![run_id, now_ts(), provider, model, host, bytes, kinds, local as i64, blocked as i64],
        )?;
        let id = c.last_insert_rowid();
        // Keep the log bounded: it is metadata, not an archive.
        c.execute("DELETE FROM model_requests WHERE id <= ?1", [id - KEEP_REQUESTS])?;
        Ok(id)
    }

    /// Newest first.
    pub fn list_model_requests(&self, limit: usize) -> Result<Vec<ModelRequest>> {
        let c = self.lock();
        let mut st = c.prepare(
            "SELECT id,run_id,ts,provider,model,host,bytes,kinds,local,blocked FROM model_requests ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(ModelRequest {
                id: r.get(0)?,
                run_id: r.get(1)?,
                ts: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                host: r.get(5)?,
                bytes: r.get(6)?,
                kinds: r.get(7)?,
                local: r.get::<_, i64>(8)? != 0,
                blocked: r.get::<_, i64>(9)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_model_requests(&self) -> Result<()> {
        self.lock().execute("DELETE FROM model_requests", [])?;
        Ok(())
    }

    // ---------- reset memory ----------

    /// Forget everything learned: facts, notes and learned routines (skills).
    /// Chats, settings, schedules and connectors stay. Returns how many items went.
    pub fn wipe_memory(&self) -> Result<usize> {
        let c = self.lock();
        let m = c.execute("DELETE FROM memories", [])?;
        let s = c.execute("DELETE FROM skills", [])?;
        Ok(m + s)
    }

    // ---------- budget ----------

    /// Money spent by runs that started at or after `since` (unix seconds).
    pub fn spend_since(&self, since: i64) -> Result<f64> {
        Ok(self.lock().query_row("SELECT COALESCE(SUM(cost_usd),0.0) FROM runs WHERE started_at>=?1", [since], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryKind;

    #[test]
    fn rules_upsert_list_delete_and_reset() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.list_app_rules().unwrap().is_empty());
        s.upsert_app_rule("com.apple.Terminal", "app", "ask", "Terminal").unwrap();
        s.upsert_app_rule("chase.com", "site", "never", "").unwrap();
        s.upsert_app_rule("com.apple.Terminal", "app", "never", "").unwrap();
        let r = s.list_app_rules().unwrap();
        assert_eq!(r.len(), 2);
        let t = r.iter().find(|x| x.key == "com.apple.Terminal").unwrap();
        assert_eq!((t.level.as_str(), t.label.as_str(), t.is_default), ("never", "Terminal", false));
        assert!(s.upsert_app_rule("x", "app", "maybe", "").is_err());
        assert!(s.upsert_app_rule("", "app", "ask", "").is_err());
        s.delete_app_rule("chase.com").unwrap();
        assert_eq!(s.list_app_rules().unwrap().len(), 1);
        s.reset_app_rules(&[("a.b".into(), "app".into(), "ask".into(), "AB".into())]).unwrap();
        let r = s.list_app_rules().unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].is_default);
    }

    #[test]
    fn model_requests_are_logged_newest_first() {
        let s = Store::open_in_memory().unwrap();
        s.add_model_request(Some(1), "OpenRouter", "m", "openrouter.ai", 1200, "text,ax_tree", false, false).unwrap();
        s.add_model_request(Some(1), "Ollama", "llama", "localhost", 90, "text", true, false).unwrap();
        let l = s.list_model_requests(10).unwrap();
        assert_eq!(l[0].provider, "Ollama");
        assert!(l[0].local && !l[0].blocked);
        assert_eq!(l[1].kinds, "text,ax_tree");
        s.clear_model_requests().unwrap();
        assert!(s.list_model_requests(10).unwrap().is_empty());
    }

    #[test]
    fn wipe_memory_forgets_memories_and_skills_only() {
        let s = Store::open_in_memory().unwrap();
        s.add_memory(MemoryKind::User, "likes tea", "you").unwrap();
        s.save_skill("x", "open x", "[\"a\"]").unwrap();
        let chat = s.create_chat("keep me").unwrap();
        assert_eq!(s.wipe_memory().unwrap(), 2);
        assert!(s.list_memories(None).unwrap().is_empty());
        assert!(s.list_skills().unwrap().is_empty());
        assert!(s.get_chat(chat.id).unwrap().is_some());
    }

    #[test]
    fn spend_since_sums_runs_from_a_time() {
        let s = Store::open_in_memory().unwrap();
        let a = s.start_run(None, "t", "p", "m").unwrap();
        s.finish_run(a, "done", "", 1, 0.25, 1, 1).unwrap();
        let b = s.start_run(None, "t2", "p", "m").unwrap();
        s.finish_run(b, "done", "", 1, 0.5, 1, 1).unwrap();
        assert!((s.spend_since(0).unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(s.spend_since(now_ts() + 100).unwrap(), 0.0);
    }
}
