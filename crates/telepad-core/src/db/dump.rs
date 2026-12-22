//! Whole-database dump (#244): chosen tables (structure and data), views,
//! routines, triggers and events into one `.sql`, `.sql.gz` or `.sql.zip`.
//!
//! Only reads: catalog queries, `SHOW CREATE …` and `SELECT`s (works on
//! Read-only connections; MySQL sets its own session time zone to UTC while
//! it reads and puts it back). Values are written whole (the grid's 64 KiB cut
//! does not apply), binary data as hex.
//!
//! - MySQL / MariaDB: tables without a database name, so the file restores
//!   into any database; foreign key checks off while it loads; routines,
//!   triggers and events between `DELIMITER ;;` … `DELIMITER ;` (#243);
//!   `DEFINER=` removed unless kept.
//! - PostgreSQL: names keep their schema; sequences, tables with their
//!   primary / unique / check constraints, data, then indexes, foreign keys
//!   and sequence values, views, functions, triggers. `INSERT`s, never
//!   `COPY … FROM stdin`.
//!
//! [`Out`] writes the text and is tested against fixtures without a server;
//! [`run`] reads a database through a [`Session`] and drives it.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Engine;
use super::client::{DumpValue, Session, TextRow};
use super::compress::{Compression, Sink};
use super::sql::{quote_ident, quote_str};

/// What the Export database dialog chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpSpec {
    pub database: String,
    /// PostgreSQL schema (empty for MySQL).
    pub schema: String,
    /// Base tables to dump, in order.
    pub tables: Vec<String>,
    pub structure: bool,
    pub data: bool,
    pub views: bool,
    pub routines: bool,
    pub triggers: bool,
    /// MySQL / MariaDB scheduled events.
    pub events: bool,
    /// `DROP … IF EXISTS` before each `CREATE`.
    pub drop_first: bool,
    /// `CREATE DATABASE` + `USE` (PostgreSQL: `CREATE SCHEMA`) first.
    pub create_database: bool,
    /// Keep `DEFINER=` of views, routines, triggers and events.
    pub keep_definer: bool,
    pub rows_per_insert: usize,
    pub compression: Compression,
}

impl Default for DumpSpec {
    fn default() -> Self {
        Self {
            database: String::new(),
            schema: String::new(),
            tables: Vec::new(),
            structure: true,
            data: true,
            views: true,
            routines: true,
            triggers: true,
            events: true,
            drop_first: false,
            create_database: false,
            keep_definer: false,
            rows_per_insert: DEFAULT_ROWS_PER_INSERT,
            compression: Compression::Gzip,
        }
    }
}

pub const DEFAULT_ROWS_PER_INSERT: usize = 100;
/// An `INSERT` is closed once it holds this many bytes (servers refuse
/// statements above `max_allowed_packet`, 16 MiB or more by default).
const MAX_INSERT_BYTES: usize = 1 << 20;

impl DumpSpec {
    /// Suggested file name: `shop.sql.gz`, `crm.public.sql`.
    pub fn file_name(&self) -> String {
        let base = if self.schema.is_empty() {
            self.database.clone()
        } else {
            format!("{}.{}", self.database, self.schema)
        };
        let base: String = base
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!("{base}.sql{}", self.compression.suffix())
    }
}

/// Where a running dump is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DumpProgress {
    /// What is being read (`items`, `views`, …).
    pub what: String,
    /// Tables finished, of `tables`.
    pub done: usize,
    pub tables: usize,
    pub rows: u64,
    /// Bytes written so far (before compression).
    pub bytes: u64,
}

/// A finished dump.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DumpDone {
    pub file: String,
    pub tables: usize,
    pub rows: u64,
    pub views: usize,
    pub routines: usize,
    pub triggers: usize,
    pub events: usize,
    /// Objects whose definition the server did not show (privileges).
    pub skipped: Vec<String>,
    /// Objects whose body names the dumped database: after a restore into
    /// another database they still use it.
    pub notes: Vec<String>,
    pub raw: u64,
    pub stored: u64,
}

/// A value as SQL in a dump.
pub fn literal(engine: Engine, v: &DumpValue) -> String {
    match v {
        DumpValue::Null => "NULL".into(),
        DumpValue::Num(n) if is_number(n) => n.clone(),
        DumpValue::Num(n) | DumpValue::Text(n) => quote_value(engine, n),
        DumpValue::Bytes(b) if b.is_empty() => "''".into(),
        DumpValue::Bytes(b) => {
            let mut hex = String::with_capacity(b.len() * 2 + 6);
            for byte in b {
                hex.push_str(&format!("{byte:02X}"));
            }
            match engine {
                Engine::MySql => format!("0x{hex}"),
                Engine::Postgres => format!("'\\x{hex}'"),
            }
        }
    }
}

fn is_number(s: &str) -> bool {
    !s.is_empty()
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c))
}

/// A string literal that survives the `mysql` client and `psql`: MySQL
/// escapes NUL, line breaks and Ctrl-Z as mysqldump does; PostgreSQL doubles
/// quotes (the header turns `standard_conforming_strings` on).
fn quote_value(engine: Engine, s: &str) -> String {
    match engine {
        Engine::MySql => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('\'');
            for c in s.chars() {
                match c {
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '\0' => out.push_str("\\0"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\u{1a}' => out.push_str("\\Z"),
                    c => out.push(c),
                }
            }
            out.push('\'');
            out
        }
        Engine::Postgres => format!("'{}'", s.replace('\'', "''")),
    }
}

