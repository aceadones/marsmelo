//! Connector tokens live in the system Keychain, never in the database.
//!
//! A connector's `env` holds tokens (a GitHub key, a Brave key). In the database each value is
//! replaced by [`SECRET_MARKER`]; the real value sits in the Keychain under
//! `connector/<id>/<NAME>`. Reading a connector for starting it puts the values back; reading it
//! for the screen ([`Connector::redacted`]) never does.
//!
//! Saving a connector whose env value is empty keeps the value already saved, so the screen can
//! send back what it was given without ever seeing a token.

use crate::{Connector, Store, connector_row, CONNECTOR_SELECT};
use anyhow::{Result, bail};
use rusqlite::params;
use std::collections::BTreeMap;

/// Stands in for a token in the database.
pub const SECRET_MARKER: &str = "keychain:v1";

/// Where tokens are kept. The app uses the Keychain; tests use a map.
pub trait SecretBackend: Send + Sync {
    fn get(&self, account: &str) -> Option<String>;
    /// Is something saved there? A store that may ask the person before giving a secret answers this without
    /// loading it.
    fn has(&self, account: &str) -> bool {
        self.get(account).is_some_and(|v| !v.trim().is_empty())
    }
    fn set(&self, account: &str, value: &str) -> Result<()>;
    fn delete(&self, account: &str);
}

fn account(id: i64, key: &str) -> String {
    format!("connector/{id}/{key}")
}

