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

pub use telepad_domain::db::restore::*;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::Engine;
use super::client::Session;
/// Failed statements kept in a result (the count goes on).
const MAX_FAILURES: usize = 500;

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