/// `CREATE … DEFINER=`u`@`h` …` without the definer, so the file restores
/// for another user.
pub fn strip_definer(sql: &str) -> String {
    let re = regex::Regex::new(
        r"(?i)\s*DEFINER\s*=\s*(`[^`]*`|'[^']*'|[^\s@`']+)\s*@\s*(`[^`]*`|'[^']*'|[^\s`'*/]+)",
    );
    match re {
        Ok(re) => re.replace_all(sql, "").into_owned(),
        Err(_) => sql.to_string(),
    }
}

/// MySQL trigger text as the user typed it (`SHOW CREATE TRIGGER`):
/// `CREATE TRIGGER db.t … ON db.items` loses the dumped database's name in
/// its head (up to `FOR EACH ROW`), so it restores where the file goes.
pub fn unqualify_trigger(sql: &str, db: &str) -> String {
    let upper = sql.to_ascii_uppercase();
    let cut = upper.find("FOR EACH ROW").unwrap_or(sql.len());
    let (head, body) = sql.split_at(cut);
    let pat = format!(
        r"(?i)(`{}`|\b{}\b)\s*\.\s*",
        regex::escape(&db.replace('`', "``")),
        regex::escape(db)
    );
    match regex::Regex::new(&pat) {
        Ok(re) => format!("{}{body}", re.replace_all(head, "")),
        Err(_) => sql.to_string(),
    }
}

/// The text names database `db` as a qualifier (`db.x` / `` `db`.x ``).
pub fn names_database(sql: &str, db: &str) -> bool {
    let pat = format!(
        r"(?i)(`{}`|\b{}\b)\s*\.",
        regex::escape(&db.replace('`', "``")),
        regex::escape(db)
    );
    regex::Regex::new(&pat).is_ok_and(|re| re.is_match(sql))
}

/// Views in an order that creates a view after the views it reads (by name);
/// a cycle keeps the server's order.
pub fn order_views(engine: Engine, views: Vec<(String, String)>) -> Vec<(String, String)> {
    let mentions = |def: &str, name: &str| match engine {
        Engine::MySql => def.contains(&format!("`{name}`")),
        Engine::Postgres => {
            def.contains(&format!("\"{name}\""))
                || def
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|w| w == name)
        }
    };
    let mut left = views;
    let mut out = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let ready = left.iter().position(|(n, d)| {
            !left
                .iter()
                .any(|(other, _)| other != n && mentions(d, other))
        });
        out.push(left.remove(ready.unwrap_or(0)));
    }
    out
}

fn semi(sql: &str) -> String {
    format!("{};", sql.trim().trim_end_matches(';').trim_end())
}

/// Writes the text of a dump.
pub struct Out<'a> {
    engine: Engine,
    spec: &'a DumpSpec,
    w: &'a mut dyn Write,
    /// Bytes written (before compression).
    pub bytes: u64,
}

impl<'a> Out<'a> {
    pub fn new(engine: Engine, spec: &'a DumpSpec, w: &'a mut dyn Write) -> Self {
        Self {
            engine,
            spec,
            w,
            bytes: 0,
        }
    }

    fn put(&mut self, s: &str) -> Result<(), String> {
        self.w.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
        self.bytes += s.len() as u64;
        Ok(())
    }

    fn id(&self, name: &str) -> String {
        quote_ident(self.engine, name)
    }

    /// A table / view / sequence name as written: MySQL without its
    /// database, PostgreSQL with its schema.
    pub fn path(&self, name: &str) -> String {
        match self.engine {
            Engine::MySql => self.id(name),
            Engine::Postgres => format!("{}.{}", self.id(&self.spec.schema), self.id(name)),
        }
    }

    fn definer(&self, sql: &str) -> String {
        if self.spec.keep_definer || self.engine == Engine::Postgres {
            sql.to_string()
        } else {
            strip_definer(sql)
        }
    }

    /// `server`: version text for the comment.
    pub fn header(&mut self, server: &str) -> Result<(), String> {
        let spec = self.spec;
        let what = match self.engine {
            Engine::MySql => self.id(&spec.database),
            Engine::Postgres => format!("{}.{}", self.id(&spec.database), self.id(&spec.schema)),
        };
        let mut h = format!(
            "-- Telepad dump of {what}\n-- Server: {server}\n-- Restore with Run SQL file, the mysql client or psql.\n\n"
        );
        match self.engine {
            Engine::MySql => {
                h.push_str(
                    "/*!40101 SET NAMES utf8mb4 */;\n\
                     /*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;\n\
                     /*!40014 SET @OLD_UNIQUE_CHECKS=@@UNIQUE_CHECKS, UNIQUE_CHECKS=0 */;\n\
                     /*!40101 SET @OLD_SQL_MODE=@@SQL_MODE, SQL_MODE='NO_AUTO_VALUE_ON_ZERO' */;\n\
                     /*!40103 SET @OLD_TIME_ZONE=@@TIME_ZONE, TIME_ZONE='+00:00' */;\n",
                );
                if spec.create_database {
                    let db = self.id(&spec.database);
                    h.push_str(&format!(
                        "\nCREATE DATABASE IF NOT EXISTS {db} /*!40100 DEFAULT CHARACTER SET utf8mb4 */;\nUSE {db};\n"
                    ));
                }
            }
            Engine::Postgres => {
                h.push_str(
                    "SET client_encoding = 'UTF8';\n\
                     SET standard_conforming_strings = on;\n\
                     SET check_function_bodies = false;\n\
                     SET client_min_messages = warning;\n",
                );
                let sc = self.id(&spec.schema);
                if spec.create_database {
                    h.push_str(&format!("\nCREATE SCHEMA IF NOT EXISTS {sc};\n"));
                }
                h.push_str(&format!("SET search_path = {sc}, public;\n"));
            }
        }
        self.put(&h)
    }

