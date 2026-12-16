//! Memory ("learns about the user") and skills (learned routines).

use crate::text::{normalize, overlap, words};
use crate::{Memory, MemoryKind, Skill, Store, now_ts};
use anyhow::{Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};

const MEMORY_SELECT: &str = "SELECT id,kind,content,source,uses,created_at,last_used FROM memories";
const SKILL_SELECT: &str =
    "SELECT id,name,trigger,steps_json,uses,successes,created_at,updated_at FROM skills";

fn memory_row(r: &Row<'_>) -> rusqlite::Result<Memory> {
    let kind: String = r.get(1)?;
    Ok(Memory {
        id: r.get(0)?,
        kind: kind.parse().unwrap_or(MemoryKind::Note),
        content: r.get(2)?,
        source: r.get(3)?,
        uses: r.get(4)?,
        created_at: r.get(5)?,
        last_used: r.get(6)?,
    })
}

fn skill_row(r: &Row<'_>) -> rusqlite::Result<Skill> {
    Ok(Skill {
        id: r.get(0)?,
        name: r.get(1)?,
        trigger: r.get(2)?,
        steps_json: r.get(3)?,
        uses: r.get(4)?,
        successes: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

fn get_memory(c: &Connection, id: i64) -> Result<Memory> {
    c.query_row(&format!("{MEMORY_SELECT} WHERE id=?1"), [id], memory_row)
        .optional()?
        .ok_or_else(|| anyhow!("memory {id} not found"))
}

fn get_skill(c: &Connection, id: i64) -> Result<Skill> {
    c.query_row(&format!("{SKILL_SELECT} WHERE id=?1"), [id], skill_row)
        .optional()?
        .ok_or_else(|| anyhow!("skill {id} not found"))
}

impl Store {
    // ---------- memory ----------

    pub fn add_memory(&self, kind: MemoryKind, content: &str, source: &str) -> Result<Memory> {
        let content = content.trim();
        if content.is_empty() {
            bail!("memory content is empty");
        }
        let norm = normalize(content);
        let now = now_ts();
        let c = self.lock();
        let existing: Option<i64> = c
            .query_row(
                "SELECT id FROM memories WHERE kind=?1 AND norm=?2 ORDER BY id LIMIT 1",
                params![kind.as_str(), norm],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            c.execute("UPDATE memories SET uses=uses+1,last_used=?2 WHERE id=?1", params![id, now])?;
            return get_memory(&c, id);
        }
        c.execute(
            "INSERT INTO memories(kind,content,norm,source,uses,created_at) VALUES(?1,?2,?3,?4,0,?5)",
            params![kind.as_str(), content, norm, source, now],
        )?;
        get_memory(&c, c.last_insert_rowid())
    }

    pub fn list_memories(&self, kind: Option<MemoryKind>) -> Result<Vec<Memory>> {
        let c = self.lock();
        let rows = match kind {
            Some(k) => {
                let mut st =
                    c.prepare(&format!("{MEMORY_SELECT} WHERE kind=?1 ORDER BY created_at DESC, id DESC"))?;
                st.query_map([k.as_str()], memory_row)?.collect::<rusqlite::Result<Vec<_>>>()?
            }
            None => {
                let mut st = c.prepare(&format!("{MEMORY_SELECT} ORDER BY created_at DESC, id DESC"))?;
                st.query_map([], memory_row)?.collect::<rusqlite::Result<Vec<_>>>()?
            }
        };
        Ok(rows)
    }

    pub fn update_memory(&self, id: i64, content: &str) -> Result<()> {
        let content = content.trim();
        if content.is_empty() {
            bail!("memory content is empty");
        }
        self.lock().execute(
            "UPDATE memories SET content=?2,norm=?3 WHERE id=?1",
            params![id, content, normalize(content)],
        )?;
        Ok(())
    }

    /// An edit made by the person: like `update_memory`, and the row becomes theirs
    /// ("you") if the agent wrote it, so tidying never rewrites or removes their text.
    pub fn edit_memory_by_user(&self, id: i64, content: &str) -> Result<()> {
        self.update_memory(id, content)?;
        self.lock().execute("UPDATE memories SET source='you' WHERE id=?1 AND source IN ('agent','reflection')", [id])?;
        Ok(())
    }

    pub fn delete_memory(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM memories WHERE id=?1", [id])?;
        Ok(())
    }

    /// All User memories first (most used first, at most limit/2), then Note memories ranked
    /// by word overlap with the query (notes with no overlap are skipped). Bumps `uses`/`last_used`.
    pub fn relevant_memories(&self, query: &str, limit: usize) -> Result<Vec<Memory>> {
        if limit == 0 {
            return Ok(vec![]);
        }
        let qwords = words(query);
        let now = now_ts();
        let c = self.lock();

        let mut st = c.prepare(&format!(
            "{MEMORY_SELECT} WHERE kind='user' ORDER BY uses DESC, created_at DESC, id DESC LIMIT ?1"
        ))?;
        let mut out: Vec<Memory> =
            st.query_map([(limit / 2) as i64], memory_row)?.collect::<rusqlite::Result<_>>()?;
        drop(st);

        let mut st = c.prepare(&format!("{MEMORY_SELECT} WHERE kind='note'"))?;
        let notes: Vec<Memory> = st.query_map([], memory_row)?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        let mut scored: Vec<(usize, Memory)> = notes
            .into_iter()
            .map(|m| (overlap(&qwords, &words(&m.content)), m))
            .filter(|(s, _)| *s > 0)
            .collect();
        scored.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then(b.uses.cmp(&a.uses))
                .then(b.created_at.cmp(&a.created_at))
                .then(b.id.cmp(&a.id))
        });
        let room = limit - out.len();
        out.extend(scored.into_iter().take(room).map(|(_, m)| m));

        for m in &mut out {
            c.execute("UPDATE memories SET uses=uses+1,last_used=?2 WHERE id=?1", params![m.id, now])?;
            m.uses += 1;
            m.last_used = Some(now);
        }
        Ok(out)
    }

    // ---------- skills ----------

    pub fn save_skill(&self, name: &str, trigger: &str, steps_json: &str) -> Result<Skill> {
        let (name, trigger) = (name.trim(), trigger.trim());
        if trigger.is_empty() {
            bail!("skill trigger is empty");
        }
        let norm = normalize(trigger);
        let now = now_ts();
        let c = self.lock();
        let existing: Option<i64> = c
            .query_row("SELECT id FROM skills WHERE norm_trigger=?1", [&norm], |r| r.get(0))
            .optional()?;
        let id = match existing {
            Some(id) => {
                c.execute(
                    "UPDATE skills SET name=?2,steps_json=?3,updated_at=?4 WHERE id=?1",
                    params![id, name, steps_json, now],
                )?;
                id
            }
            None => {
                c.execute(
                    "INSERT INTO skills(name,trigger,norm_trigger,steps_json,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?5,?5)",
                    params![name, trigger, norm, steps_json, now],
                )?;
                c.last_insert_rowid()
            }
        };
        get_skill(&c, id)
    }

    pub fn find_skills(&self, query: &str, limit: usize) -> Result<Vec<Skill>> {
        let qwords = words(query);
        if qwords.is_empty() || limit == 0 {
            return Ok(vec![]);
        }
        let all = self.list_skills()?;
        let mut scored: Vec<(usize, Skill)> = all
            .into_iter()
            .map(|s| (overlap(&qwords, &words(&format!("{} {}", s.trigger, s.name))), s))
            .filter(|(sc, _)| *sc > 0)
            .collect();
        scored.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then(b.successes.cmp(&a.successes))
                .then(b.uses.cmp(&a.uses))
                .then(b.updated_at.cmp(&a.updated_at))
                .then(b.id.cmp(&a.id))
        });
        Ok(scored.into_iter().take(limit).map(|(_, s)| s).collect())
    }

    pub fn list_skills(&self) -> Result<Vec<Skill>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("{SKILL_SELECT} ORDER BY updated_at DESC, id DESC"))?;
        Ok(st.query_map([], skill_row)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_skill(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM skills WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn record_skill_use(&self, id: i64, ok: bool) -> Result<()> {
        self.lock().execute(
            "UPDATE skills SET uses=uses+1, successes=successes+?2 WHERE id=?1",
            params![id, i64::from(ok)],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn memory_dedupes_by_normalized_text() {
        let s = store();
        let a = s.add_memory(MemoryKind::User, "  Likes dark   mode. ", "chat").unwrap();
        assert_eq!(a.content, "Likes dark   mode.");
        assert_eq!(a.uses, 0);
        let b = s.add_memory(MemoryKind::User, "likes DARK mode!", "chat").unwrap();
        assert_eq!(b.id, a.id);
        assert_eq!(b.uses, 1);
        assert!(b.last_used.is_some());
        // different kind is not a duplicate
        let c = s.add_memory(MemoryKind::Note, "likes dark mode", "chat").unwrap();
        assert_ne!(c.id, a.id);
        assert_eq!(s.list_memories(None).unwrap().len(), 2);
        assert_eq!(s.list_memories(Some(MemoryKind::User)).unwrap().len(), 1);
        assert!(s.add_memory(MemoryKind::Note, "   ", "x").is_err());
    }

    #[test]
    fn memory_update_delete_and_order() {
        let s = store();
        let a = s.add_memory(MemoryKind::Note, "first", "").unwrap();
        let b = s.add_memory(MemoryKind::Note, "second", "").unwrap();
        assert_eq!(s.list_memories(None).unwrap()[0].id, b.id, "newest first");
        s.update_memory(a.id, "first edited").unwrap();
        assert!(s.list_memories(None).unwrap().iter().any(|m| m.content == "first edited"));
        // dedupe uses the updated text
        assert_eq!(s.add_memory(MemoryKind::Note, "First Edited.", "").unwrap().id, a.id);
        s.delete_memory(a.id).unwrap();
        assert_eq!(s.list_memories(None).unwrap().len(), 1);
    }

    #[test]
    fn relevant_memories_ranking() {
        let s = store();
        let u1 = s.add_memory(MemoryKind::User, "Name is Amal", "").unwrap();
        let u2 = s.add_memory(MemoryKind::User, "Lives in Dubai", "").unwrap();
        let u3 = s.add_memory(MemoryKind::User, "Prefers short replies", "").unwrap();
        let n_both = s.add_memory(MemoryKind::Note, "Invoices are in the Finance folder on the desktop", "").unwrap();
        let n_one = s.add_memory(MemoryKind::Note, "The desktop wallpaper is blue", "").unwrap();
        let _n_none = s.add_memory(MemoryKind::Note, "Coffee order: flat white", "").unwrap();
        // make u2 most used
        s.lock().execute("UPDATE memories SET uses=5 WHERE id=?1", [u2.id]).unwrap();

        let got = s.relevant_memories("find the invoices in finance folder on desktop", 6).unwrap();
        let ids: Vec<i64> = got.iter().map(|m| m.id).collect();
        // users capped at limit/2 = 3, most used first; then notes by overlap; zero overlap skipped
        assert_eq!(ids[0], u2.id);
        assert!(ids[1..3].contains(&u1.id) && ids[1..3].contains(&u3.id));
        assert_eq!(&ids[3..], &[n_both.id, n_one.id]);
        // bumped
        assert_eq!(got[0].uses, 6);
        assert!(got[0].last_used.is_some());
        let stored = s.list_memories(Some(MemoryKind::Note)).unwrap();
        assert_eq!(stored.iter().find(|m| m.id == n_both.id).unwrap().uses, 1);
        assert_eq!(stored.iter().find(|m| m.content.starts_with("Coffee")).unwrap().uses, 0);
    }

    #[test]
    fn relevant_memories_limits() {
        let s = store();
        for i in 0..5 {
            s.add_memory(MemoryKind::User, &format!("fact {i}"), "").unwrap();
        }
        assert_eq!(s.relevant_memories("anything", 4).unwrap().len(), 2);
        assert!(s.relevant_memories("anything", 0).unwrap().is_empty());
    }

    #[test]
    fn relevant_memories_ties_by_uses_then_recency() {
        let s = store();
        let old = s.add_memory(MemoryKind::Note, "spreadsheet budget notes", "").unwrap();
        let newer = s.add_memory(MemoryKind::Note, "spreadsheet budget ideas", "").unwrap();
        s.lock().execute("UPDATE memories SET created_at=created_at-100 WHERE id=?1", [old.id]).unwrap();
        let got = s.relevant_memories("budget spreadsheet", 2).unwrap();
        assert_eq!(got[0].id, newer.id);
        s.lock().execute("UPDATE memories SET uses=9 WHERE id=?1", [old.id]).unwrap();
        let got = s.relevant_memories("budget spreadsheet", 2).unwrap();
        assert_eq!(got[0].id, old.id);
    }

    #[test]
    fn skills_save_replace_find() {
        let s = store();
        let a = s
            .save_skill("Weekly report", "send the weekly sales report", r#"[{"step":1}]"#)
            .unwrap();
        let b = s.save_skill("Clean desktop", "tidy my desktop files", "[]").unwrap();
        // same normalized trigger replaces name and steps
        let a2 = s
            .save_skill("Sales report v2", " Send the weekly SALES report! ", r#"[{"step":2}]"#)
            .unwrap();
        assert_eq!(a2.id, a.id);
        assert_eq!(a2.name, "Sales report v2");
        assert_eq!(a2.steps_json, r#"[{"step":2}]"#);
        assert_eq!(a2.trigger, a.trigger);
        assert_eq!(s.list_skills().unwrap().len(), 2);

        let found = s.find_skills("please send the sales report to my boss", 5).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, a.id);
        assert!(s.find_skills("book a flight", 5).unwrap().is_empty());
        assert!(s.find_skills("the and", 5).unwrap().is_empty());

        // best match first
        let both = s.find_skills("tidy desktop files and send the weekly sales report", 5).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(s.find_skills("desktop files weekly report", 1).unwrap().len(), 1);
        // name also matches
        assert_eq!(s.find_skills("clean", 5).unwrap()[0].id, b.id);

        s.record_skill_use(a.id, true).unwrap();
        s.record_skill_use(a.id, false).unwrap();
        let a3 = s.list_skills().unwrap().into_iter().find(|x| x.id == a.id).unwrap();
        assert_eq!((a3.uses, a3.successes), (2, 1));
        s.delete_skill(a.id).unwrap();
        assert_eq!(s.list_skills().unwrap().len(), 1);
        assert!(s.save_skill("x", "  ", "[]").is_err());
    }
}
