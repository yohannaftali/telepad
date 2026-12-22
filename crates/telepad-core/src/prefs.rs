//! `preference.db` (#94): view state kept apart from the host inventory —
//! the named workspaces (WinBox style) with their window layouts, and which
//! one is current. A small SQLite file next to `telepad.db`.

pub use telepad_domain::prefs::*;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::store::StoreError;

pub const PREFS_FILE: &str = "preference.db";
const PREFS_VERSION: i32 = 1;
const MIN_COMPATIBLE_PREFS: i32 = 1;

/// `--prefs` > `TELEPAD_PREFS` > `preference.db` next to `telepad.db`.
pub fn prefs_path(db: &Path, cli: Option<&str>) -> PathBuf {
    cli.map(PathBuf::from)
        .or_else(|| std::env::var_os("TELEPAD_PREFS").map(PathBuf::from))
        .unwrap_or_else(|| db.with_file_name(PREFS_FILE))
}

pub struct Prefs {
    conn: Connection,
    path: PathBuf,
    permission_warning: Option<String>,
    newer_schema: Option<i32>,
}

impl Prefs {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let check = crate::store::check_newer_schema(path, "version", PREFS_VERSION)?;
        let conn = Connection::open(path)?;
        let permission_warning = crate::platform::restrict_db_files(path).err();
        if let crate::store::SchemaCheck::CompatibleNewer(found) = check {
            return Ok(Self {
                conn,
                path: path.to_path_buf(),
                permission_warning,
                newer_schema: Some(found),
            });
        }
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > PREFS_VERSION {
            return Err(StoreError::NewerSchema(crate::store::NewerSchema {
                path: path.to_path_buf(),
                kind: "version",
                found: v,
                supported: PREFS_VERSION,
                min_compatible: None,
            }));
        }
        conn.execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS workspaces (
                 id       INTEGER PRIMARY KEY,
                 label    TEXT    NOT NULL,
                 -- 'own' (exactly one row) or 'custom'
                 kind     TEXT    NOT NULL DEFAULT 'custom',
                 layout   TEXT    NOT NULL DEFAULT '',
                 position INTEGER NOT NULL DEFAULT 0,
                 updated  TEXT    NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             CREATE UNIQUE INDEX IF NOT EXISTS workspaces_label
                 ON workspaces(lower(label));
             CREATE TABLE IF NOT EXISTS prefs (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             PRAGMA user_version = {PREFS_VERSION};"
        ))?;
        crate::store::write_min_schema(&conn, MIN_COMPATIBLE_PREFS)?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            permission_warning,
            newer_schema: None,
        })
    }

    pub fn newer_schema(&self) -> Option<i32> {
        self.newer_schema
    }

    /// Why the file stays readable by others (#110), if it does.
    pub fn permission_warning(&self) -> Option<&str> {
        self.permission_warning.as_deref()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn pref(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM prefs WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Once per `preference.db`: the layout an older Telepad kept in
    /// `telepad.db` (`ui_workspace`) becomes `<own>`. `true` when it did.
    pub fn import_legacy(&self, layout: &str) -> Result<bool, StoreError> {
        if self.pref("legacy_imported")?.is_some() {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO workspaces(label, kind, layout) VALUES(?1, 'own', ?2)
             ON CONFLICT DO NOTHING",
            params![OWN_LABEL, layout],
        )?;
        tx.execute(
            "UPDATE workspaces SET layout = ?1 WHERE kind = 'own' AND layout = ''",
            [layout],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO prefs(key, value) VALUES('legacy_imported', '1')",
            [],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn load(&self) -> Result<WorkspacePrefs, StoreError> {
        let mut p = WorkspacePrefs::default();
        let mut st = self
            .conn
            .prepare("SELECT label, kind, layout FROM workspaces ORDER BY position, id")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (label, kind, layout) = row?;
            if kind == "own" {
                p.own = layout;
            } else {
                p.custom.push((label, layout));
            }
        }
        p.sort();
        p.current = Current::parse(&self.pref("current")?.unwrap_or_default());
        if let Current::Custom(l) = &p.current
            && !p.custom.iter().any(|(x, _)| x == l)
        {
            p.current = Current::Own;
        }
        Ok(p)
    }

    /// Write `p` as it is: changed layouts get a new `updated` time, labels
    /// that are gone are deleted. One transaction.
    pub fn save(&self, p: &WorkspacePrefs) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO workspaces(label, kind, layout) VALUES(?1, 'own', ?2)
             ON CONFLICT DO NOTHING",
            params![OWN_LABEL, p.own],
        )?;
        tx.execute(
            "UPDATE workspaces SET layout = ?1, updated = CURRENT_TIMESTAMP
             WHERE kind = 'own' AND layout <> ?1",
            [&p.own],
        )?;
        let keep: Vec<String> = p.custom.iter().map(|(l, _)| l.clone()).collect();
        let existing: Vec<String> = {
            let mut st = tx.prepare("SELECT label FROM workspaces WHERE kind = 'custom'")?;
            st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        for l in existing.iter().filter(|l| !keep.contains(l)) {
            tx.execute(
                "DELETE FROM workspaces WHERE kind = 'custom' AND label = ?1",
                [l],
            )?;
        }
        for (i, (label, layout)) in p.custom.iter().enumerate() {
            tx.execute(
                "INSERT INTO workspaces(label, kind, layout, position) VALUES(?1, 'custom', ?2, ?3)
                 ON CONFLICT DO UPDATE SET
                     updated = CASE WHEN layout <> excluded.layout
                                    THEN CURRENT_TIMESTAMP ELSE updated END,
                     layout = excluded.layout,
                     position = excluded.position",
                params![label, layout, i as i64 + 1],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO prefs(key, value) VALUES('current', ?1)",
            [p.current.label()],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telepad-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        p
    }

    #[test]
    fn round_trip_delete_and_current() {
        let path = temp("rt.db");
        let db = Prefs::open(&path).unwrap();
        assert_eq!(db.load().unwrap(), WorkspacePrefs::default());
        let mut p = WorkspacePrefs {
            own: "|0|1|overview|overview".into(),
            custom: vec![
                ("ops".into(), "|0|0|docker|docker".into()),
                ("Backups".into(), String::new()),
            ],
            current: Current::Custom("ops".into()),
        };
        p.sort();
        db.save(&p).unwrap();
        drop(db);
        let db = Prefs::open(&path).unwrap();
        let back = db.load().unwrap();
        assert_eq!(back, p);
        assert_eq!(back.custom[0].0, "Backups", "sorted by label");
        // Deleting the current one: it is gone, and a missing current reads as <own>.
        p.custom.retain(|(l, _)| l != "ops");
        db.save(&p).unwrap();
        let back = db.load().unwrap();
        assert_eq!(back.custom.len(), 1);
        assert_eq!(back.current, Current::Own);
        p.current = Current::None;
        db.save(&p).unwrap();
        assert_eq!(db.load().unwrap().current, Current::None);
    }

    #[test]
    fn legacy_layout_becomes_own_once() {
        let path = temp("legacy.db");
        let db = Prefs::open(&path).unwrap();
        assert!(db.import_legacy("|0|1|docker|docker").unwrap());
        assert_eq!(db.load().unwrap().own, "|0|1|docker|docker");
        let mut p = db.load().unwrap();
        p.own = "|0|0|kube|kube".into();
        db.save(&p).unwrap();
        assert!(!db.import_legacy("|0|1|docker|docker").unwrap());
        assert_eq!(db.load().unwrap().own, "|0|0|kube|kube");
    }

    #[test]
    fn newer_file_is_refused() {
        let path = temp("newer.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("PRAGMA user_version = 99;").unwrap();
        }
        let err = Prefs::open(&path).err().unwrap();
        assert!(matches!(err, StoreError::NewerSchema(_)), "{err:?}");
        assert!(err.to_string().contains("newer Telepad"), "{err}");

        // Compatible newer schema opens without touching user_version.
        let compat = temp("compat.db");
        {
            let db = Prefs::open(&compat).unwrap();
            db.conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        }
        let db = Prefs::open(&compat).unwrap();
        assert_eq!(db.newer_schema(), Some(5));
        let v: i32 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 5);
    }

    #[test]
    fn path_prefers_cli_then_next_to_the_db() {
        let db = Path::new("data").join("telepad.db");
        assert_eq!(prefs_path(&db, Some("x/p.db")), PathBuf::from("x/p.db"));
        if std::env::var_os("TELEPAD_PREFS").is_none() {
            assert_eq!(prefs_path(&db, None), Path::new("data").join(PREFS_FILE));
        }
    }
}