    pub fn footer(&mut self) -> Result<(), String> {
        match self.engine {
            Engine::MySql => self.put(
                "\n/*!40103 SET TIME_ZONE=@OLD_TIME_ZONE */;\n\
                 /*!40101 SET SQL_MODE=@OLD_SQL_MODE */;\n\
                 /*!40014 SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS */;\n\
                 /*!40014 SET UNIQUE_CHECKS=@OLD_UNIQUE_CHECKS */;\n\
                 \n-- Dump completed\n",
            ),
            Engine::Postgres => self.put("\n-- Dump completed\n"),
        }
    }

    /// PostgreSQL: a sequence that is not an identity column's.
    pub fn sequence(&mut self, name: &str, definition: &str) -> Result<(), String> {
        let p = self.path(name);
        let mut s = format!("\n-- Sequence {p}\n");
        if self.spec.drop_first {
            s.push_str(&format!("DROP SEQUENCE IF EXISTS {p} CASCADE;\n"));
        }
        s.push_str(&format!(
            "CREATE SEQUENCE IF NOT EXISTS {p} {};\n",
            definition.trim()
        ));
        self.put(&s)
    }

    /// One table's `CREATE TABLE` (MySQL: the server's own text).
    pub fn table(&mut self, name: &str, create: &str) -> Result<(), String> {
        let p = self.path(name);
        let mut s = format!("\n--\n-- Table {p}\n--\n");
        if self.spec.drop_first {
            let cascade = if self.engine == Engine::Postgres {
                " CASCADE"
            } else {
                ""
            };
            s.push_str(&format!("DROP TABLE IF EXISTS {p}{cascade};\n"));
        }
        s.push_str(&semi(create));
        s.push('\n');
        self.put(&s)
    }

    pub fn data_start(&mut self, name: &str) -> Result<(), String> {
        let p = self.path(name);
        self.put(&format!("\n-- Data of {p}\n"))
    }

