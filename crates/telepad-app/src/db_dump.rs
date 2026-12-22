//! Export database, Run SQL file and the zip entry chooser of the database
//! windows (#244). Called from [`crate::db::update`] for their messages.
//!
//! - **Export database…** reads only (also on Read-only connections): the
//!   form picks tables and what to write, a save dialog asks for the file,
//!   the worker writes it ([`telepad_domain::db::dump`]).
//! - **Run SQL file…** (never on Read-only connections): an open dialog, the
//!   file read and planned without running anything, a preview, the target
//!   database's name typed, then the worker runs it
//!   ([`telepad_domain::db::restore`]). Never from a refresh or in the
//!   background.

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use telepad_domain::db::JobError;

use telepad_domain::db::TableKind;
use telepad_domain::db::compress::Compression;
use telepad_domain::db::dump::{DEFAULT_ROWS_PER_INSERT, DumpDone, DumpProgress, DumpSpec};
use telepad_domain::db::human_size;
use telepad_domain::db::restore::{Plan, RunDone, RunOpts, RunProgress};
use telepad_domain::history::Outcome;

use crate::db::{DbDraft, DbEffect, DbId, DbJob, DbMsg, DbSession, RunningLog, job, log_sql};

/// The Export database dialog's fields (a draft).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpForm {
    pub database: String,
    pub schema: String,
    /// Tables left out (every table is ticked at first).
    pub unticked: BTreeSet<String>,
    pub structure: bool,
    pub data: bool,
    pub views: bool,
    pub routines: bool,
    pub triggers: bool,
    pub events: bool,
    pub drop_first: bool,
    pub create_database: bool,
    pub keep_definer: bool,
    /// Typed rows per `INSERT`.
    pub rows_per_insert: String,
    pub compression: Compression,
}

impl DumpForm {
    pub fn new(database: &str, schema: &str) -> Self {
        let d = DumpSpec::default();
        Self {
            database: database.into(),
            schema: schema.into(),
            unticked: BTreeSet::new(),
            structure: d.structure,
            data: d.data,
            views: d.views,
            routines: d.routines,
            triggers: d.triggers,
            events: d.events,
            drop_first: d.drop_first,
            create_database: d.create_database,
            keep_definer: d.keep_definer,
            rows_per_insert: DEFAULT_ROWS_PER_INSERT.to_string(),
            compression: d.compression,
        }
    }

    /// The dump of the ticked `tables`, or why not.
    pub fn spec(&self, tables: Vec<String>) -> Result<DumpSpec, String> {
        let rows: usize = self
            .rows_per_insert
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=10_000).contains(n))
            .ok_or("Rows per INSERT: a number from 1 to 10000")?;
        let tables: Vec<String> = tables
            .into_iter()
            .filter(|t| !self.unticked.contains(t))
            .collect();
        let anything = (!tables.is_empty() && (self.structure || self.data))
            || self.views
            || self.routines
            || self.triggers && !tables.is_empty()
            || self.events;
        if !anything {
            return Err("Nothing to export: tick a table or an object kind".into());
        }
        Ok(DumpSpec {
            database: self.database.clone(),
            schema: self.schema.clone(),
            tables,
            structure: self.structure,
            data: self.data,
            views: self.views,
            routines: self.routines,
            triggers: self.triggers,
            events: self.events,
            drop_first: self.drop_first,
            create_database: self.create_database,
            keep_definer: self.keep_definer,
            rows_per_insert: rows,
            compression: self.compression,
        })
    }
}

/// Base tables of `database` / `schema` the window knows (`None`: not
/// loaded yet).
pub fn dump_tables(s: &DbSession, database: &str, schema: &str) -> Option<Vec<String>> {
    let node = s.databases.iter().find(|n| n.info.name == database)?;
    let sc = node.schemas.as_ref()?.iter().find(|x| x.name == schema)?;
    Some(
        sc.tables
            .as_ref()?
            .iter()
            .filter(|t| t.kind == TableKind::Table)
            .map(|t| t.name.clone())
            .collect(),
    )
}

/// The text of a SQL file, shared without copying (its `Debug` shows only
/// the size).
#[derive(Clone, PartialEq, Eq)]
pub struct SqlText(pub Arc<str>);

impl fmt::Debug for SqlText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SqlText({} bytes)", self.0.len())
    }
}

/// A SQL file read and planned for Run SQL file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlFile {
    /// The file's name, and the name of what was inside (zip entry, file
    /// without `.gz`).
    pub name: String,
    pub inner: String,
    /// `plain`, `gzip`, `zip`.
    pub packing: String,
    /// Size on disk.
    pub stored: u64,
    pub text: SqlText,
    pub plan: Arc<Plan>,
}

/// The Run SQL file dialog: the file, where it goes, and the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFileView {
    pub file: SqlFile,
    pub database: String,
    pub schema: String,
    pub running: bool,
    pub progress: Option<RunProgress>,
    pub done: Option<RunDone>,
}

/// What a zip entry is picked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipFor {
    Import,
    RunFile { database: String, schema: String },
}

