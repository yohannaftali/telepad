//! Run SQL file: choose, plan, run.

use super::*;

/// Run SQL file, and files in a zip.
pub(super) fn run_file(
    s: &mut DbSession,
    d: &mut DbDraft,
    fx: &mut Vec<DbEffect>,
    id: DbId,
    msg: DbMsg,
) {
    match msg {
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