    /// Rows as `INSERT`s of at most `rows_per_insert` rows / 1 MiB each.
    pub fn rows(
        &mut self,
        name: &str,
        columns: &[String],
        rows: &[Vec<DumpValue>],
    ) -> Result<(), String> {
        let head = format!(
            "INSERT INTO {} ({}) VALUES\n",
            self.path(name),
            columns
                .iter()
                .map(|c| self.id(c))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let per = self.spec.rows_per_insert.max(1);
        let mut st = String::new();
        let mut n = 0;
        for row in rows {
            let vals: Vec<String> = row.iter().map(|v| literal(self.engine, v)).collect();
            if n == 0 {
                st.push_str(&head);
            } else {
                st.push_str(",\n");
            }
            st.push('(');
            st.push_str(&vals.join(", "));
            st.push(')');
            n += 1;
            if n >= per || st.len() >= MAX_INSERT_BYTES {
                st.push_str(";\n");
                self.put(&st)?;
                st.clear();
                n = 0;
            }
        }
        if n > 0 {
            st.push_str(";\n");
            self.put(&st)?;
        }
        Ok(())
    }

    /// PostgreSQL, after the data: indexes, foreign keys, `setval`s.
    pub fn after_data(&mut self, statements: &[String]) -> Result<(), String> {
        if statements.is_empty() {
            return Ok(());
        }
        let mut s = String::from("\n-- Indexes, foreign keys and sequence values\n");
        for st in statements {
            s.push_str(&semi(st));
            s.push('\n');
        }
        self.put(&s)
    }

    pub fn view(&mut self, name: &str, create: &str) -> Result<(), String> {
        let p = self.path(name);
        let mut s = format!("\n-- View {p}\n");
        if self.spec.drop_first {
            match self.engine {
                Engine::MySql => s.push_str(&format!("DROP VIEW IF EXISTS {p};\n")),
                Engine::Postgres => {
                    s.push_str(&format!("DROP VIEW IF EXISTS {p} CASCADE;\n"));
                }
            }
        }
        s.push_str(&semi(&self.definer(create)));
        s.push('\n');
        self.put(&s)
    }

    /// A procedure / function / trigger / event (`kind` = `PROCEDURE`, …).
    /// MySQL: between `DELIMITER ;;` and `DELIMITER ;`, in the SQL mode it
    /// was created with; PostgreSQL: `CREATE OR REPLACE …;` as the server
    /// gives it. `table`: a trigger's table (for its `DROP`).
    pub fn routine(
        &mut self,
        kind: &str,
        name: &str,
        table: Option<&str>,
        sql_mode: Option<&str>,
        create: &str,
    ) -> Result<(), String> {
        let id = match self.engine {
            Engine::MySql => self.id(name),
            Engine::Postgres => name.to_string(),
        };
        let mut s = format!("\n-- {} {id}\n", kind.to_ascii_lowercase());
        match self.engine {
            Engine::MySql => {
                if self.spec.drop_first {
                    s.push_str(&format!("DROP {kind} IF EXISTS {id};\n"));
                }
                if let Some(m) = sql_mode {
                    s.push_str(&format!(
                        "SET SESSION sql_mode = {};\n",
                        quote_str(Engine::MySql, m)
                    ));
                }
                s.push_str("DELIMITER ;;\n");
                s.push_str(self.definer(create).trim().trim_end_matches(";;"));
                s.push_str(";;\nDELIMITER ;\n");
            }
            Engine::Postgres => {
                if self.spec.drop_first
                    && kind == "TRIGGER"
                    && let Some(t) = table
                {
                    s.push_str(&format!(
                        "DROP TRIGGER IF EXISTS {} ON {};\n",
                        self.id(name),
                        self.path(t)
                    ));
                }
                s.push_str(&semi(create));
                s.push('\n');
            }
        }
        self.put(&s)
    }
}

fn first(rows: &[TextRow], col: usize) -> Option<String> {
    rows.first().and_then(|r| r.get(col).cloned().flatten())
}

fn col(r: &TextRow, i: usize) -> String {
    r.get(i).cloned().flatten().unwrap_or_default()
}

/// Read `spec` through `s` into `target` (compressed as chosen). `progress`
/// hears about every batch; `stop` (Cancel) ends it and removes the file.
pub fn run(
    s: &mut Session,
    spec: &DumpSpec,
    target: &Path,
    progress: &mut dyn FnMut(&DumpProgress),
    stop: &AtomicBool,
) -> Result<DumpDone, super::JobError> {
    run_dump(s, spec, target, progress, stop).map_err(|e| super::JobError::after(stop, e))
}

fn run_dump(
    s: &mut Session,
    spec: &DumpSpec,
    target: &Path,
    progress: &mut dyn FnMut(&DumpProgress),
    stop: &AtomicBool,
) -> Result<DumpDone, String> {
    let engine = s.engine();
    s.enter(&spec.database, &spec.schema)?;
    let server = s.version().unwrap_or_default();
    let mut sink = Sink::create(target, spec.compression, &format!("{}.sql", spec.database))?;
    // MySQL: read times in UTC (the header says so), then put the zone back.
    let zone = match engine {
        Engine::MySql => {
            let z = s
                .text_rows("", "SELECT @@session.time_zone")
                .ok()
                .and_then(|r| first(&r, 0));
            if z.is_some() {
                let _ = s.exec("", "SET time_zone = '+00:00'");
            }
            z
        }
        Engine::Postgres => None,
    };
    let r = {
        let mut out = Out::new(engine, spec, &mut sink);
        dump_into(s, &mut out, &server, progress, stop)
    };
    if let Some(z) = zone {
        let _ = s.exec(
            "",
            &format!("SET time_zone = {}", quote_str(Engine::MySql, &z)),
        );
    }
    match r {
        Ok(mut done) => {
            let w = sink.finish()?;
            done.raw = w.raw;
            done.stored = w.stored;
            done.file = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(done)
        }
        Err(e) => {
            sink.abort();
            Err(e)
        }
    }
}

fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

fn dump_into(
    s: &mut Session,
    out: &mut Out,
    server: &str,
    progress: &mut dyn FnMut(&DumpProgress),
    stop: &AtomicBool,
) -> Result<DumpDone, String> {
    let spec = out.spec;
    let engine = out.engine;
    let db = &spec.database;
    let lit = |v: &str| quote_str(engine, v);
    let mut done = DumpDone {
        tables: spec.tables.len(),
        ..Default::default()
    };
    let mut p = DumpProgress {
        tables: spec.tables.len(),
        ..Default::default()
    };
    out.header(server)?;
    let mut after = Vec::new();

    if engine == Engine::Postgres && spec.structure {
        let seqs = s.text_rows(
            db,
            &format!(
                "SELECT s.sequencename, s.data_type::text, s.start_value::text, s.min_value::text, \
                 s.max_value::text, s.increment_by::text, s.cycle::text, s.last_value::text \
                 FROM pg_sequences s JOIN pg_namespace n ON n.nspname = s.schemaname \
                 JOIN pg_class c ON c.relname = s.sequencename AND c.relnamespace = n.oid \
                 WHERE s.schemaname = {} AND NOT EXISTS (SELECT 1 FROM pg_depend d \
                 WHERE d.objid = c.oid AND d.deptype = 'i') ORDER BY 1",
                lit(&spec.schema)
            ),
        )?;
        for r in &seqs {
            let name = col(r, 0);
            let cycle = if col(r, 6) == "true" { " CYCLE" } else { "" };
            out.sequence(
                &name,
                &format!(
                    "AS {} INCREMENT BY {} MINVALUE {} MAXVALUE {} START WITH {}{cycle}",
                    col(r, 1),
                    col(r, 5),
                    col(r, 3),
                    col(r, 4),
                    col(r, 2)
                ),
            )?;
            if spec.data
                && let Some(last) = r.get(7).cloned().flatten()
            {
                after.push(format!(
                    "SELECT pg_catalog.setval({}, {last}, true)",
                    lit(&out.path(&name))
                ));
            }
        }
    }

    for (i, t) in spec.tables.iter().enumerate() {
        check(stop)?;
        p.what = t.clone();
        p.done = i;
        progress(&p);
        let (columns, create, extra) = match engine {
            Engine::MySql => my_table(s, db, t, spec.structure)?,
            Engine::Postgres => pg_table(s, db, out, t, spec)?,
        };
        if spec.structure {
            out.table(t, &create)?;
            after.extend(extra);
        }
        if spec.data && !columns.is_empty() {
            out.data_start(t)?;
            let q = format!(
                "SELECT {} FROM {}",
                columns
                    .iter()
                    .map(|c| quote_ident(engine, c))
                    .collect::<Vec<_>>()
                    .join(", "),
                match engine {
                    Engine::MySql =>
                        format!("{}.{}", quote_ident(engine, db), quote_ident(engine, t)),
                    Engine::Postgres => out.path(t),
                }
            );
            let batch = spec.rows_per_insert.clamp(1, 1000) * 10;
            let rows = s.stream_rows(db, &q, batch, &mut |names, rows| {
                check(stop)?;
                out.rows(t, names, &rows)?;
                p.rows += rows.len() as u64;
                p.bytes = out.bytes;
                progress(&p);
                Ok(())
            })?;
            done.rows += rows;
        }
    }
    p.done = spec.tables.len();
    if engine == Engine::Postgres {
        out.after_data(&after)?;
    }

    if spec.views {
        check(stop)?;
        p.what = "views".into();
        progress(&p);
        let views = match engine {
            Engine::MySql => {
                let names = s.text_rows(
                    db,
                    &format!(
                        "SELECT TABLE_NAME FROM information_schema.VIEWS WHERE TABLE_SCHEMA = {} ORDER BY TABLE_NAME",
                        lit(db)
                    ),
                )?;
                let mut v = Vec::new();
                for r in names {
                    let name = col(&r, 0);
                    let q = format!(
                        "SHOW CREATE VIEW {}.{}",
                        quote_ident(engine, db),
                        quote_ident(engine, &name)
                    );
                    match s.text_rows(db, &q).ok().and_then(|r| first(&r, 1)) {
                        Some(def) => v.push((name, def)),
                        None => done.skipped.push(format!("view {name}")),
                    }
                }
                v
            }
            Engine::Postgres => s
                .text_rows(
                    db,
                    &format!(
                        "SELECT c.relname, c.relkind::text, pg_get_viewdef(c.oid, true) FROM pg_class c \
                         JOIN pg_namespace n ON n.oid = c.relnamespace \
                         WHERE n.nspname = {} AND c.relkind IN ('v', 'm') ORDER BY 1",
                        lit(&spec.schema)
                    ),
                )?
                .into_iter()
                .map(|r| {
                    let name = col(&r, 0);
                    let kind = if col(&r, 1) == "m" {
                        "MATERIALIZED VIEW"
                    } else {
                        "VIEW"
                    };
                    let def = col(&r, 2);
                    let create = format!(
                        "CREATE {kind} {} AS\n{}",
                        out.path(&name),
                        def.trim().trim_end_matches(';')
                    );
                    (name, create)
                })
                .collect(),
        };
        for (name, create) in order_views(engine, views) {
            out.view(&name, &create)?;
            done.views += 1;
        }
    }

    if spec.routines {
        check(stop)?;
        p.what = "routines".into();
        progress(&p);
        match engine {
            Engine::MySql => {
                let list = s.text_rows(
                    db,
                    &format!(
                        "SELECT ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES \
                         WHERE ROUTINE_SCHEMA = {} ORDER BY ROUTINE_TYPE, ROUTINE_NAME",
                        lit(db)
                    ),
                )?;
                for r in list {
                    let (name, kind) = (col(&r, 0), col(&r, 1).to_ascii_uppercase());
                    let q = format!(
                        "SHOW CREATE {kind} {}.{}",
                        quote_ident(engine, db),
                        quote_ident(engine, &name)
                    );
                    let row = s.text_rows(db, &q).ok().and_then(|r| r.into_iter().next());
                    match row.as_ref().and_then(|r| r.get(2).cloned().flatten()) {
                        Some(def) => {
                            let mode = row.as_ref().and_then(|r| r.get(1).cloned().flatten());
                            if names_database(&def, db) {
                                done.notes.push(format!("{} {name}", kind.to_lowercase()));
                            }
                            out.routine(&kind, &name, None, mode.as_deref(), &def)?;
                            done.routines += 1;
                        }
                        None => done.skipped.push(format!("{} {name}", kind.to_lowercase())),
                    }
                }
            }
            Engine::Postgres => {
                let list = s.text_rows(
                    db,
                    &format!(
                        "SELECT p.proname, p.prokind::text, pg_get_functiondef(p.oid) FROM pg_proc p \
                         JOIN pg_namespace n ON n.oid = p.pronamespace \
                         WHERE n.nspname = {} AND p.prokind IN ('f', 'p') AND NOT EXISTS \
                         (SELECT 1 FROM pg_depend d WHERE d.objid = p.oid AND d.deptype = 'e') \
                         ORDER BY 1, p.oid",
                        lit(&spec.schema)
                    ),
                )?;
                for r in list {
                    let kind = if col(&r, 1) == "p" {
                        "PROCEDURE"
                    } else {
                        "FUNCTION"
                    };
                    out.routine(kind, &col(&r, 0), None, None, &col(&r, 2))?;
                    done.routines += 1;
                }
            }
        }
    }

    if spec.triggers {
        check(stop)?;
        p.what = "triggers".into();
        progress(&p);
        let chosen = |t: &str| spec.tables.iter().any(|x| x == t);
        match engine {
            Engine::MySql => {
                let list = s.text_rows(
                    db,
                    &format!(
                        "SELECT TRIGGER_NAME, EVENT_OBJECT_TABLE FROM information_schema.TRIGGERS \
                         WHERE TRIGGER_SCHEMA = {} ORDER BY EVENT_OBJECT_TABLE, ACTION_ORDER, TRIGGER_NAME",
                        lit(db)
                    ),
                )?;
                for r in list {
                    let (name, table) = (col(&r, 0), col(&r, 1));
                    if !chosen(&table) {
                        continue;
                    }
                    let q = format!(
                        "SHOW CREATE TRIGGER {}.{}",
                        quote_ident(engine, db),
                        quote_ident(engine, &name)
                    );
                    let row = s.text_rows(db, &q).ok().and_then(|r| r.into_iter().next());
                    match row.as_ref().and_then(|r| r.get(2).cloned().flatten()) {
                        Some(def) => {
                            let mode = row.as_ref().and_then(|r| r.get(1).cloned().flatten());
                            let def = unqualify_trigger(&def, db);
                            if names_database(&def, db) {
                                done.notes.push(format!("trigger {name}"));
                            }
                            out.routine("TRIGGER", &name, Some(&table), mode.as_deref(), &def)?;
                            done.triggers += 1;
                        }
                        None => done.skipped.push(format!("trigger {name}")),
                    }
                }
            }
            Engine::Postgres => {
                let list = s.text_rows(
                    db,
                    &format!(
                        "SELECT t.tgname, c.relname, pg_get_triggerdef(t.oid) FROM pg_trigger t \
                         JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                         WHERE n.nspname = {} AND NOT t.tgisinternal ORDER BY 2, 1",
                        lit(&spec.schema)
                    ),
                )?;
                for r in list {
                    let (name, table) = (col(&r, 0), col(&r, 1));
                    if chosen(&table) {
                        out.routine("TRIGGER", &name, Some(&table), None, &col(&r, 2))?;
                        done.triggers += 1;
                    }
                }
            }
        }
    }

    if spec.events && engine == Engine::MySql {
        check(stop)?;
        p.what = "events".into();
        progress(&p);
        // Servers without the event scheduler's tables just have none.
        let list = s
            .text_rows(
                db,
                &format!(
                    "SELECT EVENT_NAME FROM information_schema.EVENTS WHERE EVENT_SCHEMA = {} ORDER BY EVENT_NAME",
                    lit(db)
                ),
            )
            .unwrap_or_default();
        for r in list {
            let name = col(&r, 0);
            let q = format!(
                "SHOW CREATE EVENT {}.{}",
                quote_ident(engine, db),
                quote_ident(engine, &name)
            );
            let row = s.text_rows(db, &q).ok().and_then(|r| r.into_iter().next());
            match row.as_ref().and_then(|r| r.get(3).cloned().flatten()) {
                Some(def) => {
                    let mode = row.as_ref().and_then(|r| r.get(1).cloned().flatten());
                    if names_database(&def, db) {
                        done.notes.push(format!("event {name}"));
                    }
                    out.routine("EVENT", &name, None, mode.as_deref(), &def)?;
                    done.events += 1;
                }
                None => done.skipped.push(format!("event {name}")),
            }
        }
    }

    out.footer()?;
    p.what = "done".into();
    p.bytes = out.bytes;
    progress(&p);
    Ok(done)
}

/// MySQL: the columns to `SELECT` (generated ones left out) and the
/// `CREATE TABLE`.
fn my_table(
    s: &mut Session,
    db: &str,
    t: &str,
    structure: bool,
) -> Result<(Vec<String>, String, Vec<String>), String> {
    let e = Engine::MySql;
    let cols = s.text_rows(
        db,
        &format!(
            "SELECT COLUMN_NAME, EXTRA FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} ORDER BY ORDINAL_POSITION",
            quote_str(e, db),
            quote_str(e, t)
        ),
    )?;
    let columns = cols
        .iter()
        .filter(|r| !col(r, 1).to_ascii_uppercase().contains("GENERATED"))
        .map(|r| col(r, 0))
        .collect();
    let create = if structure {
        let q = format!(
            "SHOW CREATE TABLE {}.{}",
            quote_ident(e, db),
            quote_ident(e, t)
        );
        first(&s.text_rows(db, &q)?, 1).ok_or_else(|| format!("no CREATE TABLE for {t}"))?
    } else {
        String::new()
    };
    Ok((columns, create, Vec::new()))
}

/// PostgreSQL: the columns to `SELECT`, the `CREATE TABLE` built from the
/// catalog, and what follows the data (indexes, foreign keys, identity
/// values).
fn pg_table(
    s: &mut Session,
    db: &str,
    out: &Out,
    t: &str,
    spec: &DumpSpec,
) -> Result<(Vec<String>, String, Vec<String>), String> {
    let e = Engine::Postgres;
    let path = out.path(t);
    let rel = quote_str(e, &path);
    let cols = s.text_rows(
        db,
        &format!(
            "SELECT a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull::text, \
             pg_get_expr(d.adbin, d.adrelid), a.attidentity::text, a.attgenerated::text \
             FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE a.attrelid = {rel}::regclass AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
        ),
    )?;
    let mut columns = Vec::new();
    let mut lines = Vec::new();
    let mut after = Vec::new();
    for r in &cols {
        let name = col(r, 0);
        let mut line = format!("    {} {}", quote_ident(e, &name), col(r, 1));
        let default = r.get(3).cloned().flatten();
        match (col(r, 5).as_str(), col(r, 4).as_str()) {
            ("s", _) => {
                line.push_str(&format!(
                    " GENERATED ALWAYS AS ({}) STORED",
                    default.unwrap_or_default()
                ));
            }
            (_, id @ ("a" | "d")) => {
                let how = if id == "a" { "ALWAYS" } else { "BY DEFAULT" };
                line.push_str(&format!(" GENERATED {how} AS IDENTITY"));
                if spec.data {
                    let c = quote_ident(e, &name);
                    after.push(format!(
                        "SELECT pg_catalog.setval(pg_get_serial_sequence({rel}, {}), \
                         COALESCE((SELECT MAX({c}) FROM {path}), 1), \
                         (SELECT MAX({c}) FROM {path}) IS NOT NULL)",
                        quote_str(e, &name)
                    ));
                }
                columns.push(name.clone());
            }
            _ => {
                if let Some(d) = default {
                    line.push_str(&format!(" DEFAULT {d}"));
                }
                columns.push(name.clone());
            }
        }
        if col(r, 2) == "true" {
            line.push_str(" NOT NULL");
        }
        lines.push(line);
    }
    if !spec.structure {
        return Ok((columns, String::new(), Vec::new()));
    }
    let cons = s.text_rows(
        db,
        &format!(
            "SELECT conname, contype::text, pg_get_constraintdef(oid) FROM pg_constraint \
             WHERE conrelid = {rel}::regclass ORDER BY CASE contype WHEN 'p' THEN 0 WHEN 'u' THEN 1 \
             WHEN 'c' THEN 2 WHEN 'x' THEN 3 ELSE 4 END, conname"
        ),
    )?;
    for r in &cons {
        let def = format!("CONSTRAINT {} {}", quote_ident(e, &col(r, 0)), col(r, 2));
        match col(r, 1).as_str() {
            "f" => after.push(format!("ALTER TABLE {path} ADD {def}")),
            "n" => {}
            _ => lines.push(format!("    {def}")),
        }
    }
    let idx = s.text_rows(
        db,
        &format!(
            "SELECT pg_get_indexdef(i.indexrelid) FROM pg_index i WHERE i.indrelid = {rel}::regclass \
             AND NOT EXISTS (SELECT 1 FROM pg_constraint c WHERE c.conindid = i.indexrelid) \
             ORDER BY i.indexrelid"
        ),
    )?;
    // Indexes before foreign keys and setvals.
    let mut ordered: Vec<String> = idx.iter().map(|r| col(r, 0)).collect();
    ordered.extend(after);
    let create = format!("CREATE TABLE {path} (\n{}\n)", lines.join(",\n"));
    Ok((columns, create, ordered))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/db")
            .join(name);
        std::fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
            .replace("\r\n", "\n")
    }

