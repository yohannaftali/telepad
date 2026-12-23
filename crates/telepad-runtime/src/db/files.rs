//! Exports, imports and SQL files.

use super::*;

impl Runtime {
    /// Dialogs, exports, imports, SQL files.
    pub(crate) fn db_files(&mut self, e: DbEffect) -> Option<Msg> {
        match e {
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
