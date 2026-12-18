//! Run SQL file (#244): restore a dump (`.sql`, `.sql.gz`, `.sql.zip`) into
//! the chosen database.
//!
//! [`plan`] reads the whole text first, without running anything: the
//! statements (split with `DELIMITER`, quotes, comments and `$tag$` bodies,
//! #243), how many of each kind, every dangerous one (`DROP`, `TRUNCATE`,
//! `DELETE` / `UPDATE` without `WHERE`), the lines that would switch to
//! another database (`USE`, `CREATE DATABASE`, `\connect`), and what the
//! server cannot take: `psql` meta-commands (`\connect`, `\restrict`, …),
//! `COPY … FROM stdin` with its data, and `mysql` client commands other than
//! `DELIMITER` / `USE`. Those are reported and never sent.
//!
//! [`run`] sends the statements one by one after the user confirmed the
//! preview (the GUI asks for the database name typed). PostgreSQL may run
//! them in one transaction; MySQL commits DDL on its own anyway.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::Engine;
use super::client::Session;
use super::sql::{self, Splitter};

/// Most bytes a SQL file may have, unpacked (it is read whole).
pub const MAX_FILE_BYTES: u64 = 2 << 30;
/// Failed statements kept in a result (the count goes on).
const MAX_FAILURES: usize = 500;

/// One statement to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub range: Range<usize>,
    /// Line of the file it starts on (1 = first).
    pub line: usize,
    /// `USE`, `CREATE / DROP DATABASE`: switches away from the chosen
    /// database; left out when the user says so.
    pub switch: bool,
}

/// What a file holds, before anything runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub statements: Vec<Stmt>,
    /// Statement kinds (`CREATE TABLE`, `INSERT`, …) and how many, most first.
    pub kinds: Vec<(String, usize)>,
    /// `line N: <statement>` of every dangerous statement.
    pub dangers: Vec<String>,
    /// `line N: <statement>` of every line that switches the database.
    pub switches: Vec<String>,
    /// `line N: <text>` of what is not sent (meta-commands, `COPY` data).
    pub unsupported: Vec<String>,
    pub bytes: u64,
}

impl Plan {
    /// How many statements run with `skip_switches`.
    pub fn to_run(&self, skip_switches: bool) -> usize {
        self.statements
            .iter()
            .filter(|s| !(skip_switches && s.switch))
            .count()
    }
}

/// First line of a statement, at most 120 characters.
pub fn head(st: &str) -> String {
    let mut code = st
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("--"));
    let line = code.next().unwrap_or("");
    let mut h: String = line.chars().take(120).collect();
    if h.len() < line.len() || code.next().is_some() {
        h.push_str(" …");
    }
    h
}

/// Where the code of `st` starts: after blanks and comments (not MySQL
/// `/*!…*/`, which is code).
fn code_start(engine: Engine, st: &str) -> usize {
    let b = st.as_bytes();
    let mut i = 0;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let rest = &b[i..];
        if rest.starts_with(b"--") || (engine == Engine::MySql && rest.starts_with(b"#")) {
            i += rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*")
            && !(engine == Engine::MySql && (rest.starts_with(b"/*!") || rest.starts_with(b"/*M!")))
        {
            i += st[i + 2..].find("*/").map_or(rest.len(), |p| p + 4);
        } else {
            return i;
        }
    }
}

/// `mysql` client commands the server does not know (besides `DELIMITER`,
/// which the splitter reads, and `USE`, which the server runs).
const MYSQL_CLIENT: [&str; 18] = [
    "SOURCE",
    "CONNECT",
    "CHARSET",
    "TEE",
    "NOTEE",
    "SYSTEM",
    "PROMPT",
    "PAGER",
    "NOPAGER",
    "WARNINGS",
    "NOWARNING",
    "REHASH",
    "QUIT",
    "EXIT",
    "EGO",
    "GO",
    "PRINT",
    "EDIT",
];

/// The kind of a statement: `CREATE TABLE`, `INSERT`, `SET`, …
pub fn kind(engine: Engine, st: &str) -> String {
    const OBJECTS: [&str; 16] = [
        "TABLE",
        "VIEW",
        "PROCEDURE",
        "FUNCTION",
        "TRIGGER",
        "EVENT",
        "INDEX",
        "SEQUENCE",
        "DATABASE",
        "SCHEMA",
        "TYPE",
        "EXTENSION",
        "MATERIALIZED",
        "USER",
        "ROLE",
        "CONSTRAINT",
    ];
    let w = sql::words(engine, st);
    let Some(first) = w.first() else {
        return String::new();
    };
    if matches!(first.as_str(), "CREATE" | "DROP" | "ALTER")
        && let Some(o) = w
            .iter()
            .skip(1)
            .take(10)
            .find(|x| OBJECTS.contains(&x.as_str()))
    {
        let o = if o == "MATERIALIZED" {
            "MATERIALIZED VIEW"
        } else {
            o
        };
        return format!("{first} {o}");
    }
    first.clone()
}

