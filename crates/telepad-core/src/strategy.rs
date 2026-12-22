//! `update.db` (#122): how often Telepad checks the hosts (the Update
//! Strategy page) and the last known slow-changing facts of each host, so a
//! restart shows them at once and does not read them again before they are due.
//! A small SQLite file next to `telepad.db`.

pub use telepad_domain::strategy::*;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, params};

use crate::security::JobRead;
use crate::store::StoreError;

pub const STRATEGY_FILE: &str = "update.db";
const STRATEGY_VERSION: i32 = 2;
const MIN_COMPATIBLE_STRATEGY: i32 = 1;

fn job_read(kind: &str, json: &str) -> Option<JobRead> {
    match kind {
        "integrity" => serde_json::from_str(json).ok().map(JobRead::Integrity),
        "appscan" => serde_json::from_str(json).ok().map(JobRead::AppScan),
        "certs" => serde_json::from_str(json).ok().map(JobRead::Certs),
        _ => None,
    }
}

/// `--update-db` > `TELEPAD_UPDATE_DB` > `update.db` next to `telepad.db`.
pub fn strategy_path(db: &Path, cli: Option<&str>) -> PathBuf {
    cli.map(PathBuf::from)
        .or_else(|| std::env::var_os("TELEPAD_UPDATE_DB").map(PathBuf::from))
        .unwrap_or_else(|| db.with_file_name(STRATEGY_FILE))
}

pub struct UpdateDb {
    conn: Connection,
    permission_warning: Option<String>,
    newer_schema: Option<i32>,
}

