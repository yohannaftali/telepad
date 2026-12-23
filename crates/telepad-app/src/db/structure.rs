//! Table structure: create, change, rename, drop.

use super::*;

/// Structure editor, new / rename / drop.
pub(super) fn structure(
    s: &mut DbSession,
    d: &mut DbDraft,
    reopen: &mut Option<(TableRef, DbTab)>,
    fx: &mut Vec<DbEffect>,
    msg: DbMsg,
) {
    let id = s.id;
    let engine = s.engine();
    match msg {
        DbMsg::StructureEdit(_) => {
            if let Some(info) = &s.info {
                d.structure = Some(TableEdit::from_info(info));
                d.new_table = None;
                s.tab = DbTab::Table;
            }
        }
        DbMsg::StructureDiscard(_) => {
            d.structure = None;
            s.error = None;
        }
        DbMsg::StructureSave(_) => {
            if let (Some(info), Some(edit)) = (s.info.clone(), d.structure.clone()) {
                let t = info.table.clone();
                ask_ddl(
                    s,
                    "Save table structure",
                    &t.database.clone(),
                    ddl::alter(engine, &info, &edit),
                    None,
                    AfterDdl::ReloadTable(t),
                );
            }
        }
        DbMsg::NewTable {
            database, schema, ..
        } => {
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes in the Data tab first".into());
                return;
            }
            d.structure = None;
            d.new_table = Some(NewTable {
                database,
                schema,
                name: String::new(),
                edit: TableEdit::new_table(engine),
            });
            s.tab = DbTab::Table;
        }
        DbMsg::NewTableCancel(_) => d.new_table = None,
        DbMsg::NewTableSave(_) => {
            if let Some(nt) = d.new_table.clone() {
                let t = TableRef {
                    database: nt.database.clone(),
                    schema: nt.schema.clone(),
                    table: nt.name.trim().to_string(),
                };
                ask_ddl(
                    s,
                    "Create table",
                    &nt.database,
                    ddl::create(engine, &t, &nt.edit),
                    None,
                    AfterDdl::OpenTable(t),
                );
            }
        }
        DbMsg::RenameTable(_) => {
            if let Some(t) = &s.data.table {
                d.rename = Some(t.table.clone());
            }
        }
        DbMsg::RenameCancel(_) => d.rename = None,
        DbMsg::RenameSave(_) => {
            if let (Some(t), Some(name)) = (s.data.table.clone(), d.rename.clone()) {
                let to = TableRef {
                    table: name.trim().to_string(),
                    ..t.clone()
                };
                ask_ddl(
                    s,
                    "Rename table",
                    &t.database,
                    ddl::rename(engine, &t, &name).map(|q| vec![q]),
                    None,
                    AfterDdl::OpenTable(to),
                );
            }
        }
        DbMsg::TruncateTable { table, .. } => {
            ask_ddl(
                s,
                "Empty table (TRUNCATE)",
                &table.database.clone(),
                Ok(vec![ddl::truncate(engine, &table)]),
                Some(table.table.clone()),
                AfterDdl::ReloadTable(table),
            );
            d.typed.clear();
        }
        DbMsg::DropTable { table, .. } => {
            let (kind, what) = s
                .summary(&table)
                .map(|x| (x.kind, x.engine.clone()))
                .unwrap_or_default();
            ask_ddl(
                s,
                if kind == TableKind::View {
                    "Drop view"
                } else {
                    "Drop table"
                },
                &table.database.clone(),
                Ok(vec![ddl::drop(engine, &table, kind, &what)]),
                Some(table.table.clone()),
                AfterDdl::ReloadTables {
                    database: table.database.clone(),
                    schema: table.schema.clone(),
                },
            );
            d.typed.clear();
        }
        DbMsg::DdlDone { result, after, .. } => {
            s.ddl_running = false;
            if let Some(run) = s.running_log.take() {
                let (outcome, error) = match &result {
                    Ok(()) => (Outcome::Done, String::new()),
                    Err(e) => (Outcome::Failed, e.clone()),
                };
                log_sql(s, d, fx, &run, outcome, None, error, None);
            }
            match result {
                Ok(()) => {
                    s.error = None;
                    s.notice = Some("Done".into());
                    d.structure = None;
                    d.new_table = None;
                    d.rename = None;
                    match after {
                        AfterDdl::ReloadTable(t) => {
                            job(
                                fx,
                                id,
                                DbJob::Tables {
                                    database: t.database.clone(),
                                    schema: t.schema.clone(),
                                },
                            );
                            if s.data.table.as_ref() == Some(&t) {
                                s.info = None;
                                job(fx, id, DbJob::Info(t));
                                s.data.edits = Edits::default();
                                reload_page(s, fx);
                            }
                        }
                        AfterDdl::OpenTable(t) => {
                            job(
                                fx,
                                id,
                                DbJob::Tables {
                                    database: t.database.clone(),
                                    schema: t.schema.clone(),
                                },
                            );
                            s.data.table = None;
                            s.data.edits = Edits::default();
                            *reopen = Some((t, s.tab));
                        }
                        AfterDdl::ReloadTables { database, schema } => {
                            let open_gone = s
                                .data
                                .table
                                .as_ref()
                                .is_some_and(|t| t.database == database && t.schema == schema);
                            if open_gone {
                                s.data = DataView {
                                    limit: s.data.limit,
                                    ..Default::default()
                                };
                                s.info = None;
                                s.tab = DbTab::Database;
                            }
                            job(fx, id, DbJob::Tables { database, schema });
                        }
                    }
                }
                Err(e) => s.error = Some(e),
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