/// Read `text` (nothing runs): the statements and the preview.
pub fn plan(engine: Engine, text: &str) -> Plan {
    let mut p = Plan {
        bytes: text.len() as u64,
        ..Default::default()
    };
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    let mut sp = Splitter::new(engine, text);
    let (mut line, mut pos) = (1usize, 0usize);
    let mut line_of = |at: usize| {
        if at >= pos {
            line += text.as_bytes()[pos..at]
                .iter()
                .filter(|&&c| c == b'\n')
                .count();
            pos = at;
        }
        line
    };
    while let Some(mut r) = sp.next() {
        // Meta-commands on their own line at the start: reported, cut off.
        loop {
            let st = &text[r.clone()];
            let c = r.start + code_start(engine, st);
            if !text[c..r.end].starts_with('\\') {
                break;
            }
            let end = text[c..r.end].find('\n').map_or(r.end, |n| c + n);
            p.unsupported
                .push(format!("line {}: {}", line_of(c), text[c..end].trim_end()));
            let rest = &text[end..r.end];
            let lead = rest.len() - rest.trim_start().len();
            r = (end + lead)..r.end;
            if r.is_empty() {
                break;
            }
        }
        if r.is_empty() {
            continue;
        }
        let st = &text[r.clone()];
        let at = line_of(r.start + code_start(engine, st));
        let words = sql::words(engine, st);
        let first = words.first().map(String::as_str).unwrap_or("");
        // COPY … FROM stdin: the data follows up to a line `\.`; skip it.
        if engine == Engine::Postgres
            && first == "COPY"
            && words.windows(2).any(|w| w[0] == "FROM" && w[1] == "STDIN")
        {
            p.unsupported.push(format!(
                "line {at}: {} (its data is not loaded: dump with --inserts)",
                head(st)
            ));
            let from = text[r.end..].find('\n').map_or(text.len(), |n| r.end + n);
            let mut end = text.len();
            let mut k = from;
            while let Some(n) = text[k..].find("\n\\.") {
                let after = k + n + 3;
                let tail = &text[after..];
                if tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n") {
                    end = after;
                    break;
                }
                k = after;
            }
            sp.skip_to(end);
            continue;
        }
        if engine == Engine::MySql
            && MYSQL_CLIENT.contains(&first)
            && !st.trim().contains('\n')
            && sql::words(engine, st).len() <= 3
        {
            p.unsupported.push(format!("line {at}: {}", head(st)));
            continue;
        }
        let k = kind(engine, st);
        let switch = match engine {
            Engine::MySql => {
                first == "USE"
                    || k == "CREATE DATABASE"
                    || k == "CREATE SCHEMA"
                    || k == "DROP DATABASE"
                    || k == "DROP SCHEMA"
            }
            Engine::Postgres => k == "CREATE DATABASE" || k == "DROP DATABASE",
        };
        if switch {
            p.switches.push(format!("line {at}: {}", head(st)));
        }
        if sql::danger(engine, st).is_some() {
            p.dangers.push(format!("line {at}: {}", head(st)));
        }
        *kinds.entry(k).or_default() += 1;
        p.statements.push(Stmt {
            range: r,
            line: at,
            switch,
        });
    }
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    p.kinds = kinds;
    p
}

/// How to run a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunOpts {
    /// Stop at the first error (else go on and list the errors).
    pub stop_on_error: bool,
    /// PostgreSQL: everything in one transaction.
    pub one_transaction: bool,
    /// Leave out `USE` / `CREATE DATABASE` / `DROP DATABASE`, so the file
    /// goes into the chosen database.
    pub skip_switches: bool,
}

impl Default for RunOpts {
    fn default() -> Self {
        Self {
            stop_on_error: true,
            one_transaction: true,
            skip_switches: true,
        }
    }
}

/// Where a running file is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunProgress {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    /// Position in the file, of `total_bytes`.
    pub bytes: u64,
    pub total_bytes: u64,
}

