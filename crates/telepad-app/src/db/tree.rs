//! Databases, schemas, tables and table details.

use super::*;

/// Databases, schemas, tables, tabs.
pub(super) fn tree(s: &mut DbSession, d: &mut DbDraft, fx: &mut Vec<DbEffect>, msg: DbMsg) {
    let id = s.id;
    let engine = s.engine();
    match msg {
        DbMsg::Refresh(_) => {
            job(fx, id, DbJob::Databases);
            if let Some((db, schema)) = s.current.clone() {
                if engine.has_schemas() {
                    job(
                        fx,
                        id,
                        DbJob::Schemas {
                            database: db.clone(),
                        },
                    );
                }
                job(
                    fx,
                    id,
                    DbJob::Tables {
                        database: db,
                        schema,
                    },
                );
            }
        }
        DbMsg::DatabasesLoaded { result, .. } => match result {
            Ok(list) => {
                let old = std::mem::take(&mut s.databases);
                s.databases = list
                    .into_iter()
                    .map(|info| {
                        let prev = old.iter().find(|n| n.info.name == info.name);
                        DbNode {
                            schemas: prev.and_then(|p| p.schemas.clone()),
                            loading: false,
                            info,
                        }
                    })
                    .collect();
            }
            Err(e) => s.error = Some(e),
        },
        DbMsg::SelectDatabase { database, .. } => select_database(s, &database, fx),
        DbMsg::SchemasLoaded {
            database, result, ..
        } => {
            let first = match (&result, s.node_mut(&database)) {
                (Ok(list), Some(node)) => {
                    let old = node.schemas.take().unwrap_or_default();
                    node.schemas = Some(
                        list.iter()
                            .map(|name| {
                                old.iter().find(|o| &o.name == name).cloned().unwrap_or(
                                    SchemaNode {
                                        name: name.clone(),
                                        ..Default::default()
                                    },
                                )
                            })
                            .collect(),
                    );
                    node.loading = false;
                    list.first().cloned()
                }
                _ => None,
            };
            if let Err(e) = result {
                s.error = Some(e);
            }
            let wanted = s
                .restore
                .take()
                .map(|(_, schema)| schema)
                .filter(|w| !w.is_empty() && s.schema_mut(&database, w).is_some());
            if let (Some(first), Some((db, schema))) = (wanted.or(first), s.current.clone())
                && db == database
                && schema.is_empty()
            {
                select_schema(s, &database, &first, fx);
            }
        }
        DbMsg::SelectSchema {
            database, schema, ..
        } => select_schema(s, &database, &schema, fx),
        DbMsg::TablesLoaded {
            database,
            schema,
            result,
            ..
        } => match result {
            Ok(tables) => {
                if let Some(node) = s.node_mut(&database) {
                    node.loading = false;
                    let schemas = node.schemas.get_or_insert_with(Vec::new);
                    match schemas.iter_mut().find(|x| x.name == schema) {
                        Some(x) => {
                            x.tables = Some(tables);
                            x.loading = false;
                        }
                        None => schemas.push(SchemaNode {
                            name: schema,
                            tables: Some(tables),
                            loading: false,
                        }),
                    }
                }
            }
            Err(e) => {
                if let Some(x) = s.schema_mut(&database, &schema) {
                    x.loading = false;
                }
                if let Some(node) = s.node_mut(&database) {
                    node.loading = false;
                }
                s.error = Some(e);
            }
        },
        DbMsg::SelectTable { table, .. } => {
            if s.data.table.as_ref() == Some(&table) {
                if matches!(s.tab, DbTab::Host | DbTab::Database) {
                    s.tab = DbTab::Data;
                }
                return;
            }
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes in the Data tab first".into());
                return;
            }
            s.current = Some((table.database.clone(), table.schema.clone()));
            s.data = DataView {
                table: Some(table.clone()),
                limit: s.data.limit,
                ..Default::default()
            };
            s.info = None;
            d.data_filter.clear();
            d.col_filters.clear();
            d.pager = pager_of(&s.data, &d.pager);
            fx.push(DbEffect::LoadHidden {
                id,
                key: hidden_key(&s.target, &table),
                table: table.clone(),
            });
            d.cell = None;
            d.selected_row = None;
            d.structure = None;
            d.rename = None;
            if matches!(s.tab, DbTab::Host | DbTab::Database | DbTab::Query) {
                s.tab = DbTab::Data;
            }
            job(fx, id, DbJob::Info(table));
            reload_page(s, fx);
        }
        DbMsg::InfoLoaded { table, result, .. } => {
            if s.data.table.as_ref() == Some(&table) {
                match result {
                    Ok(info) => s.info = Some(info),
                    Err(e) => s.error = Some(e),
                }
            }
        }
        DbMsg::Tab(_, tab) => s.tab = tab,
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
