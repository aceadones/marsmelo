//! What MarsMelo has learned about each app on this computer: its menus (read the first time it works
//! there), what the person has it do there, and what once went round in circles. It learns only from its own
//! work. It never watches the person, and everything stays in the local database.

use crate::{Store, now_ts};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS known_apps (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    bundle TEXT NOT NULL DEFAULT '',
    menus TEXT NOT NULL DEFAULT '',
    menus_at INTEGER NOT NULL DEFAULT 0,
    first_seen INTEGER NOT NULL,
    last_used INTEGER NOT NULL DEFAULT 0,
    tasks INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS app_habits (
    app TEXT NOT NULL COLLATE NOCASE,
    step TEXT NOT NULL,
    times INTEGER NOT NULL DEFAULT 1,
    last_used INTEGER NOT NULL,
    PRIMARY KEY (app, step)
);
CREATE TABLE IF NOT EXISTS app_traps (
    app TEXT NOT NULL COLLATE NOCASE,
    trap TEXT NOT NULL,
    way_out TEXT NOT NULL DEFAULT '',
    at INTEGER NOT NULL,
    PRIMARY KEY (app, trap)
);
"#;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct KnownApp {
    pub name: String,
    pub bundle: String,
    pub has_menus: bool,
    pub first_seen: i64,
    pub last_used: i64,
    pub tasks: i64,
    /// What it is used for most: ("New session", 4).
    pub habits: Vec<(String, i64)>,
    pub traps: Vec<Trap>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Trap {
    pub trap: String,
    pub way_out: String,
}

/// Steps kept per app; the least used ones make room.
const MAX_STEPS: i64 = 60;
/// An app updates now and then: its menus are read again after two weeks.
pub const MENUS_FRESH: i64 = 14 * 86_400;

impl Store {
    /// Note the apps on this computer. Returns the names that were not known before.
    pub fn note_apps(&self, apps: &[(String, String)]) -> Result<Vec<String>> {
        let mut c = self.lock();
        let tx = c.transaction()?;
        let mut new = vec![];
        for (name, bundle) in apps {
            let n = tx.execute("INSERT OR IGNORE INTO known_apps(name,bundle,first_seen) VALUES(?1,?2,?3)", params![name, bundle, now_ts()])?;
            if n > 0 {
                new.push(name.clone());
            }
        }
        tx.commit()?;
        Ok(new)
    }

    pub fn app_bundle(&self, name: &str) -> Result<Option<String>> {
        Ok(self.lock().query_row("SELECT bundle FROM known_apps WHERE name=?1 AND bundle<>''", [name], |r| r.get(0)).optional()?)
    }

    pub fn save_app_menus(&self, name: &str, menus: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO known_apps(name,menus,menus_at,first_seen) VALUES(?1,?2,?3,?3)
             ON CONFLICT(name) DO UPDATE SET menus=?2, menus_at=?3",
            params![name, menus, now_ts()],
        )?;
        Ok(())
    }

    /// The menus read earlier, if that is not too long ago.
    pub fn app_menus(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row("SELECT menus FROM known_apps WHERE name=?1 AND menus<>'' AND menus_at>?2", params![name, now_ts() - MENUS_FRESH], |r| r.get(0))
            .optional()?)
    }

    /// A task that worked used these steps in this app.
    pub fn add_app_steps(&self, app: &str, steps: &[String]) -> Result<()> {
        if app.trim().is_empty() {
            return Ok(());
        }
        let now = now_ts();
        let mut c = self.lock();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO known_apps(name,first_seen,last_used,tasks) VALUES(?1,?2,?2,1)
             ON CONFLICT(name) DO UPDATE SET last_used=?2, tasks=tasks+1",
            params![app, now],
        )?;
        for s in steps {
            tx.execute(
                "INSERT INTO app_habits(app,step,last_used) VALUES(?1,?2,?3)
                 ON CONFLICT(app,step) DO UPDATE SET times=times+1, last_used=?3",
                params![app, s, now],
            )?;
        }
        tx.execute(
            "DELETE FROM app_habits WHERE app=?1 AND step NOT IN
             (SELECT step FROM app_habits WHERE app=?1 ORDER BY times DESC, last_used DESC LIMIT ?2)",
            params![app, MAX_STEPS],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn add_app_trap(&self, app: &str, trap: &str, way_out: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO app_traps(app,trap,way_out,at) VALUES(?1,?2,?3,?4)
             ON CONFLICT(app,trap) DO UPDATE SET way_out=CASE WHEN ?3<>'' THEN ?3 ELSE way_out END, at=?4",
            params![app, trap, way_out, now_ts()],
        )?;
        Ok(())
    }

    /// The steps used most in an app, at least `min` times each.
    pub fn app_habits(&self, app: &str, min: i64, limit: i64) -> Result<Vec<(String, i64)>> {
        let c = self.lock();
        let mut q = c.prepare("SELECT step,times FROM app_habits WHERE app=?1 AND times>=?2 ORDER BY times DESC, last_used DESC LIMIT ?3")?;
        let rows = q.query_map(params![app, min, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn app_traps(&self, app: &str) -> Result<Vec<Trap>> {
        let c = self.lock();
        let mut q = c.prepare("SELECT trap,way_out FROM app_traps WHERE app=?1 ORDER BY at DESC LIMIT 5")?;
        let rows = q.query_map([app], |r| Ok(Trap { trap: r.get(0)?, way_out: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every app MarsMelo has worked in, most recent first (for the Memory page).
    pub fn known_apps(&self) -> Result<Vec<KnownApp>> {
        let list: Vec<KnownApp> = {
            let c = self.lock();
            let mut q = c.prepare("SELECT name,bundle,menus<>'',first_seen,last_used,tasks FROM known_apps ORDER BY last_used DESC, name COLLATE NOCASE")?;
            let rows = q.query_map([], |r| {
                Ok(KnownApp { name: r.get(0)?, bundle: r.get(1)?, has_menus: r.get(2)?, first_seen: r.get(3)?, last_used: r.get(4)?, tasks: r.get(5)?, habits: vec![], traps: vec![] })
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        list.into_iter()
            .map(|mut a| {
                if a.tasks > 0 {
                    a.habits = self.app_habits(&a.name, 1, 5)?;
                    a.traps = self.app_traps(&a.name)?;
                }
                Ok(a)
            })
            .collect()
    }

    /// Forget what was learned in one app, or in all of them.
    pub fn forget_app(&self, app: Option<&str>) -> Result<()> {
        let c = self.lock();
        for (table, col) in [("app_habits", "app"), ("app_traps", "app")] {
            match app {
                Some(a) => c.execute(&format!("DELETE FROM {table} WHERE {col}=?1"), [a])?,
                None => c.execute(&format!("DELETE FROM {table}"), [])?,
            };
        }
        match app {
            Some(a) => c.execute("UPDATE known_apps SET menus='',menus_at=0,tasks=0,last_used=0 WHERE name=?1", [a])?,
            None => c.execute("UPDATE known_apps SET menus='',menus_at=0,tasks=0,last_used=0", [])?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_apps_are_noticed_once() {
        let s = Store::open_in_memory().unwrap();
        let a = |n: &str| (n.to_string(), format!("com.x.{n}"));
        assert_eq!(s.note_apps(&[a("Notes"), a("Figma")]).unwrap(), ["Notes", "Figma"]);
        assert_eq!(s.note_apps(&[a("Notes"), a("Figma"), a("Slack")]).unwrap(), ["Slack"]);
    }

    #[test]
    fn it_learns_what_is_used_and_forgets_on_request() {
        let s = Store::open_in_memory().unwrap();
        s.note_apps(&[("Claude".into(), "com.anthropic.claudefordesktop".into())]).unwrap();
        s.save_app_menus("Claude", "File: New Session (cmd+n)").unwrap();
        assert_eq!(s.app_menus("claude").unwrap().as_deref(), Some("File: New Session (cmd+n)"), "whatever the case");
        let steps = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        s.add_app_steps("Claude", &steps(&["Press \"New session\"", "Fill \"Prompt\""])).unwrap();
        s.add_app_steps("Claude", &steps(&["Press \"New session\""])).unwrap();
        assert_eq!(s.app_habits("Claude", 2, 5).unwrap(), [("Press \"New session\"".to_string(), 2)]);
        s.add_app_trap("Figma", "New design file, Close", "").unwrap();
        s.add_app_trap("Figma", "New design file, Close", "Press \"Continue with Starter\"").unwrap();
        s.add_app_trap("Figma", "New design file, Close", "").unwrap();
        assert_eq!(s.app_traps("Figma").unwrap()[0].way_out, "Press \"Continue with Starter\"", "a way out is kept");
        let all = s.known_apps().unwrap();
        assert_eq!((all[0].name.as_str(), all[0].tasks, all[0].has_menus), ("Claude", 2, true));
        s.forget_app(Some("Claude")).unwrap();
        assert!(s.app_habits("Claude", 1, 5).unwrap().is_empty() && s.app_menus("Claude").unwrap().is_none());
        assert_eq!(s.app_traps("Figma").unwrap().len(), 1);
        s.forget_app(None).unwrap();
        assert!(s.app_traps("Figma").unwrap().is_empty());
    }
}