    fn check_fixture(name: &str, got: &str) {
        if std::env::var("TELEPAD_BLESS").is_ok() {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/db")
                .join(name);
            std::fs::write(p, got).unwrap();
        }
        assert_eq!(got, fixture(name), "set TELEPAD_BLESS=1 to rewrite {name}");
    }

    fn v(s: &str) -> DumpValue {
        DumpValue::Text(s.into())
    }

    /// Statements of a dump without the `--` lines above them.
    fn statements(engine: Engine, text: &str) -> Vec<String> {
        super::super::sql::split_statements(engine, text)
            .into_iter()
            .map(|r| {
                text[r]
                    .lines()
                    .skip_while(|l| l.starts_with("--"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect()
    }

    #[test]
    fn literals_survive_the_clients() {
        let m = Engine::MySql;
        assert_eq!(literal(m, &DumpValue::Null), "NULL");
        assert_eq!(literal(m, &DumpValue::Num("-12.50".into())), "-12.50");
        assert_eq!(literal(m, &DumpValue::Num("1e+20".into())), "1e+20");
        assert_eq!(literal(m, &DumpValue::Num("x".into())), "'x'");
        assert_eq!(
            literal(m, &v("it's\\ \n\r\0\u{1a} é")),
            "'it\\'s\\\\ \\n\\r\\0\\Z é'"
        );
        assert_eq!(literal(m, &DumpValue::Bytes(vec![0, 0xff, 7])), "0x00FF07");
        assert_eq!(literal(m, &DumpValue::Bytes(vec![])), "''");
        let p = Engine::Postgres;
        assert_eq!(literal(p, &v("it's \\x")), "'it''s \\x'");
        assert_eq!(literal(p, &DumpValue::Bytes(vec![1, 0xab])), "'\\x01AB'");
    }

    #[test]
    fn definers_go_and_views_follow_what_they_read() {
        assert_eq!(
            strip_definer(
                "CREATE ALGORITHM=UNDEFINED DEFINER=`app`@`%` SQL SECURITY DEFINER VIEW `v` AS select 1"
            ),
            "CREATE ALGORITHM=UNDEFINED SQL SECURITY DEFINER VIEW `v` AS select 1"
        );
        assert_eq!(
            strip_definer("CREATE DEFINER='root'@'localhost' PROCEDURE `p`() BEGIN END"),
            "CREATE PROCEDURE `p`() BEGIN END"
        );
        assert_eq!(
            strip_definer("/*!50003 CREATE*/ /*!50017 DEFINER=`a`@`10.0.0.%`*/ /*!50003 TRIGGER t"),
            "/*!50003 CREATE*/ /*!50017*/ /*!50003 TRIGGER t"
        );
        let views = vec![
            ("v_top".to_string(), "select * from `v_mid`".to_string()),
            ("v_mid".to_string(), "select * from `v_base`".to_string()),
            ("v_base".to_string(), "select * from `items`".to_string()),
        ];
        let names: Vec<String> = order_views(Engine::MySql, views)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["v_base", "v_mid", "v_top"]);
        assert_eq!(
            unqualify_trigger(
                "CREATE TRIGGER shop.t1 BEFORE INSERT ON `shop` . items FOR EACH ROW SET NEW.a = shop.f()",
                "shop"
            ),
            "CREATE TRIGGER t1 BEFORE INSERT ON items FOR EACH ROW SET NEW.a = shop.f()"
        );
        assert!(names_database("DELETE FROM `shop`.parts", "shop"));
        assert!(names_database("DELETE FROM SHOP.parts", "shop"));
        assert!(!names_database(
            "DELETE FROM shopping.parts WHERE a = 'shop'",
            "shop"
        ));
        let cycle = vec![
            ("a".to_string(), "select * from `b`".to_string()),
            ("b".to_string(), "select * from `a`".to_string()),
        ];
        assert_eq!(order_views(Engine::MySql, cycle).len(), 2);
    }

    fn mysql_spec() -> DumpSpec {
        DumpSpec {
            database: "shop".into(),
            tables: vec!["items".into()],
            drop_first: true,
            create_database: true,
            rows_per_insert: 2,
            ..Default::default()
        }
    }

    /// Made-up objects through every part of a MySQL dump.
    #[test]
    fn mysql_dump_matches_its_fixture() {
        let spec = mysql_spec();
        let mut buf = Vec::new();
        let mut out = Out::new(Engine::MySql, &spec, &mut buf);
        out.header("10.11.6-MariaDB").unwrap();
        out.table(
            "items",
            "CREATE TABLE `items` (\n  `id` int(11) NOT NULL AUTO_INCREMENT,\n  `name` varchar(50) NOT NULL,\n  `photo` blob DEFAULT NULL,\n  PRIMARY KEY (`id`)\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4",
        )
        .unwrap();
        out.data_start("items").unwrap();
        let cols = ["id".to_string(), "name".into(), "photo".into()];
        out.rows(
            "items",
            &cols,
            &[
                vec![
                    DumpValue::Num("1".into()),
                    v("Widget; large"),
                    DumpValue::Null,
                ],
                vec![
                    DumpValue::Num("2".into()),
                    v("O'Brien\nline"),
                    DumpValue::Bytes(vec![0x89, 0x50]),
                ],
                vec![
                    DumpValue::Num("3".into()),
                    v("DELIMITER //"),
                    DumpValue::Null,
                ],
            ],
        )
        .unwrap();
        out.view(
            "v_items",
            "CREATE ALGORITHM=UNDEFINED DEFINER=`app`@`%` SQL SECURITY DEFINER VIEW `v_items` AS select `items`.`id` AS `id` from `items`",
        )
        .unwrap();
        out.routine(
            "PROCEDURE",
            "touch_item",
            None,
            Some("STRICT_TRANS_TABLES"),
            "CREATE DEFINER=`app`@`%` PROCEDURE `touch_item`(IN p_id INT)\nBEGIN\n  UPDATE items SET name = name WHERE id = p_id;\nEND",
        )
        .unwrap();
        out.routine(
            "TRIGGER",
            "items_bi",
            Some("items"),
            Some(""),
            "CREATE DEFINER=`app`@`%` TRIGGER items_bi BEFORE INSERT ON items FOR EACH ROW BEGIN SET NEW.name = TRIM(NEW.name); END",
        )
        .unwrap();
        out.footer().unwrap();
        let text = String::from_utf8(buf).unwrap();
        check_fixture("dump_mysql.sql", &text);
        // What the restore splits it into (#243 / #244).
        let pieces = statements(Engine::MySql, &text);
        assert!(
            pieces
                .iter()
                .any(|p| p.starts_with("CREATE PROCEDURE `touch_item`") && p.ends_with("END"))
        );
        assert!(
            pieces
                .iter()
                .any(|p| p.starts_with("CREATE TRIGGER items_bi"))
        );
        assert_eq!(
            pieces
                .iter()
                .filter(|p| p.starts_with("INSERT INTO"))
                .count(),
            2
        );
        assert!(!pieces.iter().any(|p| p.contains("DEFINER=")));
    }

    #[test]
    fn postgres_dump_matches_its_fixture() {
        let spec = DumpSpec {
            database: "crm".into(),
            schema: "sales".into(),
            tables: vec!["orders".into()],
            drop_first: true,
            create_database: true,
            rows_per_insert: 100,
            ..Default::default()
        };
        let mut buf = Vec::new();
        let mut out = Out::new(Engine::Postgres, &spec, &mut buf);
        out.header("PostgreSQL 16.4").unwrap();
        out.sequence(
            "order_no_seq",
            "AS bigint INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1",
        )
        .unwrap();
        out.table(
            "orders",
            "CREATE TABLE \"sales\".\"orders\" (\n    \"id\" integer GENERATED BY DEFAULT AS IDENTITY NOT NULL,\n    \"note\" text DEFAULT 'n/a'::text,\n    \"data\" bytea,\n    CONSTRAINT \"orders_pkey\" PRIMARY KEY (id)\n)",
        )
        .unwrap();
        out.data_start("orders").unwrap();
        out.rows(
            "orders",
            &["id".to_string(), "note".into(), "data".into()],
            &[
                vec![v("1"), v("it's; fine"), v("\\x0102")],
                vec![v("2"), DumpValue::Null, DumpValue::Null],
            ],
        )
        .unwrap();
        out.after_data(&[
            "CREATE INDEX orders_note ON sales.orders USING btree (note)".into(),
            "SELECT pg_catalog.setval('\"sales\".\"order_no_seq\"', 41, true)".into(),
        ])
        .unwrap();
        out.view(
            "open_orders",
            "CREATE VIEW \"sales\".\"open_orders\" AS\n SELECT id FROM sales.orders",
        )
        .unwrap();
        out.routine(
            "FUNCTION",
            "touch",
            None,
            None,
            "CREATE OR REPLACE FUNCTION sales.touch()\n RETURNS trigger\n LANGUAGE plpgsql\nAS $function$ BEGIN NEW.note := 'x;y'; RETURN NEW; END $function$\n",
        )
        .unwrap();
        out.routine(
            "TRIGGER",
            "orders_touch",
            Some("orders"),
            None,
            "CREATE TRIGGER orders_touch BEFORE INSERT ON sales.orders FOR EACH ROW EXECUTE FUNCTION sales.touch()",
        )
        .unwrap();
        out.footer().unwrap();
        let text = String::from_utf8(buf).unwrap();
        check_fixture("dump_pg.sql", &text);
        let pieces = statements(Engine::Postgres, &text);
        assert!(pieces.iter().any(
            |p| p.starts_with("CREATE OR REPLACE FUNCTION sales.touch()")
                && p.ends_with("$function$")
        ));
        assert_eq!(
            pieces
                .iter()
                .filter(|p| p.starts_with("INSERT INTO"))
                .count(),
            1
        );
    }

    #[test]
    fn batches_close_at_the_row_count() {
        let spec = DumpSpec {
            database: "shop".into(),
            rows_per_insert: 3,
            ..Default::default()
        };
        let mut buf = Vec::new();
        let mut out = Out::new(Engine::MySql, &spec, &mut buf);
        let rows: Vec<Vec<DumpValue>> = (0..7)
            .map(|i| vec![DumpValue::Num(i.to_string())])
            .collect();
        out.rows("t", &["a".to_string()], &rows).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert_eq!(text.matches("INSERT INTO").count(), 3);
        assert_eq!(
            DumpSpec {
                database: "my shop".into(),
                ..Default::default()
            }
            .file_name(),
            "my_shop.sql.gz"
        );
    }
}