/// A statement that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// 1 = the first statement sent.
    pub number: usize,
    pub line: usize,
    pub head: String,
    pub error: String,
}

/// How a run ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunDone {
    pub ran: usize,
    pub total: usize,
    pub rows: u64,
    pub skipped: usize,
    pub failures: Vec<Failure>,
    pub failed: usize,
    pub cancelled: bool,
    /// PostgreSQL transaction undone (stop at error, or Cancel).
    pub rolled_back: bool,
    pub millis: u64,
}

impl RunDone {
    pub fn ok(&self) -> bool {
        self.failed == 0 && !self.cancelled
    }

    /// One line for the status and the SQL log.
    pub fn summary(&self) -> String {
        let mut s = format!("{} of {} statement(s) ran", self.ran, self.total);
        if self.rows > 0 {
            s.push_str(&format!(", {} row(s)", self.rows));
        }
        if self.failed > 0 {
            s.push_str(&format!(", {} failed", self.failed));
        }
        if self.skipped > 0 {
            s.push_str(&format!(
                ", {} USE / database line(s) left out",
                self.skipped
            ));
        }
        if self.cancelled {
            s.push_str(", cancelled");
        }
        if self.rolled_back {
            s.push_str(" — rolled back, nothing kept");
        }
        s
    }
}

