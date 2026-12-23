//! Export and import of table data.

use super::*;

/// Export and import.
pub(super) fn io(s: &mut DbSession, d: &mut DbDraft, fx: &mut Vec<DbEffect>, msg: DbMsg) {
    let id = s.id;
    match msg {
        DbMsg::ExportOpen(_) => d.export = Some(ExportForm::default()),
        DbMsg::ExportClose(_) => d.export = None,
        DbMsg::ExportRun(_) => {
            let (Some(form), Some(t), Some(g)) = (d.export.take(), &s.data.table, &s.data.grid)
            else {
                return;
            };
            if s.exporting.is_some() {
                return;
            }
            use telepad_domain::db::io::{ExportSpec, Format, Scope};
            let columns: Vec<String> = g
                .columns
                .iter()
                .filter(|c| form.all_columns || !s.data.hidden.contains(*c))
                .cloned()
                .collect();
            let create = (form.format == Format::Sql && form.create)
                .then(|| s.info.as_ref().map(|i| i.create_sql.clone()))
                .flatten();
            let (filter, cols) = match form.scope {
                Scope::Table => (String::new(), Vec::new()),
                _ => (s.data.filter.clone(), s.data.cols.clone()),
            };
            let page = (form.scope == Scope::Page).then_some((s.data.offset, s.data.limit));
            let spec = ExportSpec {
                format: form.format,
                scope: form.scope,
                semicolon: form.semicolon,
                create,
                columns,
                compression: form.compression,
            };
            s.exporting = Some(0);
            fx.push(DbEffect::Export {
                id,
                name: spec.file_name(&t.table),
                job: DbJob::Export {
                    table: t.clone(),
                    filter,
                    cols,
                    sort: s.data.sort.clone(),
                    page,
                    spec,
                    path: Default::default(),
                },
            });
        }
        DbMsg::ExportResult {
            format,
            compression,
            ..
        } => {
            let grid = s
                .queries
                .get(s.query_tab)
                .and_then(|q| q.results.get(q.shown))
                .and_then(|r| r.grid.clone());
            let Some(grid) = grid else {
                return;
            };
            if s.exporting.is_some() {
                return;
            }
            s.exporting = Some(0);
            let spec = telepad_domain::db::io::ExportSpec {
                format,
                columns: grid.columns.clone(),
                compression,
                ..Default::default()
            };
            fx.push(DbEffect::ExportRows {
                id,
                name: spec.file_name("query"),
                engine: s.target.engine,
                spec,
                grid,
            });
        }
        DbMsg::ExportProgress { rows, .. } => {
            if s.exporting.is_some() {
                s.exporting = Some(rows);
            }
        }
        DbMsg::Exported { result, .. } => {
            s.exporting = None;
            let run = RunningLog {
                title: "Export".into(),
                statements: vec![],
                database: s
                    .data
                    .table
                    .as_ref()
                    .map(|t| t.database.clone())
                    .unwrap_or_default(),
            };
            match result {
                Ok(done) => {
                    let (rows, cut, file) = (done.rows, done.cut, done.file);
                    let mut note = if cut > 0 {
                        format!(" ({cut} long value(s) are cut to 64 KiB, as in the grid)")
                    } else {
                        String::new()
                    };
                    if done.stored < done.raw {
                        note.push_str(&format!(
                            " — {}, {} on disk",
                            telepad_domain::db::human_size(done.raw),
                            telepad_domain::db::human_size(done.stored)
                        ));
                    }
                    s.notice = Some(format!("Exported {rows} row(s) to {file}{note}"));
                    let run = RunningLog {
                        title: format!("Export {rows} row(s) to {file}"),
                        ..run
                    };
                    log_sql(
                        s,
                        d,
                        fx,
                        &run,
                        Outcome::Done,
                        Some(rows),
                        String::new(),
                        None,
                    );
                }
                Err(telepad_domain::db::JobError::NoFile) => {}
                Err(e) => {
                    s.error = Some(format!("Export failed: {e}"));
                    log_sql(s, d, fx, &run, Outcome::Failed, None, e.to_string(), None);
                }
            }
        }
        DbMsg::ImportOpen(_) => {
            let Some(t) = &s.data.table else {
                return;
            };
            if s.read_only {
                s.error = Some("Read-only connection: import is not allowed".into());
                return;
            }
            fx.push(DbEffect::PickImport {
                id,
                engine: s.target.engine,
                table: t.clone(),
                path: None,
                entry: None,
            });
        }
        DbMsg::ImportLoaded { result, .. } => match result {
            Ok((name, file)) => {
                let cols = s
                    .info
                    .as_ref()
                    .map(|i| i.columns.clone())
                    .unwrap_or_default();
                d.import_map = telepad_domain::db::io::auto_map(&file.headers, &cols);
                s.import = Some(ImportView {
                    name,
                    file,
                    running: false,
                });
            }
            Err(e) => s.error = Some(format!("Cannot read the file: {e}")),
        },
        DbMsg::ImportClose(_) => {
            if !s.import.as_ref().is_some_and(|v| v.running) {
                s.import = None;
            }
        }
        DbMsg::ImportRun(_) => {
            if s.read_only {
                s.error = Some("Read-only connection: import is not allowed".into());
                return;
            }
            let (Some(v), Some(t), Some(info)) = (s.import.as_mut(), &s.data.table, &s.info) else {
                return;
            };
            if v.running {
                return;
            }
            let statements = import_statements(s.target.engine, t, info, v, &d.import_map);
            if statements.is_empty() {
                s.error = Some("Nothing to import: map at least one column".into());
                return;
            }
            v.running = true;
            s.running_log = Some(RunningLog {
                title: format!("Import {} row(s) from {}", statements.len(), v.name),
                statements: statements
                    .iter()
                    .take(20)
                    .map(|st| st.display(s.target.engine))
                    .collect(),
                database: t.database.clone(),
            });
            let database = t.database.clone();
            job(
                fx,
                id,
                DbJob::Import {
                    database,
                    statements,
                },
            );
        }
        DbMsg::Imported { result, .. } => {
            if let Some(v) = s.import.as_mut() {
                v.running = false;
            }
            if let Some(run) = s.running_log.take() {
                let (outcome, rows, error) = match &result {
                    Ok(n) => (Outcome::Done, Some(*n), String::new()),
                    Err(e) => (Outcome::RolledBack, None, e.clone()),
                };
                log_sql(s, d, fx, &run, outcome, rows, error, None);
            }
            match result {
                Ok(n) => {
                    s.import = None;
                    s.notice = Some(format!("Imported {n} row(s)"));
                    reload_page(s, fx);
                }
                Err(e) => s.error = Some(e),
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