impl UpdateDb {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let check = crate::store::check_newer_schema(path, "version", STRATEGY_VERSION)?;
        let conn = Connection::open(path)?;
        let permission_warning = crate::platform::restrict_db_files(path).err();
        if let crate::store::SchemaCheck::CompatibleNewer(found) = check {
            return Ok(Self {
                conn,
                permission_warning,
                newer_schema: Some(found),
            });
        }
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > STRATEGY_VERSION {
            return Err(StoreError::NewerSchema(crate::store::NewerSchema {
                path: path.to_path_buf(),
                kind: "version",
                found: v,
                supported: STRATEGY_VERSION,
                min_compatible: None,
            }));
        }
        conn.execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS strategy (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS last_facts (
                 alias        TEXT    NOT NULL,
                 -- 'static' or 'slow'
                 tier         TEXT    NOT NULL,
                 json         TEXT    NOT NULL,
                 -- seconds since 1970-01-01 UTC
                 collected_at INTEGER NOT NULL,
                 PRIMARY KEY (alias, tier)
             );
             -- Hosts whose automatic checks are paused one by one.
             CREATE TABLE IF NOT EXISTS paused_hosts (
                 alias TEXT PRIMARY KEY
             );
             -- Approved security baseline per host (#237): item key and
             -- fingerprint, approved at (Unix seconds).
             CREATE TABLE IF NOT EXISTS sec_baseline (
                 alias TEXT    NOT NULL,
                 key   TEXT    NOT NULL,
                 fp    TEXT    NOT NULL DEFAULT '',
                 at    INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (alias, key)
             );
             -- Last result of the daily security jobs (#237 integrity,
             -- #240 appscan) as JSON.
             CREATE TABLE IF NOT EXISTS sec_jobs (
                 alias TEXT    NOT NULL,
                 kind  TEXT    NOT NULL,
                 json  TEXT    NOT NULL,
                 at    INTEGER NOT NULL,
                 PRIMARY KEY (alias, kind)
             );
             PRAGMA user_version = {STRATEGY_VERSION};"
        ))?;
        crate::store::write_min_schema(&conn, MIN_COMPATIBLE_STRATEGY)?;
        Ok(Self {
            conn,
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

    /// The saved strategy; a missing or out-of-range value is its default.
    pub fn load_strategy(&self) -> Result<Strategy, StoreError> {
        let mut st = self.conn.prepare("SELECT key, value FROM strategy")?;
        let rows: Vec<(String, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let get = |k: &str| rows.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
        let flag = |k: &str, d: bool| get(k).map_or(d, |v| v == "1");
        let secs = |k: &str, c: Check, d: u32| {
            let (lo, hi) = c.range();
            get(k)
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|s| (lo..=hi).contains(s))
                .unwrap_or(d)
        };
        let d = Strategy::default();
        let every = |name: &str, c: Check, def: Every| Every {
            on: flag(&format!("{name}_on"), def.on),
            secs: secs(&format!("{name}_secs"), c, def.secs),
        };
        Ok(Strategy {
            paused: flag("paused", d.paused),
            ping: every("ping", Check::Ping, d.ping),
            live: every("live", Check::Live, d.live),
            slow: every("slow", Check::Slow, d.slow),
            static_info: every("static", Check::Static, d.static_info),
            ssh_retry: secs("ssh_retry_secs", Check::SshRetry, d.ssh_retry),
        })
    }

    pub fn save_strategy(&self, s: &Strategy) -> Result<(), StoreError> {
        let on = |b: bool| if b { "1" } else { "0" }.to_string();
        let rows = [
            ("paused", on(s.paused)),
            ("ping_on", on(s.ping.on)),
            ("ping_secs", s.ping.secs.to_string()),
            ("live_on", on(s.live.on)),
            ("live_secs", s.live.secs.to_string()),
            ("slow_on", on(s.slow.on)),
            ("slow_secs", s.slow.secs.to_string()),
            ("static_on", on(s.static_info.on)),
            ("static_secs", s.static_info.secs.to_string()),
            ("ssh_retry_secs", s.ssh_retry.to_string()),
        ];
        let tx = self.conn.unchecked_transaction()?;
        for (k, v) in rows {
            tx.execute(
                "INSERT OR REPLACE INTO strategy(key, value) VALUES(?1, ?2)",
                params![k, v],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep the tiers in `f` as read at `now` (Unix seconds).
    pub fn save_facts(&self, f: &Facts, now: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let put = |tier: &str, json: String| {
            tx.execute(
                "INSERT OR REPLACE INTO last_facts(alias, tier, json, collected_at)
                 VALUES(?1, ?2, ?3, ?4)",
                params![f.alias, tier, json, now],
            )
            .map(|_| ())
        };
        if let Some(s) = &f.static_info {
            put("static", serde_json::to_string(s)?)?;
        }
        if let Some(s) = &f.slow {
            put("slow", serde_json::to_string(s)?)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every host's saved facts with their age at `now` (Unix seconds). Rows
    /// that no longer parse are skipped (read again on the next collection).
    pub fn load_facts(&self, now: i64) -> Result<Vec<SavedFacts>, StoreError> {
        let mut st = self.conn.prepare(
            "SELECT alias, tier, json, collected_at FROM last_facts ORDER BY alias, tier",
        )?;
        let rows: Vec<(String, String, String, i64)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        let mut out: Vec<SavedFacts> = Vec::new();
        for (alias, tier, json, at) in rows {
            let age = Duration::from_secs(u64::try_from(now.saturating_sub(at)).unwrap_or(0));
            if out.last().is_none_or(|f| f.alias != alias) {
                out.push(SavedFacts {
                    alias: alias.clone(),
                    ..Default::default()
                });
            }
            let Some(f) = out.last_mut() else { continue };
            match tier.as_str() {
                "static" => f.static_info = serde_json::from_str(&json).ok().map(|s| (s, age)),
                "slow" => f.slow = serde_json::from_str(&json).ok().map(|s| (s, age)),
                _ => {}
            }
        }
        out.retain(|f| f.static_info.is_some() || f.slow.is_some());
        Ok(out)
    }

    /// Forget the facts of hosts that are not in `keep` (deleted or renamed).
    pub fn prune(&self, keep: &[String]) -> Result<(), StoreError> {
        let mut st = self.conn.prepare(
            "SELECT alias FROM last_facts UNION SELECT alias FROM paused_hosts
             UNION SELECT alias FROM sec_baseline UNION SELECT alias FROM sec_jobs",
        )?;
        let have: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let tx = self.conn.unchecked_transaction()?;
        for a in have.iter().filter(|a| !keep.contains(a)) {
            tx.execute("DELETE FROM last_facts WHERE alias = ?1", [a])?;
            tx.execute("DELETE FROM paused_hosts WHERE alias = ?1", [a])?;
            tx.execute("DELETE FROM sec_baseline WHERE alias = ?1", [a])?;
            tx.execute("DELETE FROM sec_jobs WHERE alias = ?1", [a])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Pause or resume one host's automatic checks.
    pub fn set_host_paused(&self, alias: &str, paused: bool) -> Result<(), StoreError> {
        if paused {
            self.conn.execute(
                "INSERT OR IGNORE INTO paused_hosts(alias) VALUES(?1)",
                [alias],
            )?;
        } else {
            self.conn
                .execute("DELETE FROM paused_hosts WHERE alias = ?1", [alias])?;
        }
        Ok(())
    }

    /// Aliases of the hosts paused one by one, A–Z.
    pub fn paused_hosts(&self) -> Result<Vec<String>, StoreError> {
        let mut st = self
            .conn
            .prepare("SELECT alias FROM paused_hosts ORDER BY alias")?;
        let v = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// Approve items in a host's security baseline (#237) at `at`.
    pub fn approve(
        &self,
        alias: &str,
        items: &[crate::security::baseline::Item],
        at: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        for it in items {
            tx.execute(
                "INSERT OR REPLACE INTO sec_baseline(alias, key, fp, at) VALUES(?1, ?2, ?3, ?4)",
                params![alias, it.key, it.fp, at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep the last result of a security job (`integrity` / `appscan`).
    pub fn save_job(&self, alias: &str, read: &JobRead, at: i64) -> Result<(), StoreError> {
        let json = match read {
            JobRead::Integrity(x) => serde_json::to_string(x)?,
            JobRead::AppScan(x) => serde_json::to_string(x)?,
            JobRead::Certs(x) => serde_json::to_string(x)?,
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO sec_jobs(alias, kind, json, at) VALUES(?1, ?2, ?3, ?4)",
            params![alias, read.kind(), json, at],
        )?;
        Ok(())
    }

    /// A renamed host keeps its baseline and job results.
    pub fn rename_security(&self, old: &str, new: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM sec_baseline WHERE alias = ?1", [new])?;
        tx.execute("DELETE FROM sec_jobs WHERE alias = ?1", [new])?;
        tx.execute(
            "UPDATE sec_baseline SET alias = ?2 WHERE alias = ?1",
            [old, new],
        )?;
        tx.execute(
            "UPDATE sec_jobs SET alias = ?2 WHERE alias = ?1",
            [old, new],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every host's baseline and job results.
    pub fn load_security(&self) -> Result<SecurityLoaded, StoreError> {
        let mut out = SecurityLoaded::default();
        let mut st = self
            .conn
            .prepare("SELECT alias, key, fp, at FROM sec_baseline ORDER BY alias, key")?;
        let rows: Vec<(String, String, String, i64)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        for (alias, key, fp, at) in rows {
            out.baselines
                .entry(alias)
                .or_default()
                .items
                .insert(key, (fp, at));
        }
        let mut st = self
            .conn
            .prepare("SELECT alias, kind, json, at FROM sec_jobs ORDER BY alias, kind")?;
        let rows: Vec<(String, String, String, i64)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        // A result that cannot be read counts as none: the next read writes it again.
        out.jobs = rows
            .into_iter()
            .filter_map(|(alias, kind, json, at)| Some((alias, job_read(&kind, &json)?, at)))
            .collect();
        Ok(out)
    }

    /// Everything Telepad reads from `update.db` on start.
    pub fn load(&self, now: i64) -> Result<Loaded, StoreError> {
        Ok(Loaded {
            strategy: self.load_strategy()?,
            facts: self.load_facts(now)?,
            paused_hosts: self.paused_hosts()?,
            security: self.load_security()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn security_baseline_and_jobs_follow_renames_and_prune() {
        use crate::security::baseline::Item;
        let p = temp("sec.db");
        let _ = std::fs::remove_file(&p);
        let db = UpdateDb::open(&p).unwrap();
        db.approve(
            "web-01",
            &[
                Item::new("file|/etc/rc.local", "0|-rwxr-xr-x|aa"),
                Item::new("init|SSH keys", ""),
            ],
            7,
        )
        .unwrap();
        let read = JobRead::Integrity(crate::security::Integrity {
            tool: "rpm".into(),
            ..Default::default()
        });
        db.save_job("web-01", &read, 8).unwrap();
        // From another version, or damaged: left out.
        for (kind, json) in [("appscan", "{oops"), ("other", "{}")] {
            db.conn
                .execute(
                    "INSERT INTO sec_jobs(alias, kind, json, at) VALUES('web-01', ?1, ?2, 9)",
                    params![kind, json],
                )
                .unwrap();
        }
        db.rename_security("web-01", "web-02").unwrap();
        let l = db.load_security().unwrap();
        assert_eq!(l.baselines["web-02"].items.len(), 2);
        assert_eq!(
            l.baselines["web-02"].items["file|/etc/rc.local"],
            ("0|-rwxr-xr-x|aa".to_string(), 7)
        );
        assert_eq!(l.jobs, vec![("web-02".to_string(), read, 8)]);
        db.prune(&["other".into()]).unwrap();
        assert_eq!(db.load_security().unwrap(), SecurityLoaded::default());
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telepad-strategy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        p
    }

    fn report() -> HostReport {
        HostReport {
            hostname: "web01".into(),
            os_pretty: "Ubuntu 24.04.1 LTS".into(),
            os_id: "ubuntu".into(),
            os_version_id: "24.04".into(),
            kernel: "6.8.0-45-generic".into(),
            cpu_cores: Some(8),
            cpu_core_kinds: vec![CoreKind {
                name: "performance".into(),
                count: 8,
            }],
            addresses: vec![NetAddr {
                interface: "eth0".into(),
                family: "inet".into(),
                address: "192.0.2.10/24".into(),
            }],
            listeners: vec![Listener {
                proto: "tcp".into(),
                address: "0.0.0.0".into(),
                port: 22,
                process: String::new(),
            }],
            maintenance: Maintenance {
                updates: Some(5),
                reboot_required: Some(true),
                ..Default::default()
            },
            uptime_secs: Some(100),
            ..Default::default()
        }
    }

    #[test]
    fn strategy_round_trip_and_defaults() {
        let path = temp("s.db");
        let db = UpdateDb::open(&path).unwrap();
        assert_eq!(db.load_strategy().unwrap(), Strategy::default());
        let s = Strategy {
            paused: true,
            ping: Every {
                on: false,
                secs: 15,
            },
            live: Every {
                on: true,
                secs: 120,
            },
            slow: Every {
                on: false,
                secs: 3600,
            },
            static_info: Every {
                on: true,
                secs: 48 * 3600,
            },
            ssh_retry: 300,
        };
        db.save_strategy(&s).unwrap();
        drop(db);
        let db = UpdateDb::open(&path).unwrap();
        assert_eq!(db.load_strategy().unwrap(), s);
        // A value out of range (edited by hand) falls back to its default.
        db.conn
            .execute(
                "UPDATE strategy SET value = '1' WHERE key = 'live_secs'",
                [],
            )
            .unwrap();
        assert_eq!(db.load_strategy().unwrap().live.secs, 60);
    }

    #[test]
    fn facts_round_trip_with_age_and_prune() {
        let path = temp("f.db");
        let db = UpdateDb::open(&path).unwrap();
        let r = report();
        db.save_facts(
            &Facts {
                alias: "web01".into(),
                static_info: Some(StaticFacts::of(&r)),
                slow: Some(SlowFacts::of(&r)),
            },
            1_000,
        )
        .unwrap();
        // Only the slow tier ran later.
        db.save_facts(
            &Facts {
                alias: "web01".into(),
                static_info: None,
                slow: Some(SlowFacts::default()),
            },
            4_000,
        )
        .unwrap();
        db.save_facts(
            &Facts {
                alias: "db01".into(),
                static_info: Some(StaticFacts::default()),
                slow: None,
            },
            5_000,
        )
        .unwrap();
        let got = db.load_facts(5_600).unwrap();
        assert_eq!(got.len(), 2);
        let web = got.iter().find(|f| f.alias == "web01").unwrap();
        let (st, age) = web.static_info.as_ref().unwrap();
        assert_eq!(st.os_pretty, "Ubuntu 24.04.1 LTS");
        assert_eq!(st.cpu_cores, Some(8));
        assert_eq!(st.cpu_core_kinds, report().cpu_core_kinds, "kept (#306)");
        assert_eq!(*age, Duration::from_secs(4_600));
        let (sl, age) = web.slow.as_ref().unwrap();
        assert_eq!(*sl, SlowFacts::default());
        assert_eq!(*age, Duration::from_secs(1_600));
        let db01 = got.iter().find(|f| f.alias == "db01").unwrap();
        assert!(db01.slow.is_none());

        // A clock that went back gives age 0, not a panic.
        assert_eq!(
            db.load_facts(0).unwrap()[0].static_info.as_ref().unwrap().1,
            Duration::ZERO
        );

        db.prune(&["db01".to_string()]).unwrap();
        let got = db.load_facts(5_600).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].alias, "db01");

        // A row that no longer parses is skipped.
        db.conn
            .execute(
                "UPDATE last_facts SET json = 'not json' WHERE alias = 'db01'",
                [],
            )
            .unwrap();
        assert!(db.load_facts(5_600).unwrap().is_empty());
    }

    #[test]
    fn hosts_are_paused_one_by_one_and_pruned() {
        let path = temp("p.db");
        let db = UpdateDb::open(&path).unwrap();
        db.set_host_paused("web01", true).unwrap();
        db.set_host_paused("web01", true).unwrap();
        db.set_host_paused("db01", true).unwrap();
        assert_eq!(db.paused_hosts().unwrap(), ["db01", "web01"]);
        db.set_host_paused("db01", false).unwrap();
        assert_eq!(db.load(0).unwrap().paused_hosts, ["web01"]);
        // Deleted or renamed: forgotten.
        db.prune(&["db01".to_string()]).unwrap();
        assert!(db.paused_hosts().unwrap().is_empty());
    }

    #[test]
    fn newer_file_is_refused() {
        let path = temp("newer.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("PRAGMA user_version = 99;").unwrap();
        }
        let err = UpdateDb::open(&path).err().unwrap();
        assert!(matches!(err, StoreError::NewerSchema(_)), "{err:?}");
        assert!(err.to_string().contains("newer Telepad"), "{err}");

        let compat = temp("compat.db");
        {
            let db = UpdateDb::open(&compat).unwrap();
            db.conn.execute_batch("PRAGMA user_version = 4;").unwrap();
        }
        let db = UpdateDb::open(&compat).unwrap();
        assert_eq!(db.newer_schema(), Some(4));
        let v: i32 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 4);
    }

    #[test]
    fn path_prefers_cli_then_next_to_the_db() {
        let db = Path::new("data").join("telepad.db");
        assert_eq!(strategy_path(&db, Some("x/u.db")), PathBuf::from("x/u.db"));
        if std::env::var_os("TELEPAD_UPDATE_DB").is_none() {
            assert_eq!(
                strategy_path(&db, None),
                Path::new("data").join(STRATEGY_FILE)
            );
        }
    }
}
