//! Database windows: one worker thread per session.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use telepad_app::Msg;
use telepad_app::db::{DbEffect, DbId, DbJob, DbMsg};
use telepad_core::db::JobError;
use telepad_core::db::client::{CancelSlot, Session};
use telepad_core::db::detect;
use telepad_core::history;
use telepad_core::store;

use crate::Runtime;
use crate::history_log::{HistCmd, HistReply};

pub(crate) struct DbWorker {
    pub(crate) jobs: Sender<DbJob>,
    pub(crate) cancel: CancelSlot,
    /// Cancel of a dump / Run SQL file (#244): stop between statements.
    pub(crate) stop: Arc<AtomicBool>,
}

/// Stop whatever statement the connection is running (no-op when idle).
pub(crate) fn cancel(slot: &CancelSlot) {
    if let Ok(guard) = slot.lock()
        && let Some(c) = guard.as_ref()
    {
        let _ = c.cancel();
    }
}

/// Run one database job on the worker thread and report it.
pub(crate) fn db_job(s: &mut Session, id: DbId, job: DbJob) -> DbMsg {
    match job {
        DbJob::Databases => DbMsg::DatabasesLoaded {
            id,
            result: s.databases(),
        },
        DbJob::Schemas { database } => DbMsg::SchemasLoaded {
            id,
            result: s.schemas(&database),
            database,
        },
        DbJob::Tables { database, schema } => DbMsg::TablesLoaded {
            id,
            result: s.tables(&database, &schema),
            database,
            schema,
        },
        DbJob::Info(table) => DbMsg::InfoLoaded {
            id,
            result: s.table_info(&table),
            table,
        },
        DbJob::Page {
            table,
            filter,
            cols,
            sort,
            offset,
            limit,
        } => {
            let result = s.page(&table, &filter, &cols, &sort, offset, limit);
            // "of N" for the pager (#138); a failed count shows "of many".
            let total = result
                .as_ref()
                .ok()
                .and_then(|_| s.count(&table, &filter, &cols).ok());
            DbMsg::PageLoaded {
                id,
                result,
                table,
                offset,
                total,
            }
        }
        DbJob::Run {
            tab,
            database,
            schema,
            statements,
        } => DbMsg::QueryDone {
            id,
            tab,
            results: s.run(&database, &schema, &statements),
        },
        DbJob::Apply {
            database,
            statements,
        } => DbMsg::Posted {
            id,
            result: s.apply(&database, &statements),
        },
        DbJob::Import {
            database,
            statements,
        } => DbMsg::Imported {
            id,
            result: s.import(&database, &statements),
        },
        DbJob::Export { .. } => DbMsg::Exported {
            id,
            result: Err(JobError::Other("export runs on its own path".into())),
        },
        DbJob::Dump { spec, .. } => DbMsg::Dumped {
            id,
            database: spec.database,
            result: Err(JobError::Other("a dump runs on its own path".into())),
        },
        DbJob::RunFile { .. } => DbMsg::RunFileDone {
            id,
            result: Err("a SQL file runs on its own path".into()),
        },
        DbJob::Ddl {
            database,
            statements,
            after,
        } => DbMsg::DdlDone {
            id,
            result: s.ddl(&database, &statements),
            after,
        },
        DbJob::ReadOnly(on) => DbMsg::ReadOnlySet {
            id,
            on,
            result: s.set_read_only(on),
        },
    }
}