/// Send the planned statements of `text` into `(database, schema)`
/// (schema: PostgreSQL only). `stop` (Cancel) ends it after the statement
/// that runs.
pub fn run(
    s: &mut Session,
    (database, schema): (&str, &str),
    text: &str,
    plan: &Plan,
    opts: RunOpts,
    progress: &mut dyn FnMut(&RunProgress),
    stop: &AtomicBool,
) -> Result<RunDone, String> {
    let started = Instant::now();
    let engine = s.engine();
    s.enter(database, schema)?;
    let tx = opts.one_transaction && engine == Engine::Postgres;
    let savepoints = tx && !opts.stop_on_error;
    let mut done = RunDone {
        total: plan.to_run(opts.skip_switches),
        ..Default::default()
    };
    let mut p = RunProgress {
        total: done.total,
        total_bytes: plan.bytes,
        ..Default::default()
    };
    if tx {
        s.exec(database, "BEGIN")?;
    }
    let mut last = Instant::now();
    let mut number = 0;
    for st in &plan.statements {
        if stop.load(Ordering::Relaxed) {
            done.cancelled = true;
            break;
        }
        if opts.skip_switches && st.switch {
            done.skipped += 1;
            continue;
        }
        number += 1;
        if savepoints {
            s.exec(database, "SAVEPOINT telepad_run")?;
        }
        let sql = &text[st.range.clone()];
        match s.exec(database, sql) {
            Ok(n) => {
                done.ran += 1;
                done.rows += n;
                if savepoints {
                    s.exec(database, "RELEASE SAVEPOINT telepad_run")?;
                }
            }
            Err(e) => {
                if stop.load(Ordering::Relaxed) {
                    done.cancelled = true;
                    break;
                }
                done.failed += 1;
                if done.failures.len() < MAX_FAILURES {
                    done.failures.push(Failure {
                        number,
                        line: st.line,
                        head: head(sql),
                        error: e,
                    });
                }
                if savepoints {
                    s.exec(database, "ROLLBACK TO SAVEPOINT telepad_run")?;
                }
                if opts.stop_on_error {
                    break;
                }
            }
        }
        p.done = number;
        p.failed = done.failed;
        p.bytes = st.range.end as u64;
        if last.elapsed() >= Duration::from_millis(150) {
            progress(&p);
            last = Instant::now();
        }
    }
    if tx {
        if done.cancelled || (opts.stop_on_error && done.failed > 0) {
            let _ = s.exec(database, "ROLLBACK");
            done.rolled_back = true;
        } else {
            s.exec(database, "COMMIT")?;
        }
    }
    p.done = number;
    p.bytes = plan.bytes;
    progress(&p);
    done.millis = started.elapsed().as_millis() as u64;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MY: Engine = Engine::MySql;
    const PG: Engine = Engine::Postgres;

    fn sent(text: &str, p: &Plan) -> Vec<String> {
        p.statements
            .iter()
            .map(|s| text[s.range.clone()].to_string())
            .collect()
    }

    #[test]
    fn mysqldump_with_routines_and_client_commands() {
        let text = "-- MySQL dump 10.13\n\
            /*!40101 SET NAMES utf8mb4 */;\n\
            CREATE DATABASE /*!32312 IF NOT EXISTS*/ `shop`;\n\
            USE `shop`;\n\
            DROP TABLE IF EXISTS `items`;\n\
            CREATE TABLE `items` (`id` int);\n\
            INSERT INTO `items` VALUES (1),(2);\n\
            INSERT INTO `items` VALUES (3);\n\
            DELETE FROM `items`;\n\
            source other.sql\n;\n\
            DELIMITER ;;\n\
            CREATE DEFINER=`a`@`%` PROCEDURE `p`() BEGIN SELECT 1; END ;;\n\
            DELIMITER ;\n";
        let p = plan(MY, text);
        let s = sent(text, &p);
        assert_eq!(s.len(), 9, "{s:?}");
        assert!(s[8].starts_with("CREATE DEFINER") && s[8].ends_with("END"));
        assert_eq!(
            p.kinds,
            vec![
                ("INSERT".to_string(), 2),
                ("CREATE DATABASE".to_string(), 1),
                ("CREATE PROCEDURE".to_string(), 1),
                ("CREATE TABLE".to_string(), 1),
                ("DELETE".to_string(), 1),
                ("DROP TABLE".to_string(), 1),
                ("SET".to_string(), 1),
                ("USE".to_string(), 1),
            ]
        );
        assert_eq!(
            p.dangers,
            [
                "line 5: DROP TABLE IF EXISTS `items`;",
                "line 9: DELETE FROM `items`;"
            ]
            .map(|x| x.trim_end_matches(';').to_string())
        );
        assert_eq!(p.switches.len(), 2);
        assert!(p.switches[0].starts_with("line 3: CREATE DATABASE"));
        assert_eq!(p.unsupported, ["line 10: source other.sql"]);
        assert_eq!(p.statements[2].line, 4);
        assert!(p.statements[2].switch);
        assert_eq!(p.to_run(true), 7);
        assert_eq!(p.to_run(false), 9);
    }

    #[test]
    fn pg_dump_meta_commands_and_copy_data_are_not_sent() {
        let text = "--\n-- PostgreSQL database dump\n--\n\\restrict AbC123\n\
            SET statement_timeout = 0;\n\
            \\connect shop\n\
            CREATE TABLE public.t (a text);\n\
            COPY public.t (a) FROM stdin;\n\
            it's; a\n\
            b\\.c\n\
            \\.\n\
            CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;\n\
            \\unrestrict AbC123\n";
        let p = plan(PG, text);
        let s = sent(text, &p);
        assert_eq!(
            s,
            [
                "SET statement_timeout = 0",
                "CREATE TABLE public.t (a text)",
                "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql"
            ]
        );
        assert_eq!(p.unsupported.len(), 4, "{:?}", p.unsupported);
        assert_eq!(p.unsupported[0], "line 4: \\restrict AbC123");
        assert_eq!(p.unsupported[1], "line 6: \\connect shop");
        assert!(p.unsupported[2].starts_with("line 8: COPY public.t (a) FROM stdin"));
        assert_eq!(p.unsupported[3], "line 13: \\unrestrict AbC123");
        assert_eq!(p.statements[1].line, 7);
        assert!(p.dangers.is_empty() && p.switches.is_empty());
    }

    #[test]
    fn kinds_and_heads() {
        assert_eq!(
            kind(MY, "CREATE OR REPLACE ALGORITHM=MERGE VIEW v AS SELECT 1"),
            "CREATE VIEW"
        );
        assert_eq!(
            kind(MY, "/*!50003 CREATE*/ /*!50003 TRIGGER t */"),
            "CREATE TRIGGER"
        );
        assert_eq!(kind(PG, "CREATE UNIQUE INDEX i ON t (a)"), "CREATE INDEX");
        assert_eq!(
            kind(PG, "CREATE MATERIALIZED VIEW m AS SELECT 1"),
            "CREATE MATERIALIZED VIEW"
        );
        assert_eq!(kind(PG, "insert into t values (1)"), "INSERT");
        assert_eq!(head("-- c\nSELECT 1"), "SELECT 1");
        assert_eq!(head("SELECT 1,\n 2"), "SELECT 1, …");
        let done = RunDone {
            ran: 3,
            total: 5,
            failed: 1,
            skipped: 1,
            rolled_back: true,
            ..Default::default()
        };
        assert_eq!(
            done.summary(),
            "3 of 5 statement(s) ran, 1 failed, 1 USE / database line(s) left out — rolled back, nothing kept"
        );
    }
}