/// An env var name a program can read: letters, digits and `_`, not starting with a digit.
pub fn valid_env_name(name: &str) -> bool {
    let mut cs = name.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && name.len() <= 128 && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Store {
    /// The env var names saved for a connector (what the database holds, no values).
    pub(crate) fn stored_env_keys(&self, id: i64) -> Vec<String> {
        self.stored_env(id).map(|e| e.into_keys().collect()).unwrap_or_default()
    }

    fn stored_env(&self, id: i64) -> Option<BTreeMap<String, String>> {
        let c = self.lock();
        let json: String = c.query_row("SELECT env FROM connectors WHERE id=?1", [id], |r| r.get(0)).ok()?;
        serde_json::from_str(&json).ok()
    }

    /// Put the real values back into a connector read from the database.
    pub(crate) fn resolve_env(&self, id: i64, stored: BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (k, v) in stored {
            if v == SECRET_MARKER {
                if let Some(real) = self.secrets.as_ref().and_then(|b| b.get(&account(id, &k))) {
                    out.insert(k, real);
                }
                // A token deleted from the Keychain behind our back is simply missing.
            } else {
                out.insert(k, v);
            }
        }
        out
    }

    /// Replace one saved value of a connector (a refreshed sign-in token). Nothing happens when the
    /// connector is gone or never had that name, so a late refresh cannot bring a removed one back.
    pub fn set_connector_secret(&self, id: i64, key: &str, value: &str) -> Result<()> {
        let Some(mut env) = self.stored_env(id) else { return Ok(()) };
        if !env.contains_key(key) {
            return Ok(());
        }
        match &self.secrets {
            Some(b) => b.set(&account(id, key), value),
            None => {
                env.insert(key.to_string(), value.to_string());
                self.lock().execute("UPDATE connectors SET env=?2 WHERE id=?1", params![id, serde_json::to_string(&env)?])?;
                Ok(())
            }
        }
    }

    pub(crate) fn forget_connector_secrets<'a>(&self, id: i64, keys: impl Iterator<Item = &'a str>) {
        if let Some(b) = &self.secrets {
            for k in keys {
                b.delete(&account(id, k));
            }
        }
    }

    /// Insert or update a connector. Env values go to the Keychain; empty values keep what is saved.
    /// The connector returned has its real env, for starting it: hand [`Connector::redacted`] to the screen.
    pub fn upsert_connector(&self, cn: &Connector) -> Result<Connector> {
        if cn.name.trim().is_empty() {
            bail!("connector name is empty");
        }
        for k in cn.env.keys() {
            if !valid_env_name(k) {
                bail!("\"{k}\" is not a valid environment variable name (letters, digits and _)");
            }
        }
        if cn.env.values().any(|v| v == SECRET_MARKER) && self.secrets.is_none() {
            bail!("that value is reserved");
        }
        let args = serde_json::to_string(&cn.args)?;

        // Which row is this? By id, else by name (saving an existing name updates it).
        let existing: Option<i64> = {
            let c = self.lock();
            if cn.id != 0 {
                Some(cn.id)
            } else {
                c.query_row("SELECT id FROM connectors WHERE name=?1", [&cn.name], |r| r.get::<_, i64>(0)).ok()
            }
        };
        if cn.id != 0 && self.lock().query_row("SELECT 1 FROM connectors WHERE id=?1", [cn.id], |_| Ok(())).is_err() {
            bail!("connector {} not found", cn.id);
        }
        let old_stored = existing.and_then(|id| self.stored_env(id)).unwrap_or_default();
        let old_real = existing.map(|id| self.resolve_env(id, old_stored.clone())).unwrap_or_default();

        // The env to keep: a typed value wins; an empty one keeps the saved value (or is dropped).
        let mut real = BTreeMap::new();
        for (k, v) in &cn.env {
            if v.is_empty() || v == SECRET_MARKER {
                if let Some(old) = old_real.get(k) {
                    real.insert(k.clone(), old.clone());
                }
            } else {
                real.insert(k.clone(), v.clone());
            }
        }

        let stored: BTreeMap<&str, &str> = real.keys().map(|k| (k.as_str(), if self.secrets.is_some() { SECRET_MARKER } else { real[k].as_str() })).collect();
        let stored_json = serde_json::to_string(&stored)?;
        let old_json = serde_json::to_string(&old_stored)?;

        let (id, created) = {
            let c = self.lock();
            if let Some(id) = existing {
                c.execute(
                    "UPDATE connectors SET name=?2,kind=?3,command=?4,args=?5,env=?6,enabled=?7 WHERE id=?1",
                    params![id, cn.name, cn.kind, cn.command, args, stored_json, cn.enabled],
                )?;
                (id, false)
            } else {
                c.execute(
                    "INSERT INTO connectors(name,kind,command,args,env,enabled,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![cn.name, cn.kind, cn.command, args, stored_json, cn.enabled, crate::now_ts()],
                )?;
                (c.last_insert_rowid(), true)
            }
        };

        if let Some(b) = &self.secrets {
            let mut done: Vec<&String> = vec![];
            for (k, v) in &real {
                if let Err(e) = b.set(&account(id, k), v) {
                    // Do not leave a half-saved connector, and never fall back to the database.
                    for k in done {
                        if created {
                            b.delete(&account(id, k));
                        }
                    }
                    let c = self.lock();
                    if created {
                        let _ = c.execute("DELETE FROM connectors WHERE id=?1", [id]);
                    } else {
                        let _ = c.execute("UPDATE connectors SET env=?2 WHERE id=?1", params![id, old_json]);
                    }
                    return Err(e.context("could not keep the token in the Keychain, so nothing was saved"));
                }
                done.push(k);
            }
            // Tokens for names that are no longer in the env are forgotten.
            for k in old_stored.keys().filter(|k| !real.contains_key(*k)) {
                b.delete(&account(id, k));
            }
        }

        let row = {
            let c = self.lock();
            c.query_row(&format!("{CONNECTOR_SELECT} WHERE id=?1"), [id], connector_row)?
        };
        Ok(self.with_real_env(row))
    }

    fn with_real_env(&self, mut c: Connector) -> Connector {
        c.env = self.resolve_env(c.id, std::mem::take(&mut c.env));
        c
    }

    fn connector_rows(&self) -> Result<Vec<Connector>> {
        let c = self.lock();
        let mut st = c.prepare(&format!("{CONNECTOR_SELECT} ORDER BY id ASC"))?;
        let rows = st.query_map([], connector_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Every connector with its real env, for starting them. Not for the screen.
    pub fn list_connectors(&self) -> Result<Vec<Connector>> {
        Ok(self.connector_rows()?.into_iter().map(|c| self.with_real_env(c)).collect())
    }

    /// Every connector with blank env values, for the screen. Never resolves saved tokens.
    pub fn list_connectors_redacted(&self) -> Result<Vec<Connector>> {
        Ok(self.connector_rows()?.iter().map(Connector::redacted).collect())
    }

    /// Move tokens an older version left in the database into the Keychain, then scrub the old
    /// copy from the database file and its journal. Does nothing without a backend. A token that
    /// cannot be moved stays where it was and is tried again at the next start.
    pub(crate) fn move_connector_secrets(&self) -> Result<usize> {
        let Some(b) = &self.secrets else { return Ok(0) };
        let rows: Vec<(i64, String)> = {
            let c = self.lock();
            let mut st = c.prepare("SELECT id, env FROM connectors")?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut moved = 0;
        for (id, json) in rows {
            let Ok(env) = serde_json::from_str::<BTreeMap<String, String>>(&json) else { continue };
            let mut out = BTreeMap::new();
            let mut changed = false;
            for (k, v) in env {
                if v == SECRET_MARKER || v.is_empty() {
                    if v.is_empty() {
                        changed = true; // an empty value is not a secret: drop it
                    } else {
                        out.insert(k, v);
                    }
                } else if b.set(&account(id, &k), &v).is_ok() {
                    out.insert(k, SECRET_MARKER.to_string());
                    changed = true;
                    moved += 1;
                } else {
                    out.insert(k, v);
                }
            }
            if changed {
                self.lock().execute("UPDATE connectors SET env=?2 WHERE id=?1", params![id, serde_json::to_string(&out)?])?;
            }
        }
        if moved > 0 {
            // Fold the journal into the database so the old plaintext page images are gone.
            let c = self.lock();
            let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }
        Ok(moved)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A Keychain stand-in that can be told to refuse.
    #[derive(Default)]
    pub struct MapSecrets {
        pub map: Mutex<BTreeMap<String, String>>,
        pub refuse: Mutex<bool>,
    }
    impl SecretBackend for MapSecrets {
        fn get(&self, account: &str) -> Option<String> {
            self.map.lock().unwrap().get(account).cloned()
        }
        fn set(&self, account: &str, value: &str) -> Result<()> {
            if *self.refuse.lock().unwrap() {
                bail!("the Keychain is locked");
            }
            self.map.lock().unwrap().insert(account.into(), value.into());
            Ok(())
        }
        fn delete(&self, account: &str) {
            self.map.lock().unwrap().remove(account);
        }
    }

    fn conn(env: &[(&str, &str)]) -> Connector {
        Connector {
            id: 0,
            name: "github".into(),
            kind: "mcp-stdio".into(),
            command: "npx".into(),
            args: vec!["-y".into(), "server".into()],
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            enabled: true,
            created_at: 0,
        }
    }

    fn raw_env(s: &Store, id: i64) -> String {
        s.lock().query_row("SELECT env FROM connectors WHERE id=?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn tokens_go_to_the_keychain_and_not_the_database() {
        let kc = Arc::new(MapSecrets::default());
        let s = Store::open_in_memory_with_secrets(kc.clone()).unwrap();
        let saved = s.upsert_connector(&conn(&[("GITHUB_TOKEN", "ghp_supersecret123")])).unwrap();
        // The database holds a marker, the Keychain holds the value, the caller gets the value.
        let raw = raw_env(&s, saved.id);
        assert!(!raw.contains("ghp_supersecret123"), "{raw}");
        assert!(raw.contains(SECRET_MARKER));
        assert_eq!(kc.get(&format!("connector/{}/GITHUB_TOKEN", saved.id)).as_deref(), Some("ghp_supersecret123"));
        assert_eq!(saved.env["GITHUB_TOKEN"], "ghp_supersecret123");
        assert_eq!(s.list_connectors().unwrap()[0].env["GITHUB_TOKEN"], "ghp_supersecret123");
        // The screen's copy has the name and no value, and Debug never prints one.
        let red = &s.list_connectors_redacted().unwrap()[0];
        assert_eq!(red.env["GITHUB_TOKEN"], "");
        assert!(!format!("{saved:?}").contains("ghp_supersecret123"));
    }

    #[test]
    fn redacted_connector_listing_never_reads_the_secret_backend() {
        struct NoRead;
        impl SecretBackend for NoRead {
            fn get(&self, _: &str) -> Option<String> { panic!("secret lookup") }
            fn set(&self, _: &str, _: &str) -> Result<()> { panic!("secret write") }
            fn delete(&self, _: &str) { panic!("secret delete") }
        }
        let store = Store::open_in_memory_with_secrets(Arc::new(NoRead)).unwrap();
        store.lock().execute("INSERT INTO connectors(name,kind,command,env,created_at) VALUES('test','mcp-stdio','test','{\"TOKEN\":\"keychain:v1\"}',0)", []).unwrap();
        assert_eq!(store.list_connectors_redacted().unwrap()[0].env["TOKEN"], "");
    }

    #[test]
    fn saving_the_screens_copy_keeps_the_token() {
        let kc = Arc::new(MapSecrets::default());
        let s = Store::open_in_memory_with_secrets(kc.clone()).unwrap();
        let saved = s.upsert_connector(&conn(&[("A", "one"), ("B", "two")])).unwrap();
        let mut from_screen = s.list_connectors_redacted().unwrap().remove(0);
        from_screen.enabled = false;
        let again = s.upsert_connector(&from_screen).unwrap();
        assert!(!again.enabled);
        assert_eq!(again.env["A"], "one");
        assert_eq!(again.env["B"], "two");
        // A new value replaces one token; dropping a name forgets its token.
        from_screen.env.insert("A".into(), "uno".into());
        from_screen.env.remove("B");
        let third = s.upsert_connector(&from_screen).unwrap();
        assert_eq!(third.env.len(), 1);
        assert_eq!(third.env["A"], "uno");
        assert_eq!(kc.get(&format!("connector/{}/B", saved.id)), None);
    }

    #[test]
    fn a_locked_keychain_saves_nothing_and_never_falls_back_to_the_database() {
        let kc = Arc::new(MapSecrets::default());
        *kc.refuse.lock().unwrap() = true;
        let s = Store::open_in_memory_with_secrets(kc.clone()).unwrap();
        let e = s.upsert_connector(&conn(&[("T", "tok-123456")])).unwrap_err();
        assert!(format!("{e:#}").contains("Keychain"), "{e:#}");
        assert!(s.list_connectors().unwrap().is_empty());
        let dump: String = s.lock().query_row("SELECT group_concat(env) FROM connectors", [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default();
        assert!(!dump.contains("tok-123456"));
    }

    #[test]
    fn deleting_forgets_the_tokens() {
        let kc = Arc::new(MapSecrets::default());
        let s = Store::open_in_memory_with_secrets(kc.clone()).unwrap();
        let c = s.upsert_connector(&conn(&[("T", "x1234567")])).unwrap();
        s.delete_connector(c.id).unwrap();
        assert!(kc.map.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refreshed_token_replaces_the_old_one_only_for_a_connector_that_is_still_there() {
        let kc = Arc::new(MapSecrets::default());
        let s = Store::open_in_memory_with_secrets(kc.clone()).unwrap();
        let c = s.upsert_connector(&conn(&[("OAUTH", "old-token-123")])).unwrap();
        s.set_connector_secret(c.id, "OAUTH", "new-token-456").unwrap();
        assert_eq!(s.list_connectors().unwrap()[0].env["OAUTH"], "new-token-456");
        assert!(!raw_env(&s, c.id).contains("new-token"));
        s.set_connector_secret(c.id, "OTHER", "x").unwrap();
        s.delete_connector(c.id).unwrap();
        s.set_connector_secret(c.id, "OAUTH", "late-token-789").unwrap();
        assert!(kc.map.lock().unwrap().is_empty());
    }

    #[test]
    fn bad_env_names_are_refused() {
        let s = Store::open_in_memory().unwrap();
        for bad in ["", "1A", "A B", "A=B", "A\nB", "é"] {
            assert!(s.upsert_connector(&conn(&[(bad, "v")])).is_err(), "{bad:?}");
        }
        assert!(s.upsert_connector(&conn(&[("_OK_1", "v")])).is_ok());
    }

    #[test]
    fn old_plaintext_tokens_move_to_the_keychain_and_leave_no_trace_in_the_files() {
        let dir = std::env::temp_dir().join(format!("mm-store-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("marsmelo.db");
        // An older version: no backend, the token in plain text.
        {
            let s = Store::open(&path).unwrap();
            s.upsert_connector(&conn(&[("GITHUB_TOKEN", "ghp_ZZZ_old_plaintext_token_QQQ")])).unwrap();
            let id = s.list_connectors().unwrap()[0].id;
            assert!(raw_env(&s, id).contains("ghp_ZZZ_old_plaintext_token_QQQ"));
        }
        let kc = Arc::new(MapSecrets::default());
        {
            let s = Store::open_with_secrets(&path, kc.clone()).unwrap();
            let c = &s.list_connectors().unwrap()[0];
            assert_eq!(c.env["GITHUB_TOKEN"], "ghp_ZZZ_old_plaintext_token_QQQ", "still works after the move");
            assert!(raw_env(&s, c.id).contains(SECRET_MARKER));
            assert_eq!(kc.get(&format!("connector/{}/GITHUB_TOKEN", c.id)).as_deref(), Some("ghp_ZZZ_old_plaintext_token_QQQ"));
        }
        // No file next to the database still holds the old value.
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("ghp_ZZZ_old_plaintext_token_QQQ"), "{:?} still holds the token", entry.path());
        }
        #[cfg(unix)]
        for name in ["marsmelo.db", "marsmelo.db-wal", "marsmelo.db-shm"] {
            if let Some(m) = mm_sys::fsperm::mode_of(&dir.join(name)) {
                assert_eq!(m, 0o600, "{name}");
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_token_that_cannot_move_stays_for_the_next_start() {
        let dir = std::env::temp_dir().join(format!("mm-store-secrets2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("marsmelo.db");
        Store::open(&path).unwrap().upsert_connector(&conn(&[("T", "plain-token-777")])).unwrap();
        let kc = Arc::new(MapSecrets::default());
        *kc.refuse.lock().unwrap() = true;
        let s = Store::open_with_secrets(&path, kc.clone()).unwrap();
        assert_eq!(s.list_connectors().unwrap()[0].env["T"], "plain-token-777");
        *kc.refuse.lock().unwrap() = false;
        drop(s);
        let s = Store::open_with_secrets(&path, kc).unwrap();
        assert!(raw_env(&s, s.list_connectors().unwrap()[0].id).contains(SECRET_MARKER));
        std::fs::remove_dir_all(&dir).ok();
    }
}