/// The answer to a job when the connection is gone.
pub(crate) fn db_failed(id: DbId, job: DbJob) -> DbMsg {
    const GONE: &str = "Not connected — click Reconnect";
    match job {
        DbJob::Databases => DbMsg::DatabasesLoaded {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Schemas { database } => DbMsg::SchemasLoaded {
            id,
            database,
            result: Err(GONE.into()),
        },
        DbJob::Tables { database, schema } => DbMsg::TablesLoaded {
            id,
            database,
            schema,
            result: Err(GONE.into()),
        },
        DbJob::Info(table) => DbMsg::InfoLoaded {
            id,
            table,
            result: Err(GONE.into()),
        },
        DbJob::Page { table, offset, .. } => DbMsg::PageLoaded {
            id,
            table,
            offset,
            result: Err(GONE.into()),
            total: None,
        },
        DbJob::Run { tab, .. } => DbMsg::QueryDone {
            id,
            tab,
            results: vec![telepad_core::db::ResultSet {
                error: Some(GONE.into()),
                ..Default::default()
            }],
        },
        DbJob::Apply { .. } => DbMsg::Posted {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Import { .. } => DbMsg::Imported {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Export { .. } => DbMsg::Exported {
            id,
            result: Err(JobError::Other(GONE.into())),
        },
        DbJob::Dump { spec, .. } => DbMsg::Dumped {
            id,
            database: spec.database,
            result: Err(JobError::Other(GONE.into())),
        },
        DbJob::RunFile { .. } => DbMsg::RunFileDone {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Ddl { after, .. } => DbMsg::DdlDone {
            id,
            result: Err(GONE.into()),
            after,
        },
        DbJob::ReadOnly(on) => DbMsg::ReadOnlySet {
            id,
            on,
            result: Err(GONE.into()),
        },
    }
}

/// Export a table page by page into its file (#139), reporting the rows
/// written; a cancelled query (Cancel) stops it and removes the part file.
pub(crate) fn export_job(s: &mut Session, id: DbId, job: DbJob, send: &dyn Fn(Msg)) -> DbMsg {
    use telepad_core::db::io::Exporter;
    let DbJob::Export {
        table,
        filter,
        cols,
        sort,
        page,
        spec,
        path,
    } = job
    else {
        return DbMsg::Exported {
            id,
            result: Err(JobError::Other("not an export".into())),
        };
    };
    const BATCH: u64 = 1000;
    let engine = s.engine();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let result = (|| {
        let (mut offset, end) = match page {
            Some((o, l)) => (o, Some(o + l)),
            None => (0, None),
        };
        let mut ex: Option<Exporter> = None;
        loop {
            let limit = end.map_or(BATCH, |e| BATCH.min(e.saturating_sub(offset)));
            if limit == 0 {
                break;
            }
            let g = match s.page(&table, &filter, &cols, &sort, offset, limit) {
                Ok(g) => g,
                Err(e) => {
                    if let Some(x) = ex.take() {
                        x.abort();
                    }
                    return Err(e);
                }
            };
            if ex.is_none() {
                ex = Some(Exporter::create(
                    &path,
                    engine,
                    &table,
                    &g.columns,
                    spec.clone(),
                )?);
            }
            let Some(x) = ex.as_mut() else { break };
            if let Err(e) = x.rows(&g.rows, &g.columns) {
                if let Some(x) = ex.take() {
                    x.abort();
                }
                return Err(e);
            }
            send(Msg::Db(DbMsg::ExportProgress { id, rows: x.rows }));
            if (g.rows.len() as u64) < limit {
                break;
            }
            offset += limit;
        }
        match ex {
            Some(x) => x.finish(),
            None => Ok(telepad_core::db::io::ExportDone {
                file: name.clone(),
                ..Default::default()
            }),
        }
    })();
    DbMsg::Exported {
        id,
        result: result.map_err(JobError::Other),
    }
}

/// Whole-database dump (#244), its progress sent at most every 150 ms.
pub(crate) fn dump_job(
    s: &mut Session,
    id: DbId,
    spec: telepad_core::db::dump::DumpSpec,
    path: std::path::PathBuf,
    stop: &AtomicBool,
    send: &dyn Fn(Msg),
) -> DbMsg {
    let mut last = Instant::now();
    let result = telepad_core::db::dump::run(
        s,
        &spec,
        &path,
        &mut |p| {
            if last.elapsed() >= Duration::from_millis(150) {
                last = Instant::now();
                send(Msg::Db(DbMsg::DumpProgress {
                    id,
                    progress: p.clone(),
                }));
            }
        },
        stop,
    );
    DbMsg::Dumped {
        id,
        database: spec.database,
        result,
    }
}

/// Read and plan a SQL file for Run SQL file (#244); nothing runs.
pub(crate) fn read_sql_file(
    id: DbId,
    engine: telepad_core::db::Engine,
    database: String,
    schema: String,
    path: std::path::PathBuf,
    entry: Option<String>,
) -> DbMsg {
    use telepad_app::db_dump::{SqlFile, SqlText, ZipFor};
    use telepad_core::db::compress::{self, OpenError};
    use telepad_core::db::restore;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = compress::read(&path, entry.as_deref(), &[".sql"], restore::MAX_FILE_BYTES);
    let result = match read {
        Err(OpenError::Choose(entries)) => {
            return DbMsg::ZipChoose {
                id,
                purpose: ZipFor::RunFile { database, schema },
                path,
                entries,
            };
        }
        Err(e) => Err(e.to_string()),
        Ok(o) => compress::text(o.bytes).map(|text| {
            let plan = restore::plan(engine, &text);
            SqlFile {
                name,
                inner: o.inner,
                packing: o.packing.map(|p| p.title()).unwrap_or("plain").into(),
                stored: o.stored,
                text: SqlText(Arc::from(text)),
                plan: Arc::new(plan),
            }
        }),
    };
    DbMsg::RunFileLoaded {
        id,
        database,
        schema,
        result,
    }
}

/// Read and parse an import file; errors keep the path for the message.
pub(crate) fn read_import(path: std::path::PathBuf) -> Msg {
    let parsed = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| store::parse_import(&t).map_err(|e| e.to_string()));
    Msg::ImportOpened(match parsed {
        Ok(inv) => Ok((path, inv)),
        Err(e) => Err((path, e)),
    })
}

impl Runtime {
    pub(crate) fn run_db(&mut self, e: DbEffect) -> Option<Msg> {
        match e {
            DbEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            DbEffect::LoadLog { id, key } => {
                self.history_load(history::Scope::Db(key), HistReply::Db(id))
            }
            DbEffect::ClearLog { key } => {
                self.history_send(HistCmd::Clear(history::Scope::Db(key)))
            }
            DbEffect::ExportLog(entries) => Self::history_export(&entries, "telepad-sql-log.csv"),
            DbEffect::LoadProfile { id, target, host } => {
                let key = target.key();
                let profile = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.db_profile(&key).ok().flatten());
                let want = profile.as_ref().is_some_and(|p| p.save_password);
                let v = self.vault.clone();
                self.background(
                    move |e| {
                        Msg::Db(DbMsg::Loaded {
                            id,
                            profile: None,
                            store: Err(e),
                            saved_password: false,
                        })
                    },
                    move || {
                        let store = v.available();
                        let saved_password =
                            want && store.is_ok() && matches!(v.db_load(&key), Ok(Some(_)));
                        Msg::Db(DbMsg::Loaded {
                            id,
                            profile,
                            store,
                            saved_password,
                        })
                    },
                );
                if !target.container_id.is_empty()
                    && !host.is_local()
                    && let Some(s) = self.ssh.clone()
                {
                    self.background(
                        move |_| Msg::Db(DbMsg::EnvUser { id, user: None }),
                        move || {
                            Msg::Db(DbMsg::EnvUser {
                                id,
                                user: detect::fetch_env_user(&s, &host, &target.container_id),
                            })
                        },
                    );
                }
                None
            }
            DbEffect::Connect {
                id,
                target,
                host,
                mut login,
                use_saved_password,
                profile,
            } => {
                let ssh = self.ssh.clone()?;
                let (jobs, inbox) = mpsc::channel::<DbJob>();
                let slot: CancelSlot = Arc::new(Mutex::new(None));
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = self.db.insert(
                    id,
                    DbWorker {
                        jobs,
                        cancel: slot.clone(),
                        stop: stop.clone(),
                    },
                ) {
                    old.stop.store(true, Ordering::Relaxed);
                    cancel(&old.cancel);
                }
                let (tx, win, v) = (self.tx.clone(), self.win.clone(), self.vault.clone());
                self.spawn(
                    move |e| Msg::Db(DbMsg::Connected { id, result: Err(e) }),
                    move || {
                        let send = |m: Msg| {
                            let _ = tx.send(m);
                            win.repaint();
                        };
                        if use_saved_password {
                            match v.db_load(&profile.key) {
                                Ok(Some(p)) => login.password = p,
                                Ok(None) => {}
                                Err(e) => {
                                    send(Msg::Db(DbMsg::Connected {
                                        id,
                                        result: Err(format!("Cannot read the saved password: {e}")),
                                    }));
                                    return;
                                }
                            }
                        }
                        let password = login.password.clone();
                        let (session, info) = match Session::connect(
                            &ssh,
                            &host,
                            &target,
                            login,
                            profile.read_only,
                        ) {
                            Ok(v) => v,
                            Err(e) => {
                                send(Msg::Db(DbMsg::Connected { id, result: Err(e) }));
                                return;
                            }
                        };
                        if profile.save_password {
                            if !password.is_empty()
                                && let Err(e) = v.db_save(&profile.key, &password)
                            {
                                send(Msg::Notice(format!("Password not saved: {e}")));
                            }
                        } else {
                            let _ = v.db_forget(&profile.key);
                        }
                        send(Msg::Db(DbMsg::Connected {
                            id,
                            result: Ok(info),
                        }));
                        let mut session = session.with_cancel_slot(slot);
                        for job in inbox {
                            stop.store(false, Ordering::Relaxed);
                            // Exports, dumps and SQL files report their progress (#139, #244).
                            let msg = match job {
                                DbJob::Export { .. } => export_job(&mut session, id, job, &send),
                                DbJob::Dump { spec, path } => {
                                    dump_job(&mut session, id, spec, path, &stop, &send)
                                }
                                DbJob::RunFile {
                                    database,
                                    schema,
                                    text,
                                    plan,
                                    opts,
                                } => {
                                    let mut last = Instant::now();
                                    let result = telepad_core::db::restore::run(
                                        &mut session,
                                        (&database, &schema),
                                        &text.0,
                                        &plan,
                                        opts,
                                        &mut |p| {
                                            if last.elapsed() >= Duration::from_millis(150) {
                                                last = Instant::now();
                                                send(Msg::Db(DbMsg::RunFileProgress {
                                                    id,
                                                    progress: *p,
                                                }));
                                            }
                                        },
                                        &stop,
                                    );
                                    DbMsg::RunFileDone { id, result }
                                }
                                job => db_job(&mut session, id, job),
                            };
                            send(Msg::Db(msg));
                        }
                    },
                );
                None
            }
            DbEffect::Export { id, name, mut job } => {
                let picked = rfd::FileDialog::new().set_file_name(&name).save_file();
                let Some(p) = picked else {
                    let cancelled = JobError::NoFile;
                    return Some(Msg::Db(match job {
                        DbJob::Dump { spec, .. } => DbMsg::Dumped {
                            id,
                            database: spec.database,
                            result: Err(cancelled),
                        },
                        _ => DbMsg::Exported {
                            id,
                            result: Err(JobError::NoFile),
                        },
                    }));
                };
                match &mut job {
                    DbJob::Export { path, .. } | DbJob::Dump { path, .. } => *path = p,
                    _ => {}
                }
                self.run_db(DbEffect::Job { id, job })
            }
            DbEffect::ExportRows {
                id,
                name,
                engine,
                grid,
                spec,
            } => {
                let Some(path) = rfd::FileDialog::new().set_file_name(&name).save_file() else {
                    return Some(Msg::Db(DbMsg::Exported {
                        id,
                        result: Err(JobError::NoFile),
                    }));
                };
                self.background(
                    move |e| {
                        Msg::Db(DbMsg::Exported {
                            id,
                            result: Err(JobError::Other(e)),
                        })
                    },
                    move || {
                        use telepad_core::db::{TableRef, io::Exporter};
                        let t = TableRef {
                            table: "query".into(),
                            ..Default::default()
                        };
                        let result = Exporter::create(&path, engine, &t, &grid.columns, spec)
                            .and_then(|mut x| match x.rows(&grid.rows, &grid.columns) {
                                Ok(()) => x.finish(),
                                Err(e) => {
                                    x.abort();
                                    Err(e)
                                }
                            });
                        Msg::Db(DbMsg::Exported {
                            id,
                            result: result.map_err(JobError::Other),
                        })
                    },
                );
                None
            }
            DbEffect::PickImport {
                id,
                engine,
                table,
                path,
                entry,
            } => {
                let picked = match path {
                    Some(p) => p,
                    None => rfd::FileDialog::new()
                        .add_filter(
                            "Table data",
                            &[
                                "csv", "tsv", "txt", "sql", "gz", "zip", "xlsx", "xlsm", "xls",
                                "ods",
                            ],
                        )
                        .add_filter("All files", &["*"])
                        .pick_file()?,
                };
                self.background(
                    move |e| Msg::Db(DbMsg::ImportLoaded { id, result: Err(e) }),
                    move || {
                        use telepad_core::db::compress::OpenError;
                        let name = picked
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let read = telepad_core::db::io::read_import(
                            &picked,
                            entry.as_deref(),
                            engine,
                            &table,
                        );
                        Msg::Db(match read {
                            Err(OpenError::Choose(entries)) => DbMsg::ZipChoose {
                                id,
                                purpose: telepad_app::db_dump::ZipFor::Import,
                                path: picked,
                                entries,
                            },
                            Err(e) => DbMsg::ImportLoaded {
                                id,
                                result: Err(e.to_string()),
                            },
                            Ok(f) => {
                                let name = match &entry {
                                    Some(e) => format!("{name} › {e}"),
                                    None => name,
                                };
                                DbMsg::ImportLoaded {
                                    id,
                                    result: Ok((name, f)),
                                }
                            }
                        })
                    },
                );
                None
            }
            DbEffect::PickRunFile {
                id,
                engine,
                database,
                schema,
                path,
                entry,
            } => {
                let picked = match path {
                    Some(p) => p,
                    None => rfd::FileDialog::new()
                        .add_filter("SQL files", &["sql", "gz", "zip"])
                        .add_filter("All files", &["*"])
                        .pick_file()?,
                };
                let (db2, schema2) = (database.clone(), schema.clone());
                self.background(
                    move |e| {
                        Msg::Db(DbMsg::RunFileLoaded {
                            id,
                            database: db2,
                            schema: schema2,
                            result: Err(e),
                        })
                    },
                    move || Msg::Db(read_sql_file(id, engine, database, schema, picked, entry)),
                );
                None
            }
            DbEffect::Job { id, job } => match self.db.get(&id) {
                Some(w) => match w.jobs.send(job) {
                    Ok(()) => None,
                    Err(mpsc::SendError(job)) => Some(Msg::Db(db_failed(id, job))),
                },
                None => Some(Msg::Db(db_failed(id, job))),
            },
            DbEffect::LoadHidden { id, key, table } => {
                let hidden = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.db_hidden(&key).ok().flatten())
                    .map(|v| {
                        v.split('\n')
                            .map(str::trim)
                            .filter(|c| !c.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Msg::Db(DbMsg::HiddenLoaded { id, table, hidden }))
            }
            DbEffect::SaveHidden { key, hidden } => {
                let v = hidden.into_iter().collect::<Vec<_>>().join("\n");
                self.with_store(|s| s.set_db_hidden(&key, &v))
                    .err()
                    .map(Msg::Notice)
            }
            DbEffect::Cancel(id) => {
                if let Some(w) = self.db.get(&id) {
                    w.stop.store(true, Ordering::Relaxed);
                    let slot = w.cancel.clone();
                    thread::spawn(move || cancel(&slot));
                }
                None
            }
            DbEffect::Close(id) => {
                if let Some(w) = self.db.remove(&id) {
                    w.stop.store(true, Ordering::Relaxed);
                    let slot = w.cancel;
                    thread::spawn(move || cancel(&slot));
                }
                None
            }
            DbEffect::SaveProfile(p) => self
                .with_store(|s| s.save_db_profile(&p))
                .err()
                .map(|e| Msg::Notice(format!("Cannot save the database connection: {e}"))),
            DbEffect::Forget { id, key } => {
                let removed = self.with_store(|s| s.delete_db_profile(&key));
                let v = self.vault.clone();
                self.background(
                    move |e| Msg::Db(DbMsg::Forgotten { id, result: Err(e) }),
                    move || {
                        let result = removed.and_then(|()| match v.available() {
                            Ok(()) => v.db_forget(&key),
                            Err(_) => Ok(()),
                        });
                        Msg::Db(DbMsg::Forgotten { id, result })
                    },
                );
                None
            }
        }
    }
}