/// A zip holds several matching files: the user picks one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipChoice {
    pub purpose: ZipFor,
    pub path: PathBuf,
    pub entries: Vec<String>,
}

/// What keeps the window from starting another file job.
pub fn busy(s: &DbSession) -> Option<&'static str> {
    if s.exporting.is_some() {
        Some("An export is running")
    } else if s.dumping.is_some() {
        Some("A database export is running")
    } else if s.run_file.as_ref().is_some_and(|v| v.running) {
        Some("A SQL file is running")
    } else if s.import.as_ref().is_some_and(|v| v.running) {
        Some("An import is running")
    } else {
        None
    }
}

fn dump_note(d: &DumpDone) -> String {
    let mut parts = vec![format!("{} table(s), {} row(s)", d.tables, d.rows)];
    for (n, what) in [
        (d.views, "view(s)"),
        (d.routines, "routine(s)"),
        (d.triggers, "trigger(s)"),
        (d.events, "event(s)"),
    ] {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    parts.join(", ")
}

fn size_note(raw: u64, stored: u64) -> String {
    if stored < raw {
        format!("{}, {} on disk", human_size(raw), human_size(stored))
    } else {
        human_size(stored)
    }
}

/// Handle the #244 messages (others are left alone).
pub(crate) fn update(
    s: &mut DbSession,
    d: &mut DbDraft,
    fx: &mut Vec<DbEffect>,
    id: DbId,
    msg: DbMsg,
) {
    match msg {
        DbMsg::DumpOpen {
            database, schema, ..
        } => {
            if let Some(b) = busy(s) {
                s.error = Some(format!("{b}: wait for it or cancel it"));
                return;
            }
            if dump_tables(s, &database, &schema).is_none() {
                job(
                    fx,
                    id,
                    DbJob::Tables {
                        database: database.clone(),
                        schema: schema.clone(),
                    },
                );
            }
            d.dump = Some(DumpForm::new(&database, &schema));
        }
        DbMsg::DumpClose(_) => d.dump = None,
        DbMsg::DumpRun(_) => {
            let Some(form) = &d.dump else {
                return;
            };
            if let Some(b) = busy(s) {
                s.error = Some(format!("{b}: wait for it or cancel it"));
                return;
            }
            let Some(tables) = dump_tables(s, &form.database, &form.schema) else {
                s.error = Some("The table list is still loading".into());
                return;
            };
            match form.spec(tables) {
                Ok(spec) => {
                    d.dump = None;
                    s.dumping = Some(DumpProgress {
                        tables: spec.tables.len(),
                        ..Default::default()
                    });
                    fx.push(DbEffect::Export {
                        id,
                        name: spec.file_name(),
                        job: DbJob::Dump {
                            spec,
                            path: PathBuf::new(),
                        },
                    });
                }
                Err(e) => s.error = Some(e),
            }
        }
        DbMsg::DumpProgress { progress, .. } => {
            if s.dumping.is_some() {
                s.dumping = Some(progress);
            }
        }
        DbMsg::Dumped {
            database, result, ..
        } => {
            s.dumping = None;
            let run = |title: String| RunningLog {
                title,
                statements: vec![],
                database: database.clone(),
            };
            match result {
                Ok(done) => {
                    let mut note = format!(
                        "Exported database {database} to {} ({}; {})",
                        done.file,
                        dump_note(&done),
                        size_note(done.raw, done.stored)
                    );
                    if !done.skipped.is_empty() {
                        note.push_str(&format!(
                            " — not readable with this login, left out: {}",
                            done.skipped.join(", ")
                        ));
                    }
                    if !done.notes.is_empty() {
                        note.push_str(&format!(
                            " — these name {database} in their body and keep using it after a restore elsewhere: {}",
                            done.notes.join(", ")
                        ));
                    }
                    let mut r = run(format!("Export database {database} to {}", done.file));
                    r.statements = vec![dump_note(&done)];
                    log_sql(
                        s,
                        d,
                        fx,
                        &r,
                        Outcome::Done,
                        Some(done.rows),
                        String::new(),
                        None,
                    );
                    s.notice = Some(note);
                }
                Err(JobError::NoFile) => {}
                Err(JobError::Cancelled) => {
                    s.notice = Some("Export database cancelled; no file was written".into());
                    let r = run(format!("Export database {database}"));
                    log_sql(s, d, fx, &r, Outcome::Cancelled, None, String::new(), None);
                }
                Err(e) => {
                    s.error = Some(format!("Export database failed: {e}"));
                    let r = run(format!("Export database {database}"));
                    log_sql(s, d, fx, &r, Outcome::Failed, None, e.to_string(), None);
                }
            }
        }
        DbMsg::RunFileOpen {
            database, schema, ..
        } => {
            if s.read_only {
                s.error = Some("Read-only connection: Run SQL file is not allowed".into());
                return;
            }
            if let Some(b) = busy(s) {
                s.error = Some(format!("{b}: wait for it or cancel it"));
                return;
            }
            fx.push(DbEffect::PickRunFile {
                id,
                engine: s.engine(),
                database,
                schema,
                path: None,
                entry: None,
            });
        }
        DbMsg::RunFileLoaded {
            database,
            schema,
            result,
            ..
        } => match result {
            Ok(file) => {
                d.run_typed.clear();
                d.run_opts = RunOpts::default();
                s.run_file = Some(RunFileView {
                    file,
                    database,
                    schema,
                    running: false,
                    progress: None,
                    done: None,
                });
            }
            Err(e) => s.error = Some(format!("Cannot read the file: {e}")),
        },
        DbMsg::RunFileRun(_) => {
            if s.read_only {
                s.error = Some("Read-only connection: Run SQL file is not allowed".into());
                return;
            }
            let Some(v) = s.run_file.as_ref() else {
                return;
            };
            if v.running {
                return;
            }
            if d.run_typed.trim() != v.database {
                s.error = Some(format!(
                    "Type the database name {} to run the file",
                    v.database
                ));
                return;
            }
            let opts = d.run_opts;
            if v.file.plan.to_run(opts.skip_switches) == 0 {
                s.error = Some("Nothing to run".into());
                return;
            }
            let (database, schema) = (v.database.clone(), v.schema.clone());
            let (text, plan) = (v.file.text.clone(), v.file.plan.clone());
            let name = v.file.name.clone();
            if let Some(v) = s.run_file.as_mut() {
                v.running = true;
                v.done = None;
                v.progress = Some(RunProgress {
                    total: plan.to_run(opts.skip_switches),
                    total_bytes: plan.bytes,
                    ..Default::default()
                });
            }
            s.running_log = Some(RunningLog {
                title: format!("Run SQL file {name}"),
                statements: plan
                    .kinds
                    .iter()
                    .map(|(k, n)| format!("{n} × {k}"))
                    .collect(),
                database: database.clone(),
            });
            job(
                fx,
                id,
                DbJob::RunFile {
                    database,
                    schema,
                    text,
                    plan,
                    opts,
                },
            );
        }
        DbMsg::RunFileProgress { progress, .. } => {
            if let Some(v) = s.run_file.as_mut().filter(|v| v.running) {
                v.progress = Some(progress);
            }
        }
        DbMsg::RunFileDone { result, .. } => {
            let Some(v) = s.run_file.as_mut() else {
                return;
            };
            v.running = false;
            let (database, schema) = (v.database.clone(), v.schema.clone());
            let mut run = s.running_log.take().unwrap_or_else(|| RunningLog {
                title: "Run SQL file".into(),
                statements: vec![],
                database: database.clone(),
            });
            match result {
                Ok(done) => {
                    run.title = format!("{}: {}", run.title, done.summary());
                    run.statements.extend(
                        done.failures.iter().take(20).map(|f| {
                            format!("-- failed, line {}: {} — {}", f.line, f.head, f.error)
                        }),
                    );
                    let outcome = if done.rolled_back {
                        Outcome::RolledBack
                    } else if done.cancelled {
                        Outcome::Cancelled
                    } else if done.failed > 0 {
                        Outcome::Failed
                    } else {
                        Outcome::Done
                    };
                    let error = done
                        .failures
                        .first()
                        .map(|f| f.error.clone())
                        .unwrap_or_default();
                    s.notice = Some(format!("Run SQL file: {}", done.summary()));
                    log_sql(
                        s,
                        d,
                        fx,
                        &run,
                        outcome,
                        Some(done.rows),
                        error,
                        Some(done.millis),
                    );
                    if let Some(v) = s.run_file.as_mut() {
                        v.done = Some(done);
                    }
                }
                Err(e) => {
                    s.error = Some(format!("Run SQL file failed: {e}"));
                    log_sql(s, d, fx, &run, Outcome::Failed, None, e, None);
                }
            }
            // New tables, views or databases show in the tree.
            job(fx, id, DbJob::Databases);
            job(fx, id, DbJob::Tables { database, schema });
        }
        DbMsg::RunFileClose(_) => {
            if !s.run_file.as_ref().is_some_and(|v| v.running) {
                s.run_file = None;
                d.run_typed.clear();
            }
        }
        DbMsg::ZipChoose {
            purpose,
            path,
            entries,
            ..
        } => {
            s.zip_choice = Some(ZipChoice {
                purpose,
                path,
                entries,
            });
        }
        DbMsg::ZipPick { entry, .. } => {
            let (Some(c), Some(entry)) = (s.zip_choice.take(), entry) else {
                s.zip_choice = None;
                return;
            };
            match c.purpose {
                ZipFor::Import => {
                    if let Some(t) = &s.data.table {
                        fx.push(DbEffect::PickImport {
                            id,
                            engine: s.engine(),
                            table: t.clone(),
                            path: Some(c.path),
                            entry: Some(entry),
                        });
                    }
                }
                ZipFor::RunFile { database, schema } => fx.push(DbEffect::PickRunFile {
                    id,
                    engine: s.engine(),
                    database,
                    schema,
                    path: Some(c.path),
                    entry: Some(entry),
                }),
            }
        }
        _ => {}
    }
}
