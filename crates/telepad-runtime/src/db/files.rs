//! Exports, imports and SQL files.

use super::*;

impl Runtime {
    /// Dialogs, exports, imports, SQL files.
    pub(crate) fn db_files(&mut self, e: DbEffect) -> Option<Msg> {
        match e {
            DbEffect::Export { id, name, mut job } => {
                let ask = rfd::AsyncFileDialog::new().set_file_name(&name);
                self.pick(Pick::Save, ask, move |rt, picked| {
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
                    rt.run_db(DbEffect::Job { id, job })
                })
            }
            DbEffect::ExportRows {
                id,
                name,
                engine,
                grid,
                spec,
            } => {
                let ask = rfd::AsyncFileDialog::new().set_file_name(&name);
                self.pick(Pick::Save, ask, move |rt, path| {
                    let Some(path) = path else {
                        return Some(Msg::Db(DbMsg::Exported {
                            id,
                            result: Err(JobError::NoFile),
                        }));
                    };
                    rt.background(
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
                })
            }
            DbEffect::PickImport {
                id,
                engine,
                table,
                path,
                entry,
            } => {
                if let Some(picked) = path {
                    self.load_import(id, engine, table, picked, entry);
                    return None;
                }
                let ask = rfd::AsyncFileDialog::new()
                    .add_filter(
                        "Table data",
                        &[
                            "csv", "tsv", "txt", "sql", "gz", "zip", "xlsx", "xlsm", "xls", "ods",
                        ],
                    )
                    .add_filter("All files", &["*"]);
                self.pick(Pick::File, ask, move |rt, path| {
                    rt.load_import(id, engine, table, path?, entry);
                    None
                })
            }
            DbEffect::PickRunFile {
                id,
                engine,
                database,
                schema,
                path,
                entry,
            } => {
                if let Some(picked) = path {
                    self.load_sql_file(id, engine, database, schema, picked, entry);
                    return None;
                }
                let ask = rfd::AsyncFileDialog::new()
                    .add_filter("SQL files", &["sql", "gz", "zip"])
                    .add_filter("All files", &["*"]);
                self.pick(Pick::File, ask, move |rt, path| {
                    rt.load_sql_file(id, engine, database, schema, path?, entry);
                    None
                })
            }
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }

    /// Read the rows of a chosen file (#139) on a thread.
    fn load_import(
        &self,
        id: DbId,
        engine: telepad_core::db::Engine,
        table: telepad_core::db::TableRef,
        picked: std::path::PathBuf,
        entry: Option<String>,
    ) {
        self.background(
            move |e| Msg::Db(DbMsg::ImportLoaded { id, result: Err(e) }),
            move || {
                use telepad_core::db::compress::OpenError;
                let name = picked
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let read =
                    telepad_core::db::io::read_import(&picked, entry.as_deref(), engine, &table);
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
    }

    /// Read a chosen SQL file (#244) on a thread.
    fn load_sql_file(
        &self,
        id: DbId,
        engine: telepad_core::db::Engine,
        database: String,
        schema: String,
        picked: std::path::PathBuf,
        entry: Option<String>,
    ) {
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
    }
}
