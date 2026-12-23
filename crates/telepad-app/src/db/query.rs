//! Queries and the SQL confirmation.

use super::*;

/// Queries, Cancel, the SQL confirmation.
pub(super) fn query(s: &mut DbSession, d: &mut DbDraft, fx: &mut Vec<DbEffect>, msg: DbMsg) {
    let id = s.id;
    let engine = s.engine();
    match msg {
        DbMsg::QueryNew(_) => {
            s.queries.push(QueryView::default());
            d.queries.push(String::new());
            s.query_tab = s.queries.len() - 1;
        }
        DbMsg::QueryClose { tab, .. } => {
            if s.queries.len() > 1 && tab < s.queries.len() && !s.queries[tab].running {
                s.queries.remove(tab);
                if tab < d.queries.len() {
                    d.queries.remove(tab);
                }
                s.query_tab = s.query_tab.min(s.queries.len() - 1);
            }
        }
        DbMsg::QuerySelect { tab, .. } => {
            if tab < s.queries.len() {
                s.query_tab = tab;
            }
        }
        DbMsg::QueryResultTab { shown, .. } => {
            if let Some(q) = s.queries.get_mut(s.query_tab) {
                q.shown = shown;
            }
        }
        DbMsg::QueryRun { text, .. } => {
            let statements = sql::split_statements(engine, &text)
                .into_iter()
                .map(|r| text[r].to_string())
                .collect();
            query_run(s, engine, fx, statements);
        }
        // The statement at the cursor (#243): already one statement (a
        // routine body keeps its inner `;`), so it is not split again.
        DbMsg::QueryRunOne { text, .. } => {
            let text = text.trim().trim_end_matches(';').trim_end().to_string();
            let statements = if text.is_empty() { vec![] } else { vec![text] };
            query_run(s, engine, fx, statements);
        }
        DbMsg::QueryDone { tab, results, .. } => {
            let (db, schema) = s.current.clone().unwrap_or_default();
            for r in &results {
                if !d.log_select && sql::is_read_only(engine, &r.statement) {
                    continue;
                }
                let run = RunningLog {
                    title: sql_title(&r.statement),
                    statements: vec![r.statement.clone()],
                    database: if schema.is_empty() {
                        db.clone()
                    } else {
                        format!("{db}.{schema}")
                    },
                };
                let outcome = if r.error.is_some() {
                    Outcome::Failed
                } else {
                    Outcome::Done
                };
                log_sql(
                    s,
                    d,
                    fx,
                    &run,
                    outcome,
                    r.affected,
                    r.error.clone().unwrap_or_default(),
                    Some(r.millis),
                );
            }
            if let Some(q) = s.queries.get_mut(tab) {
                q.running = false;
                q.shown = 0;
                q.results = results;
            }
        }
        DbMsg::Cancel(_) => fx.push(DbEffect::Cancel(id)),
        DbMsg::ConfirmCancel(_) => {
            s.confirm = None;
            d.typed.clear();
        }
        DbMsg::ConfirmOk(_) => match s.confirm.take() {
            Some(DbConfirm::Query {
                tab, statements, ..
            }) => run_query(s, tab, statements, fx),
            Some(DbConfirm::Post { statements }) => {
                if let Some(t) = &s.data.table {
                    s.running_log = Some(RunningLog {
                        title: format!(
                            "Grid changes in {}: {} statement(s)",
                            t.table,
                            statements.len()
                        ),
                        statements: statements.iter().map(|st| st.display(engine)).collect(),
                        database: t.database.clone(),
                    });
                    s.data.loading = true;
                    job(
                        fx,
                        id,
                        DbJob::Apply {
                            database: t.database.clone(),
                            statements,
                        },
                    );
                }
            }
            Some(DbConfirm::Ddl {
                title,
                database,
                statements,
                type_name,
                after,
            }) => {
                if let Some(name) = &type_name
                    && d.typed.trim() != name
                {
                    s.confirm = Some(DbConfirm::Ddl {
                        title,
                        database,
                        statements,
                        type_name,
                        after,
                    });
                    return;
                }
                d.typed.clear();
                s.ddl_running = true;
                s.running_log = Some(RunningLog {
                    title: title.clone(),
                    statements: statements.clone(),
                    database: database.clone(),
                });
                job(
                    fx,
                    id,
                    DbJob::Ddl {
                        database,
                        statements,
                        after,
                    },
                );
            }
            None => {}
        },
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
