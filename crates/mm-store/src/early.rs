//! Early-start bookkeeping: how fast a run started, which spoken phrases missed the instant
//! list but turned out to be one simple action (suggestions), and the shortcuts the person
//! saved from them. These tables are created on open (`CREATE TABLE IF NOT EXISTS`), so they
//! never collide with the numbered migrations.

use super::{Store, now_ts};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_early (
            run_id INTEGER PRIMARY KEY,
            ttfa_ms INTEGER,
            early INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS instant_suggestions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            norm TEXT NOT NULL UNIQUE,
            phrase TEXT NOT NULL,
            action_json TEXT NOT NULL,
            label TEXT NOT NULL,
            count INTEGER NOT NULL DEFAULT 1,
            dismissed INTEGER NOT NULL DEFAULT 0,
            last_seen INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS shortcuts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            norm TEXT NOT NULL UNIQUE,
            phrase TEXT NOT NULL,
            action_json TEXT NOT NULL,
            label TEXT NOT NULL,
            created_at INTEGER NOT NULL
         );",
    )?;
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Suggestion {
    pub id: i64,
    pub phrase: String,
    /// The single action it resolved to, as JSON (an `mm_instant::Action`).
    pub action_json: String,
    pub label: String,
    pub count: i64,
    pub last_seen: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Shortcut {
    pub id: i64,
    pub phrase: String,
    pub norm: String,
    pub action_json: String,
    pub label: String,
    pub created_at: i64,
}

impl Store {
    /// Remember how fast a run started: ms from the first heard word (or the run start) to its first action.
    pub fn set_run_early(&self, run_id: i64, ttfa_ms: i64, early: bool) -> Result<()> {
        self.lock().execute(
            "INSERT INTO run_early(run_id,ttfa_ms,early) VALUES(?1,?2,?3)
             ON CONFLICT(run_id) DO UPDATE SET ttfa_ms=excluded.ttfa_ms, early=excluded.early",
            params![run_id, ttfa_ms, early as i64],
        )?;
        // The Timeline reads this flag straight from the runs table.
        self.lock().execute("UPDATE runs SET early=?2 WHERE id=?1", params![run_id, early as i64])?;
        Ok(())
    }

    pub fn run_early(&self, run_id: i64) -> Result<Option<(i64, bool)>> {
        Ok(self
            .lock()
            .query_row("SELECT ttfa_ms, early FROM run_early WHERE run_id=?1", [run_id], |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get::<_, i64>(1)? != 0)))
            .optional()?)
    }

    /// A phrase that went to the model but was one simple action. Counts repeats.
    pub fn log_instant_miss(&self, norm: &str, phrase: &str, action_json: &str, label: &str) -> Result<()> {
        if norm.trim().is_empty() {
            return Ok(());
        }
        self.lock().execute(
            "INSERT INTO instant_suggestions(norm,phrase,action_json,label,count,last_seen) VALUES(?1,?2,?3,?4,1,?5)
             ON CONFLICT(norm) DO UPDATE SET count=count+1, last_seen=excluded.last_seen,
               action_json=excluded.action_json, label=excluded.label, phrase=excluded.phrase",
            params![norm, phrase, action_json, label, now_ts()],
        )?;
        Ok(())
    }

    /// Open suggestions (not dismissed, not already a shortcut), most repeated first.
    pub fn list_suggestions(&self, limit: usize) -> Result<Vec<Suggestion>> {
        let c = self.lock();
        let mut st = c.prepare(
            "SELECT id,phrase,action_json,label,count,last_seen FROM instant_suggestions
             WHERE dismissed=0 AND norm NOT IN (SELECT norm FROM shortcuts)
             ORDER BY count DESC, last_seen DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(Suggestion { id: r.get(0)?, phrase: r.get(1)?, action_json: r.get(2)?, label: r.get(3)?, count: r.get(4)?, last_seen: r.get(5)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn dismiss_suggestion(&self, id: i64) -> Result<()> {
        self.lock().execute("UPDATE instant_suggestions SET dismissed=1 WHERE id=?1", [id])?;
        Ok(())
    }

    /// Save a suggestion as a shortcut (it leaves the suggestion list).
    pub fn save_suggestion_as_shortcut(&self, id: i64) -> Result<Option<Shortcut>> {
        let row: Option<(String, String, String, String)> = self
            .lock()
            .query_row("SELECT norm,phrase,action_json,label FROM instant_suggestions WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        let Some((norm, phrase, action_json, label)) = row else { return Ok(None) };
        Ok(Some(self.add_shortcut(&norm, &phrase, &action_json, &label)?))
    }

    pub fn add_shortcut(&self, norm: &str, phrase: &str, action_json: &str, label: &str) -> Result<Shortcut> {
        let c = self.lock();
        c.execute(
            "INSERT INTO shortcuts(norm,phrase,action_json,label,created_at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(norm) DO UPDATE SET phrase=excluded.phrase, action_json=excluded.action_json, label=excluded.label",
            params![norm, phrase, action_json, label, now_ts()],
        )?;
        let s = c.query_row(
            "SELECT id,phrase,norm,action_json,label,created_at FROM shortcuts WHERE norm=?1",
            [norm],
            shortcut_row,
        )?;
        Ok(s)
    }

    pub fn list_shortcuts(&self) -> Result<Vec<Shortcut>> {
        let c = self.lock();
        let mut st = c.prepare("SELECT id,phrase,norm,action_json,label,created_at FROM shortcuts ORDER BY created_at DESC, id DESC")?;
        let rows = st.query_map([], shortcut_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn find_shortcut(&self, norm: &str) -> Result<Option<Shortcut>> {
        Ok(self
            .lock()
            .query_row("SELECT id,phrase,norm,action_json,label,created_at FROM shortcuts WHERE norm=?1", [norm], shortcut_row)
            .optional()?)
    }

    pub fn delete_shortcut(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM shortcuts WHERE id=?1", [id])?;
        Ok(())
    }
}

fn shortcut_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Shortcut> {
    Ok(Shortcut { id: r.get(0)?, phrase: r.get(1)?, norm: r.get(2)?, action_json: r.get(3)?, label: r.get(4)?, created_at: r.get(5)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_early_round_trips() {
        let s = Store::open_in_memory().unwrap();
        let id = s.start_run(None, "t", "p", "m").unwrap();
        assert_eq!(s.run_early(id).unwrap(), None);
        s.set_run_early(id, 420, true).unwrap();
        assert_eq!(s.run_early(id).unwrap(), Some((420, true)));
        s.set_run_early(id, 900, false).unwrap();
        assert_eq!(s.run_early(id).unwrap(), Some((900, false)));
        let r = s.list_runs(1).unwrap();
        assert_eq!(r[0].time_to_first_action_ms, Some(900));
        assert!(!r[0].early);
    }

    #[test]
    fn suggestions_count_and_become_shortcuts() {
        let s = Store::open_in_memory().unwrap();
        let act = r#"{"do":"open_app","name":"Notes","bundle":null}"#;
        s.log_instant_miss("jot something down", "Jot something down", act, "Open Notes").unwrap();
        s.log_instant_miss("jot something down", "jot something down", act, "Open Notes").unwrap();
        s.log_instant_miss("zoom around", "zoom around", act, "x").unwrap();
        let l = s.list_suggestions(10).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].count, 2, "most repeated first");
        let sc = s.save_suggestion_as_shortcut(l[0].id).unwrap().unwrap();
        assert_eq!(sc.norm, "jot something down");
        assert_eq!(s.list_suggestions(10).unwrap().len(), 1, "a saved shortcut leaves the list");
        assert_eq!(s.find_shortcut("jot something down").unwrap().unwrap().id, sc.id);
        s.dismiss_suggestion(l[1].id).unwrap();
        assert!(s.list_suggestions(10).unwrap().is_empty());
        s.delete_shortcut(sc.id).unwrap();
        assert!(s.find_shortcut("jot something down").unwrap().is_none());
        assert!(s.save_suggestion_as_shortcut(999).unwrap().is_none());
    }
}
