//! History of what Telepad changed (#100): file transfers, file operations
//! and database statements, kept in `history.db` next to `telepad.db`.
//! Purely local: an entry records what already ran. Never holds a
//! password, key material or file content; SQL is stored as it ran, with
//! password literals masked ([`mask_secrets`]).

pub use telepad_domain::history::*;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use crate::store::StoreError;

pub const HISTORY_FILE: &str = "history.db";
const HISTORY_VERSION: i32 = 1;
const MIN_COMPATIBLE_HISTORY: i32 = 1;
/// Kept at most this long …
pub const KEEP_DAYS: i64 = 90;
/// … and at most this many entries.
pub const KEEP_ROWS: i64 = 50_000;
/// Entries a window loads (newest).
pub const LOAD_LIMIT: usize = 2_000;

pub fn history_path(db: &Path, cli: Option<&str>) -> PathBuf {
    cli.map(PathBuf::from)
        .or_else(|| std::env::var_os("TELEPAD_HISTORY").map(PathBuf::from))
        .unwrap_or_else(|| db.with_file_name(HISTORY_FILE))
}

pub struct History {
    conn: Connection,
    permission_warning: Option<String>,
    newer_schema: Option<i32>,
}

impl History {
    /// Open (or create) the file and trim old entries (`now`: unix seconds).
    pub fn open(path: &Path, now: i64) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let check = crate::store::check_newer_schema(path, "version", HISTORY_VERSION)?;
        let conn = Connection::open(path)?;
        let permission_warning = crate::platform::restrict_db_files(path).err();
        if let crate::store::SchemaCheck::CompatibleNewer(found) = check {
            let h = History {
                conn,
                permission_warning,
                newer_schema: Some(found),
            };
            h.trim(now)?;
            return Ok(h);
        }
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > HISTORY_VERSION {
            return Err(StoreError::NewerSchema(crate::store::NewerSchema {
                path: path.to_path_buf(),
                kind: "version",
                found: v,
                supported: HISTORY_VERSION,
                min_compatible: None,
            }));
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 at INTEGER NOT NULL,
                 kind TEXT NOT NULL,
                 host TEXT NOT NULL,
                 target TEXT NOT NULL,
                 title TEXT NOT NULL,
                 detail TEXT NOT NULL,
                 outcome TEXT NOT NULL,
                 error TEXT NOT NULL,
                 rows INTEGER,
                 bytes INTEGER,
                 files INTEGER,
                 duration_ms INTEGER,
                 method TEXT NOT NULL,
                 user TEXT NOT NULL,
                 database TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS entries_host ON entries(kind, host);
             CREATE INDEX IF NOT EXISTS entries_target ON entries(target);",
        )?;
        conn.pragma_update(None, "user_version", HISTORY_VERSION)?;
        crate::store::write_min_schema(&conn, MIN_COMPATIBLE_HISTORY)?;
        let h = History {
            conn,
            permission_warning,
            newer_schema: None,
        };
        h.trim(now)?;
        Ok(h)
    }

    pub fn newer_schema(&self) -> Option<i32> {
        self.newer_schema
    }

    /// Why the file stays readable by others (#110), if it does.
    pub fn permission_warning(&self) -> Option<&str> {
        self.permission_warning.as_deref()
    }

    /// Drop entries older than [`KEEP_DAYS`] and beyond [`KEEP_ROWS`].
    pub fn trim(&self, now: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM entries WHERE at < ?1",
            params![now - KEEP_DAYS * 86_400],
        )?;
        self.conn.execute(
            "DELETE FROM entries WHERE id <= (SELECT id FROM entries ORDER BY id DESC LIMIT 1 OFFSET ?1)",
            params![KEEP_ROWS],
        )?;
        Ok(())
    }

    /// Write one entry; `at` is set to `now` when missing. Text that looks
    /// like a password in SQL is masked again here, whoever built the entry.
    pub fn add(&self, e: &Entry, now: i64) -> Result<(), StoreError> {
        let opt = |v: Option<u64>| v.map(|v| v.min(i64::MAX as u64) as i64);
        let mut insert = self.conn.prepare_cached(
            "INSERT INTO entries (at, kind, host, target, title, detail, outcome, error, rows, bytes,
                 files, duration_ms, method, user, database)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        )?;
        insert.execute(params![
            e.at.unwrap_or(now),
            e.kind.as_str(),
            e.host,
            e.target,
            mask_secrets(&e.title),
            mask_secrets(&e.detail),
            e.outcome.as_str(),
            e.error,
            opt(e.rows),
            opt(e.bytes),
            opt(e.files),
            opt(e.duration_ms),
            e.method,
            e.user,
            e.database,
        ])?;
        Ok(())
    }

    /// The newest `limit` entries of `scope`, oldest first.
    pub fn list(&self, scope: &Scope, limit: usize) -> Result<Vec<Entry>, StoreError> {
        let (cond, key) = match scope {
            Scope::Files(h) => ("kind IN ('transfer', 'fileop') AND host = ?1", h.as_str()),
            Scope::Db(k) => ("kind = 'sql' AND target = ?1", k.as_str()),
        };
        self.select(cond, key, limit)
    }

    /// The newest `limit` entries of every kind, oldest first (#226 export).
    pub fn all(&self, limit: usize) -> Result<Vec<Entry>, StoreError> {
        self.select("?1 = ?1", "", limit)
    }

    /// Add the entries of an import that are not kept yet, all or none, and
    /// say how many were added. The same time, kind, host, target and title
    /// is the same entry (#226). One transaction and one look at what is
    /// there: 50 000 entries take seconds, not minutes (#313).
    pub fn add_missing(&self, entries: &[Entry], now: i64) -> Result<usize, StoreError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut known: HashSet<(i64, String, String, String, String)> = tx
            .prepare("SELECT at, kind, host, target, title FROM entries")?
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut added = 0;
        for e in entries {
            let key = (
                e.at.unwrap_or(now),
                e.kind.as_str().to_string(),
                e.host.clone(),
                e.target.clone(),
                mask_secrets(&e.title),
            );
            if known.insert(key) {
                self.add(e, now)?;
                added += 1;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    fn select(&self, cond: &str, key: &str, limit: usize) -> Result<Vec<Entry>, StoreError> {
        let sql = format!(
            "SELECT at, kind, host, target, title, detail, outcome, error, rows, bytes, files,
                 duration_ms, method, user, database
             FROM entries WHERE {cond} ORDER BY id DESC LIMIT ?2"
        );
        let mut st = self.conn.prepare(&sql)?;
        let u = |v: Option<i64>| v.map(|v| v.max(0) as u64);
        let rows = st.query_map(params![key, limit as i64], |r| {
            Ok(Entry {
                at: Some(r.get(0)?),
                kind: Kind::parse(&r.get::<_, String>(1)?),
                host: r.get(2)?,
                target: r.get(3)?,
                title: r.get(4)?,
                detail: r.get(5)?,
                outcome: Outcome::parse(&r.get::<_, String>(6)?),
                error: r.get(7)?,
                rows: u(r.get(8)?),
                bytes: u(r.get(9)?),
                files: u(r.get(10)?),
                duration_ms: u(r.get(11)?),
                method: r.get(12)?,
                user: r.get(13)?,
                database: r.get(14)?,
            })
        })?;
        let mut v = rows.collect::<Result<Vec<_>, _>>()?;
        v.reverse();
        Ok(v)
    }

    /// Delete every entry of `scope`.
    pub fn clear(&self, scope: &Scope) -> Result<(), StoreError> {
        match scope {
            Scope::Files(h) => self.conn.execute(
                "DELETE FROM entries WHERE kind IN ('transfer', 'fileop') AND host = ?1",
                params![h],
            )?,
            Scope::Db(k) => self.conn.execute(
                "DELETE FROM entries WHERE kind = 'sql' AND target = ?1",
                params![k],
            )?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("telepad-history-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn transfer(host: &str, title: &str) -> Entry {
        Entry {
            kind: Kind::Transfer,
            host: host.into(),
            title: title.into(),
            detail: "/home/me/a.txt\n→ /srv/www".into(),
            bytes: Some(10),
            files: Some(1),
            method: "SFTP".into(),
            ..Default::default()
        }
    }

    #[test]
    fn writes_and_reads_by_host_and_connection() {
        let p = temp("rw");
        let h = History::open(&p, 1_000_000).unwrap();
        h.add(&transfer("web1", "Upload 1 item"), 1_000_000)
            .unwrap();
        h.add(&transfer("web2", "Download"), 1_000_001).unwrap();
        h.add(
            &Entry {
                kind: Kind::Sql,
                host: "dock1".into(),
                target: "dock1 / container shop-db / mysql".into(),
                title: "UPDATE".into(),
                detail: "UPDATE items SET n = 1".into(),
                rows: Some(1),
                ..Default::default()
            },
            1_000_002,
        )
        .unwrap();
        let v = h.list(&Scope::Files("web1".into()), 10).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].title, "Upload 1 item");
        assert_eq!(v[0].at, Some(1_000_000));
        assert_eq!(v[0].bytes, Some(10));
        let v = h
            .list(&Scope::Db("dock1 / container shop-db / mysql".into()), 10)
            .unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].rows, Some(1));
        h.clear(&Scope::Files("web1".into())).unwrap();
        assert!(h.list(&Scope::Files("web1".into()), 10).unwrap().is_empty());
        assert_eq!(h.list(&Scope::Files("web2".into()), 10).unwrap().len(), 1);
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let p = temp("mode");
        let h = History::open(&p, 1).unwrap();
        h.add(&transfer("web1", "x"), 1).unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let mut f = p.as_os_str().to_os_string();
            f.push(suffix);
            if let Ok(m) = std::fs::metadata(&f) {
                assert_eq!(m.permissions().mode() & 0o777, 0o600, "{suffix}");
            }
        }
        assert!(h.permission_warning().is_none());
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn old_entries_are_trimmed_on_open() {
        let p = temp("trim");
        let day = 86_400;
        let h = History::open(&p, 100 * day).unwrap();
        h.add(&transfer("web1", "old"), 100 * day).unwrap();
        h.add(&transfer("web1", "new"), 180 * day).unwrap();
        drop(h);
        let h = History::open(&p, 195 * day).unwrap();
        let v = h.list(&Scope::Files("web1".into()), 10).unwrap();
        assert_eq!(
            v.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["new"]
        );
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    /// #313: an import adds each entry once, and nothing when one fails.
    #[test]
    fn an_import_adds_what_is_missing_all_or_none() {
        let p = temp("import");
        let h = History::open(&p, 1).unwrap();
        let entry = |i: i64| Entry {
            at: Some(i),
            ..transfer("web1", &format!("t{i}"))
        };
        h.add(&entry(1), 1).unwrap();
        let new = [entry(1), entry(2), entry(3), entry(2)];
        assert_eq!(h.add_missing(&new, 9).unwrap(), 2);
        assert_eq!(h.add_missing(&new, 9).unwrap(), 0);
        assert_eq!(h.all(10).unwrap().len(), 3);

        h.conn
            .execute_batch(
                "CREATE TRIGGER full BEFORE INSERT ON entries WHEN NEW.title = 't5'
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();
        let e = h.add_missing(&[entry(4), entry(5)], 9).unwrap_err();
        assert!(e.to_string().contains("disk full"), "{e}");
        assert_eq!(h.all(10).unwrap().len(), 3, "t4 is taken back");
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    /// `cargo test --release -p telepad-core -- --ignored --nocapture largest_import`
    #[test]
    #[ignore = "measures time"]
    fn largest_import() {
        let p = temp("largest");
        let h = History::open(&p, 1).unwrap();
        let entries: Vec<Entry> = (0..KEEP_ROWS)
            .map(|i| Entry {
                at: Some(i),
                detail: "x".repeat(200),
                ..transfer("web1", &format!("UPDATE {i}"))
            })
            .collect();
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let n = h.add_missing(&entries, 1).unwrap();
            eprintln!("{n} of {} added in {:?}", entries.len(), t.elapsed());
        }
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn newest_first_limit_returns_oldest_first() {
        let p = temp("limit");
        let h = History::open(&p, 1).unwrap();
        for i in 0..5 {
            h.add(&transfer("web1", &format!("t{i}")), 1 + i).unwrap();
        }
        let v = h.list(&Scope::Files("web1".into()), 2).unwrap();
        assert_eq!(
            v.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["t3", "t4"]
        );
        drop(h);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_newer_file_is_refused() {
        let p = temp("newer");
        {
            let c = Connection::open(&p).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        let err = History::open(&p, 1).err().unwrap();
        assert!(matches!(err, StoreError::NewerSchema(_)), "{err:?}");
        let _ = std::fs::remove_file(&p);

        let compat = temp("compat");
        {
            let h = History::open(&compat, 1).unwrap();
            h.conn.pragma_update(None, "user_version", 3).unwrap();
        }
        let h = History::open(&compat, 1).unwrap();
        assert_eq!(h.newer_schema(), Some(3));
        let v: i32 = h
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 3);
        drop(h);
        let _ = std::fs::remove_file(&compat);
    }
}
