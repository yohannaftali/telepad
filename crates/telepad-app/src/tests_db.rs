//! Behaviour tests for the database windows (#52–#54): no GUI, no network.

use std::time::Instant;

use telepad_domain::config::HostEntry;
use telepad_domain::db::ddl::ColumnEdit;
use telepad_domain::db::{
    Cell, Column, DatabaseInfo, DbTarget, Engine, Grid, Index, IndexKind, Profile, ResultSet,
    ServerInfo, TableInfo, TableKind, TableRef, TableSummary,
};
use telepad_domain::model::{Container, HostReport};

use crate::db::*;
use crate::{Effect, Msg, State, update};

fn target(engine: Engine) -> DbTarget {
    DbTarget {
        engine,
        host: "dock1".into(),
        container: "shop-db".into(),
        container_id: "0123456789ab".into(),
        address: "172.18.0.5".into(),
        port: engine.default_port(),
    }
}

fn state() -> State {
    let mut s = State::default();
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![HostEntry {
                id: Some(1),
                hostname: "192.0.2.1".into(),
                ..HostEntry::new("dock1".parse().unwrap())
            }]),
            ssh_config_error: None,
        },
        Instant::now(),
    );
    s
}

/// Effects of one message, without the SQL log's (tested in `tests_history`).
fn send(s: &mut State, m: DbMsg) -> Vec<DbEffect> {
    update(s, Msg::Db(m), Instant::now())
        .into_iter()
        .filter_map(|e| match e {
            Effect::Db(DbEffect::Log(_) | DbEffect::LoadLog { .. }) => None,
            Effect::Db(d) => Some(d),
            _ => None,
        })
        .collect()
}

fn jobs(fx: &[DbEffect]) -> Vec<DbJob> {
    fx.iter()
        .filter_map(|e| match e {
            DbEffect::Job { job, .. } => Some(job.clone()),
            _ => None,
        })
        .collect()
}

fn session(s: &State) -> &DbSession {
    &s.model.db[0]
}

fn draft(s: &mut State) -> &mut DbDraft {
    let id = s.model.db[0].id;
    s.drafts.db.get_mut(&id).unwrap()
}

/// Open, log in and connect; returns the window id.
fn connected(s: &mut State, engine: Engine, databases: &[&str]) -> DbId {
    let fx = send(s, DbMsg::Open(target(engine)));
    assert!(matches!(fx[..], [DbEffect::LoadProfile { .. }]));
    let id = session(s).id;
    send(
        s,
        DbMsg::Loaded {
            id,
            profile: None,
            store: Ok(()),
            saved_password: false,
        },
    );
    draft(s).password = telepad_domain::secret::Secret::new("pw");
    send(s, DbMsg::Connect(id));
    send(
        s,
        DbMsg::Connected {
            id,
            result: Ok(ServerInfo {
                version: "11.4.2-MariaDB".into(),
                databases: databases
                    .iter()
                    .map(|n| DatabaseInfo {
                        name: n.to_string(),
                        size: Some(1024),
                    })
                    .collect(),
            }),
        },
    );
    id
}

fn items() -> TableRef {
    TableRef {
        database: "shop".into(),
        schema: String::new(),
        table: "items".into(),
    }
}

fn col(name: &str) -> Column {
    Column {
        name: name.into(),
        type_name: "VARCHAR".into(),
        length: "50".into(),
        nullable: true,
        ..Default::default()
    }
}

fn info(with_key: bool) -> TableInfo {
    let mut id = col("id");
    id.type_name = "INT".into();
    id.nullable = false;
    TableInfo {
        table: items(),
        kind: TableKind::Table,
        columns: vec![id, col("name")],
        indexes: if with_key {
            vec![Index {
                name: "PRIMARY".into(),
                kind: IndexKind::Primary,
                columns: vec!["id".into()],
                constraint: true,
            }]
        } else {
            vec![]
        },
        foreign_keys: vec![],
        create_sql: String::new(),
    }
}

fn grid() -> Grid {
    Grid {
        columns: vec!["id".into(), "name".into()],
        rows: vec![
            vec![Cell::Text("1".into()), Cell::Text("alpha".into())],
            vec![Cell::Text("2".into()), Cell::Null],
        ],
        truncated: false,
    }
}

/// Connected to MySQL with `shop`.`items` open and loaded.
fn open_items(s: &mut State, with_key: bool) -> DbId {
    let id = connected(s, Engine::MySql, &["shop"]);
    let fx = send(s, DbMsg::SelectTable { id, table: items() });
    assert_eq!(jobs(&fx)[0], DbJob::Info(items()));
    assert!(matches!(
        &jobs(&fx)[1],
        DbJob::Page {
            offset: 0,
            limit: 100,
            ..
        }
    ));
    assert_eq!(session(s).tab, DbTab::Data);
    send(
        s,
        DbMsg::InfoLoaded {
            id,
            table: items(),
            result: Ok(info(with_key)),
        },
    );
    send(
        s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Ok(grid()),
            total: Some(2),
        },
    );
    id
}

#[test]
fn open_loads_the_saved_connection_and_connect_sends_the_login_once() {
    let mut s = state();
    send(&mut s, DbMsg::Open(target(Engine::MySql)));
    assert!(
        send(&mut s, DbMsg::Open(target(Engine::MySql))).is_empty(),
        "one window per target"
    );
    assert_eq!(s.model.db.len(), 1);
    let id = session(&s).id;
    assert_eq!(draft(&mut s).user, "root");
    send(
        &mut s,
        DbMsg::Loaded {
            id,
            profile: Some(Profile {
                key: target(Engine::MySql).key(),
                user: "shop".into(),
                database: "shop".into(),
                save_password: true,
                read_only: false,
            }),
            store: Ok(()),
            saved_password: true,
        },
    );
    send(
        &mut s,
        DbMsg::EnvUser {
            id,
            user: Some("other".into()),
        },
    );
    assert_eq!(
        draft(&mut s).user,
        "shop",
        "a saved user wins over the container env"
    );
    assert!(draft(&mut s).save_password);

    let fx = send(&mut s, DbMsg::Connect(id));
    match &fx[..] {
        [
            DbEffect::Connect {
                login,
                use_saved_password,
                profile,
                ..
            },
        ] => {
            assert_eq!(login.user, "shop");
            assert!(login.password.is_empty());
            assert!(*use_saved_password, "empty password + saved one");
            assert!(profile.save_password);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        send(&mut s, DbMsg::Connect(id)).is_empty(),
        "already connecting"
    );

    send(
        &mut s,
        DbMsg::Connected {
            id,
            result: Err("ERROR 1045 (28000): Access denied".into()),
        },
    );
    assert_eq!(session(&s).status, DbStatus::Login);
    assert!(session(&s).error.as_deref().unwrap().contains("1045"));

    draft(&mut s).password = telepad_domain::secret::Secret::new("secret");
    let fx = send(&mut s, DbMsg::Connect(id));
    match &fx[..] {
        [
            DbEffect::Connect {
                login,
                use_saved_password,
                ..
            },
        ] => {
            assert_eq!(login.password.expose(), "secret");
            assert!(!use_saved_password);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        draft(&mut s).password.is_empty(),
        "password leaves the form"
    );
    assert!(!format!("{:?}", s.drafts).contains("secret"));

    // The saved database is opened right away.
    let fx = send(
        &mut s,
        DbMsg::Connected {
            id,
            result: Ok(ServerInfo {
                version: "8.4".into(),
                databases: vec![DatabaseInfo {
                    name: "shop".into(),
                    size: None,
                }],
            }),
        },
    );
    assert_eq!(session(&s).status, DbStatus::Ready);
    assert!(
        fx.iter()
            .any(|e| matches!(e, DbEffect::SaveProfile(p) if p.user == "shop" && p.save_password)),
        "the connection is remembered"
    );
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Tables {
            database: "shop".into(),
            schema: String::new()
        }]
    );
    assert_eq!(session(&s).tab, DbTab::Database);
}

#[test]
fn no_password_store_means_no_saved_password() {
    let mut s = state();
    send(&mut s, DbMsg::Open(target(Engine::Postgres)));
    let id = session(&s).id;
    send(
        &mut s,
        DbMsg::Loaded {
            id,
            profile: Some(Profile {
                save_password: true,
                ..Default::default()
            }),
            store: Err("No password store available".into()),
            saved_password: true,
        },
    );
    assert!(!draft(&mut s).save_password);
    let fx = send(&mut s, DbMsg::Connect(id));
    assert!(
        matches!(&fx[..], [DbEffect::Connect { use_saved_password: false, profile, .. }] if !profile.save_password)
    );
}

#[test]
fn postgres_tree_loads_schemas_then_the_first_schema() {
    let mut s = state();
    let id = connected(&mut s, Engine::Postgres, &["postgres", "shop"]);
    let fx = send(
        &mut s,
        DbMsg::SelectDatabase {
            id,
            database: "shop".into(),
        },
    );
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Schemas {
            database: "shop".into()
        }]
    );
    let fx = send(
        &mut s,
        DbMsg::SchemasLoaded {
            id,
            database: "shop".into(),
            result: Ok(vec!["public".into(), "sales".into()]),
        },
    );
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Tables {
            database: "shop".into(),
            schema: "public".into()
        }]
    );
    send(
        &mut s,
        DbMsg::TablesLoaded {
            id,
            database: "shop".into(),
            schema: "public".into(),
            result: Ok(vec![TableSummary {
                name: "orders".into(),
                ..Default::default()
            }]),
        },
    );
    assert_eq!(session(&s).current_tables().unwrap()[0].name, "orders");
    assert_eq!(session(&s).current, Some(("shop".into(), "public".into())));
}

#[test]
fn data_paging_sorting_and_filter_reload_the_page() {
    let mut s = state();
    let id = open_items(&mut s, true);
    let page = |fx: &[DbEffect]| match jobs(fx).into_iter().next() {
        Some(DbJob::Page {
            sort,
            offset,
            filter,
            ..
        }) => (sort, offset, filter),
        other => panic!("{other:?}"),
    };
    assert!(
        send(&mut s, DbMsg::DataPage { id, forward: true }).is_empty(),
        "2 rows < 100: no next page"
    );
    let fx = send(
        &mut s,
        DbMsg::DataSort {
            id,
            column: "name".into(),
        },
    );
    assert_eq!(page(&fx).0, Some(("name".into(), false)));
    let fx = send(
        &mut s,
        DbMsg::DataSort {
            id,
            column: "name".into(),
        },
    );
    assert_eq!(page(&fx).0, Some(("name".into(), true)));
    let fx = send(
        &mut s,
        DbMsg::DataSort {
            id,
            column: "name".into(),
        },
    );
    assert_eq!(page(&fx).0, None);
    draft(&mut s).data_filter = " id > 1 ".into();
    let fx = send(&mut s, DbMsg::DataApplyFilter(id));
    assert_eq!(page(&fx).2, "id > 1");
    let fx = send(&mut s, DbMsg::DataLimit { id, limit: 2 });
    assert!(matches!(jobs(&fx)[0], DbJob::Page { limit: 2, .. }));
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Ok(grid()),
            total: Some(2),
        },
    );
    let fx = send(&mut s, DbMsg::DataPage { id, forward: true });
    assert_eq!(page(&fx).1, 2);
    // A late page for another offset is ignored.
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Err("late".into()),
            total: Some(2),
        },
    );
    assert!(session(&s).data.error.is_none());
}

#[test]
fn grid_edits_wait_for_post_and_run_in_one_apply() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("beta".into()),
        },
    );
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(1),
            col: 1,
            value: None,
        },
    );
    assert_eq!(
        session(&s).data.edits.changed.len(),
        1,
        "NULL -> NULL is no change"
    );
    send(&mut s, DbMsg::InsertRow(id));
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::New(0),
            col: 1,
            value: Some("gamma".into()),
        },
    );
    send(
        &mut s,
        DbMsg::DeleteRow {
            id,
            row: RowRef::Existing(1),
        },
    );
    assert_eq!(session(&s).data.edits.count(), 3);
    assert_eq!(
        session(&s).cell_value(RowRef::Existing(0), 1),
        Some(Cell::Text("beta".into()))
    );
    assert!(
        !send(&mut s, DbMsg::DataReload(id))
            .iter()
            .any(|e| matches!(e, DbEffect::Job { .. }))
    );
    assert!(
        session(&s).error.is_some(),
        "reload refused while edits are pending"
    );

    assert!(
        send(&mut s, DbMsg::Post(id)).is_empty(),
        "Post only shows the SQL"
    );
    let Some(DbConfirm::Post { statements }) = &session(&s).confirm else {
        panic!("{:?}", session(&s).confirm)
    };
    let sql: Vec<String> = statements
        .iter()
        .map(|st| st.display(Engine::MySql))
        .collect();
    assert_eq!(
        sql,
        vec![
            "UPDATE `shop`.`items` SET `name` = 'beta' WHERE `id` = '1' LIMIT 1",
            "INSERT INTO `shop`.`items` (`name`) VALUES ('gamma')",
            "DELETE FROM `shop`.`items` WHERE `id` = '2' LIMIT 1",
        ]
    );
    let fx = send(&mut s, DbMsg::ConfirmOk(id));
    assert!(
        matches!(&jobs(&fx)[..], [DbJob::Apply { database, statements }] if database == "shop" && statements.len() == 3)
    );

    send(
        &mut s,
        DbMsg::Posted {
            id,
            result: Err("1 rows matched instead of 1".into()),
        },
    );
    assert_eq!(
        session(&s).data.edits.count(),
        3,
        "a failed post keeps the edits"
    );
    let fx = send(&mut s, DbMsg::Posted { id, result: Ok(3) });
    assert!(session(&s).data.edits.is_empty());
    assert!(
        matches!(jobs(&fx)[..], [DbJob::Page { .. }]),
        "reloaded after saving"
    );

    // Undo an edit by typing the old value back; discard drops the rest.
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("x".into()),
        },
    );
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("alpha".into()),
        },
    );
    assert!(session(&s).data.edits.is_empty());
    send(
        &mut s,
        DbMsg::DeleteRow {
            id,
            row: RowRef::Existing(0),
        },
    );
    send(&mut s, DbMsg::Discard(id));
    assert!(session(&s).data.edits.is_empty());
}

#[test]
fn tables_without_a_key_and_read_only_sessions_cannot_be_edited() {
    let mut s = state();
    let id = open_items(&mut s, false);
    assert!(session(&s).edit_blocked().unwrap().contains("primary key"));
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("x".into()),
        },
    );
    send(&mut s, DbMsg::InsertRow(id));
    assert!(session(&s).data.edits.is_empty());

    let mut s = state();
    let id = open_items(&mut s, true);
    let fx = send(&mut s, DbMsg::SetReadOnly(id, true));
    assert_eq!(jobs(&fx), vec![DbJob::ReadOnly(true)]);
    let fx = send(
        &mut s,
        DbMsg::ReadOnlySet {
            id,
            on: true,
            result: Ok(()),
        },
    );
    assert!(matches!(&fx[..], [DbEffect::SaveProfile(p)] if p.read_only));
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("x".into()),
        },
    );
    assert!(session(&s).data.edits.is_empty());
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "SELECT 1; UPDATE items SET name = 'x' WHERE id = 1".into(),
        },
    );
    assert!(fx.is_empty());
    assert!(
        session(&s).queries[0].results[0]
            .error
            .as_deref()
            .unwrap()
            .contains("Read-only")
    );
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "SELECT 1; SHOW TABLES".into(),
        },
    );
    assert!(matches!(&jobs(&fx)[..], [DbJob::Run { statements, .. }] if statements.len() == 2));
    send(&mut s, DbMsg::StructureEdit(id));
    send(&mut s, DbMsg::TruncateTable { id, table: items() });
    assert!(session(&s).confirm.is_none());
    assert!(session(&s).error.as_deref().unwrap().contains("Read-only"));
}

/// #243: a HeidiSQL / mysqldump routine dump runs as its statements, without
/// the `DELIMITER` lines; Read-only still refuses it.
#[test]
fn delimiter_dumps_run_as_their_statements() {
    let mut s = state();
    let id = open_items(&mut s, true);
    let dump = "-- Dumping structure for procedure shop.update_user_role\n\
                DELIMITER //\n\
                CREATE PROCEDURE `update_user_role`(IN `p_user_id` INT(10))\n    NO SQL\n\
                BEGIN\n    DECLARE v_id INT(10);\n    SELECT id INTO v_id FROM user_role WHERE user_id = p_user_id;\nEND//\n\
                DELIMITER ;\n\
                SELECT 1;";
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: dump.into(),
        },
    );
    let [DbJob::Run { statements, .. }] = &jobs(&fx)[..] else {
        panic!("{fx:?}")
    };
    assert_eq!(statements.len(), 2);
    assert!(statements[0].starts_with("CREATE PROCEDURE `update_user_role`"));
    assert!(statements[0].ends_with("WHERE user_id = p_user_id;\nEND"));
    assert_eq!(statements[1], "SELECT 1");
    assert!(
        statements
            .iter()
            .all(|st| !st.to_ascii_uppercase().contains("DELIMITER"))
    );
    send(
        &mut s,
        DbMsg::QueryDone {
            id,
            tab: 0,
            results: vec![],
        },
    );

    // Run current statement (#243): the block the cursor is in, sent whole.
    let at = dump.find("DECLARE").unwrap();
    let r = telepad_domain::db::sql::statement_at(Engine::MySql, dump, at).unwrap();
    let fx = send(
        &mut s,
        DbMsg::QueryRunOne {
            id,
            text: dump[r].to_string(),
        },
    );
    let [DbJob::Run { statements, .. }] = &jobs(&fx)[..] else {
        panic!("{fx:?}")
    };
    assert_eq!(statements.len(), 1);
    assert!(statements[0].starts_with("CREATE PROCEDURE") && statements[0].ends_with("END"));
    assert!(statements[0].contains("DECLARE v_id INT(10);"));
    send(
        &mut s,
        DbMsg::QueryDone {
            id,
            tab: 0,
            results: vec![],
        },
    );

    // DROP inside a delimiter block still asks first.
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "DELIMITER $$\nDROP PROCEDURE IF EXISTS update_user_role$$\nDELIMITER ;".into(),
        },
    );
    assert!(jobs(&fx).is_empty());
    let Some(DbConfirm::Query { statements, .. }) = &session(&s).confirm else {
        panic!()
    };
    assert_eq!(statements, &["DROP PROCEDURE IF EXISTS update_user_role"]);
    send(&mut s, DbMsg::ConfirmCancel(id));

    send(&mut s, DbMsg::SetReadOnly(id, true));
    send(
        &mut s,
        DbMsg::ReadOnlySet {
            id,
            on: true,
            result: Ok(()),
        },
    );
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: dump.into(),
        },
    );
    assert!(jobs(&fx).is_empty());
    let r = &session(&s).queries[0].results[0];
    assert!(r.statement.starts_with("CREATE PROCEDURE"));
    assert!(r.error.as_deref().unwrap().contains("Read-only"));
}

#[test]
fn dangerous_queries_ask_first_and_results_come_back_per_tab() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::SelectDatabase {
            id,
            database: "shop".into(),
        },
    );
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "SELECT 1;\nDELETE FROM items".into(),
        },
    );
    assert!(jobs(&fx).is_empty());
    let Some(DbConfirm::Query {
        reasons,
        statements,
        ..
    }) = &session(&s).confirm
    else {
        panic!()
    };
    assert_eq!(statements.len(), 2);
    assert!(reasons[0].contains("DELETE without WHERE"));
    send(&mut s, DbMsg::ConfirmCancel(id));
    assert!(session(&s).confirm.is_none());

    send(&mut s, DbMsg::QueryNew(id));
    assert_eq!(session(&s).query_tab, 1);
    let fx = send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "DROP TABLE x".into(),
        },
    );
    assert!(fx.is_empty());
    let fx = send(&mut s, DbMsg::ConfirmOk(id));
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Run {
            tab: 1,
            database: "shop".into(),
            schema: String::new(),
            statements: vec!["DROP TABLE x".into()]
        }]
    );
    assert!(session(&s).queries[1].running);
    assert!(
        send(
            &mut s,
            DbMsg::QueryRun {
                id,
                text: "SELECT 2".into()
            }
        )
        .is_empty(),
        "one run per tab"
    );
    assert!(matches!(
        &send(&mut s, DbMsg::Cancel(id))[..],
        [DbEffect::Cancel(_)]
    ));
    send(
        &mut s,
        DbMsg::QueryDone {
            id,
            tab: 1,
            results: vec![ResultSet {
                statement: "DROP TABLE x".into(),
                affected: Some(0),
                ..Default::default()
            }],
        },
    );
    assert!(!session(&s).queries[1].running);
    assert_eq!(session(&s).queries[1].results.len(), 1);
    send(&mut s, DbMsg::QueryClose { id, tab: 1 });
    assert_eq!(session(&s).queries.len(), 1);
    assert_eq!(s.drafts.db.values().next().unwrap().queries.len(), 1);
}

#[test]
fn structure_changes_show_the_sql_and_reload_after_running() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(&mut s, DbMsg::StructureEdit(id));
    assert_eq!(session(&s).tab, DbTab::Table);
    send(&mut s, DbMsg::StructureSave(id));
    assert_eq!(session(&s).notice.as_deref(), Some("Nothing changed"));
    draft(&mut s)
        .structure
        .as_mut()
        .unwrap()
        .columns
        .push(ColumnEdit {
            original: None,
            column: col("note"),
        });
    send(&mut s, DbMsg::StructureSave(id));
    let Some(DbConfirm::Ddl {
        statements,
        type_name: None,
        ..
    }) = &session(&s).confirm
    else {
        panic!("{:?}", session(&s).confirm)
    };
    assert!(
        statements[0].contains("ADD COLUMN `note` VARCHAR(50) NULL"),
        "{statements:?}"
    );
    let fx = send(&mut s, DbMsg::ConfirmOk(id));
    let after = match &jobs(&fx)[..] {
        [DbJob::Ddl { after, .. }] => after.clone(),
        other => panic!("{other:?}"),
    };
    let fx = send(
        &mut s,
        DbMsg::DdlDone {
            id,
            result: Ok(()),
            after,
        },
    );
    assert!(draft(&mut s).structure.is_none());
    let j = jobs(&fx);
    assert!(j.contains(&DbJob::Info(items())));
    assert!(j.iter().any(|x| matches!(x, DbJob::Tables { .. })));
    assert!(j.iter().any(|x| matches!(x, DbJob::Page { .. })));

    // A broken edit is reported, not run.
    send(
        &mut s,
        DbMsg::InfoLoaded {
            id,
            table: items(),
            result: Ok(info(true)),
        },
    );
    send(&mut s, DbMsg::StructureEdit(id));
    draft(&mut s).structure.as_mut().unwrap().columns[1]
        .column
        .type_name = "INT; DROP".into();
    send(&mut s, DbMsg::StructureSave(id));
    assert!(session(&s).confirm.is_none());
    assert!(session(&s).error.is_some());
}

#[test]
fn drop_and_truncate_need_the_typed_table_name() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(&mut s, DbMsg::DropTable { id, table: items() });
    assert!(
        matches!(&session(&s).confirm, Some(DbConfirm::Ddl { type_name: Some(n), .. }) if n == "items")
    );
    draft(&mut s).typed = "item".into();
    assert!(jobs(&send(&mut s, DbMsg::ConfirmOk(id))).is_empty());
    assert!(session(&s).confirm.is_some(), "still asking");
    draft(&mut s).typed = "items".into();
    let fx = send(&mut s, DbMsg::ConfirmOk(id));
    let after = match &jobs(&fx)[..] {
        [
            DbJob::Ddl {
                statements, after, ..
            },
        ] => {
            assert_eq!(statements, &vec!["DROP TABLE `shop`.`items`".to_string()]);
            after.clone()
        }
        other => panic!("{other:?}"),
    };
    let fx = send(
        &mut s,
        DbMsg::DdlDone {
            id,
            result: Ok(()),
            after,
        },
    );
    assert_eq!(session(&s).data.table, None, "the dropped table is closed");
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Tables {
            database: "shop".into(),
            schema: String::new()
        }]
    );
}

#[test]
fn new_and_renamed_tables_open_after_creating() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::NewTable {
            id,
            database: "shop".into(),
            schema: String::new(),
        },
    );
    draft(&mut s).new_table.as_mut().unwrap().name = "fresh".into();
    send(&mut s, DbMsg::NewTableSave(id));
    assert!(
        matches!(&session(&s).confirm, Some(DbConfirm::Ddl { statements, .. }) if statements[0].starts_with("CREATE TABLE `shop`.`fresh`"))
    );
    let fx = send(&mut s, DbMsg::ConfirmOk(id));
    let after = match &jobs(&fx)[..] {
        [DbJob::Ddl { after, .. }] => after.clone(),
        other => panic!("{other:?}"),
    };
    let fx = send(
        &mut s,
        DbMsg::DdlDone {
            id,
            result: Ok(()),
            after,
        },
    );
    let fresh = TableRef {
        table: "fresh".into(),
        ..items()
    };
    assert!(jobs(&fx).contains(&DbJob::Info(fresh.clone())));
    assert_eq!(session(&s).data.table.as_ref(), Some(&fresh));

    send(&mut s, DbMsg::RenameTable(id));
    draft(&mut s).rename = Some("fresher".into());
    send(&mut s, DbMsg::RenameSave(id));
    assert!(
        matches!(&session(&s).confirm, Some(DbConfirm::Ddl { statements, .. }) if statements[0] == "RENAME TABLE `shop`.`fresh` TO `shop`.`fresher`")
    );
}

#[test]
fn reconnect_closes_the_connection_and_shows_the_login_again() {
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::QueryRun {
            id,
            text: "SELECT 1".into(),
        },
    );
    let fx = send(&mut s, DbMsg::Reconnect(id));
    assert!(matches!(fx[..], [DbEffect::Close(x)] if x == id));
    assert_eq!(session(&s).status, DbStatus::Login);
    assert!(session(&s).databases.is_empty() && session(&s).data.table.is_none());
    assert!(!session(&s).queries[0].running);
    assert_eq!(draft(&mut s).user, "root", "the form keeps its fields");
    assert!(matches!(
        &send(&mut s, DbMsg::Connect(id))[..],
        [DbEffect::Connect { .. }]
    ));
}

#[test]
fn closing_drops_the_window_and_its_connection() {
    let mut s = state();
    let id = connected(&mut s, Engine::MySql, &["shop"]);
    assert_eq!(send(&mut s, DbMsg::Close(id)).len(), 1);
    assert!(s.model.db.is_empty() && s.drafts.db.is_empty());
    assert!(
        send(&mut s, DbMsg::Refresh(id)).is_empty(),
        "late messages are ignored"
    );
}

#[test]
fn databases_of_a_host_come_from_containers_and_listeners() {
    let mut r = HostReport::default();
    r.docker.containers.push(Container {
        id: "0123456789ab".into(),
        name: "shop-db".into(),
        image: "mariadb:11".into(),
        state: "running".into(),
        networks: vec![("shop_default".into(), "172.18.0.5".into())],
        ..Default::default()
    });
    r.listeners.push(telepad_domain::model::Listener {
        proto: "tcp".into(),
        address: "127.0.0.1".into(),
        port: 5432,
        process: "postgres".into(),
    });
    let t = host_db_targets("dock1", &r);
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].container, "shop-db");
    assert_eq!((t[1].engine, t[1].port), (Engine::Postgres, 5432));
}

#[test]
fn filter_boxes_pager_and_hidden_columns() {
    // #138: filter row + custom WHERE, pager footer (100 by default), column chooser.
    let mut s = state();
    let id = open_items(&mut s, true);
    assert_eq!(session(&s).data.total, Some(2));
    assert_eq!(draft(&mut s).pager.per_page, 100);
    let page = |fx: &[DbEffect]| match jobs(fx).into_iter().next() {
        Some(DbJob::Page {
            filter,
            cols,
            offset,
            limit,
            ..
        }) => (filter, cols, offset, limit),
        other => panic!("{other:?}"),
    };
    draft(&mut s).data_filter = "price > 1".into();
    draft(&mut s)
        .col_filters
        .insert("name".into(), " alp ".into());
    draft(&mut s).col_filters.insert("id".into(), "  ".into());
    let fx = send(&mut s, DbMsg::DataApplyFilter(id));
    let (filter, cols, offset, _) = page(&fx);
    assert_eq!(filter, "price > 1");
    assert_eq!(
        cols,
        vec![("name".to_string(), "alp".to_string())],
        "empty boxes are left out"
    );
    assert_eq!(offset, 0);
    // Pager footer: next page and rows per page come from the draft.
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Ok(grid()),
            total: Some(250),
        },
    );
    draft(&mut s).pager.go(crate::pager::Go::Next, 250);
    let (_, _, offset, limit) = page(&send(&mut s, DbMsg::DataGo(id)));
    assert_eq!((offset, limit), (100, 100));
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 100,
            result: Ok(grid()),
            total: None,
        },
    );
    assert_eq!(
        session(&s).data.total,
        None,
        "a failed count shows 'of many'"
    );
    draft(&mut s).pager.per_page_text = "20".into();
    draft(&mut s).pager.apply_per_page();
    let (_, _, offset, limit) = page(&send(&mut s, DbMsg::DataGo(id)));
    assert_eq!((offset, limit), (0, 20));
    // A new sort goes back to page 1.
    draft(&mut s).pager.go(crate::pager::Go::Next, 250);
    send(&mut s, DbMsg::DataGo(id));
    let fx = send(
        &mut s,
        DbMsg::DataSort {
            id,
            column: "name".into(),
        },
    );
    assert_eq!(page(&fx).2, 0);
    assert_eq!(draft(&mut s).pager.page, 0);
    // Column chooser: saved per connection and table, loaded when it opens.
    let hidden: std::collections::BTreeSet<String> = ["name".to_string()].into();
    let fx = send(
        &mut s,
        DbMsg::SetHidden {
            id,
            hidden: hidden.clone(),
        },
    );
    assert!(matches!(&fx[..], [DbEffect::SaveHidden { key, hidden: h }]
        if key.ends_with(":shop..items") && *h == hidden));
    assert_eq!(session(&s).data.hidden, hidden);
    // With unsaved edits the pager does not move.
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(0),
            col: 1,
            value: Some("beta".into()),
        },
    );
    draft(&mut s).pager.go(crate::pager::Go::Next, 250);
    assert!(jobs(&send(&mut s, DbMsg::DataGo(id))).is_empty());
    assert_eq!(draft(&mut s).pager.page, 0, "back to the shown page");
}

#[test]
fn opening_a_table_loads_its_hidden_columns() {
    let mut s = state();
    let id = connected(&mut s, Engine::MySql, &["shop"]);
    let fx = send(&mut s, DbMsg::SelectTable { id, table: items() });
    assert!(
        fx.iter()
            .any(|e| matches!(e, DbEffect::LoadHidden { table, .. } if *table == items()))
    );
    let hidden: std::collections::BTreeSet<String> = ["id".to_string()].into();
    send(
        &mut s,
        DbMsg::HiddenLoaded {
            id,
            table: items(),
            hidden: hidden.clone(),
        },
    );
    assert_eq!(session(&s).data.hidden, hidden);
}

#[test]
fn export_takes_the_shown_columns_and_the_chosen_rows() {
    // #139
    use telepad_domain::db::io::{Format, Scope};
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::SetHidden {
            id,
            hidden: ["name".to_string()].into(),
        },
    );
    send(&mut s, DbMsg::ExportOpen(id));
    {
        let f = draft(&mut s).export.as_mut().unwrap();
        f.format = Format::Csv;
        f.scope = Scope::Page;
    }
    let fx = send(&mut s, DbMsg::ExportRun(id));
    match &fx[..] {
        [
            DbEffect::Export {
                name,
                job: DbJob::Export { spec, page, .. },
                ..
            },
        ] => {
            assert_eq!(name, "items.csv");
            assert_eq!(spec.columns, ["id"], "hidden columns are left out");
            assert_eq!(*page, Some((0, 100)));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(session(&s).exporting, Some(0));
    assert!(draft(&mut s).export.is_none());
    send(&mut s, DbMsg::ExportProgress { id, rows: 1000 });
    assert_eq!(session(&s).exporting, Some(1000));
    // Cancelled save dialog: nothing logged, nothing running.
    let fx = send(
        &mut s,
        DbMsg::Exported {
            id,
            result: Err(telepad_domain::db::JobError::NoFile),
        },
    );
    assert!(fx.is_empty() && session(&s).exporting.is_none());
    // A finished export is logged and said.
    send(&mut s, DbMsg::ExportOpen(id));
    send(&mut s, DbMsg::ExportRun(id));
    let fx = update(
        &mut s,
        Msg::Db(DbMsg::Exported {
            id,
            result: Ok(telepad_domain::db::io::ExportDone {
                rows: 2,
                file: "items.csv".into(),
                ..Default::default()
            }),
        }),
        Instant::now(),
    );
    assert!(
        fx.iter().any(
            |e| matches!(e, Effect::Db(DbEffect::Log(l)) if l.title.contains("Export 2 row(s)"))
        )
    );
    assert!(session(&s).notice.as_deref().unwrap().contains("items.csv"));
}

#[test]
fn import_maps_columns_previews_and_runs_in_one_job() {
    use telepad_domain::db::io::{Format, ImportFile};
    let mut s = state();
    let id = open_items(&mut s, true);
    let fx = send(&mut s, DbMsg::ImportOpen(id));
    assert!(matches!(&fx[..], [DbEffect::PickImport { .. }]));
    let file = ImportFile {
        format: Format::Csv,
        headers: vec!["ID".into(), "Name".into(), "colour".into()],
        rows: vec![
            vec![Some("7".into()), Some("seven".into()), Some("red".into())],
            vec![Some("8".into()), None, None],
        ],
        ..Default::default()
    };
    send(
        &mut s,
        DbMsg::ImportLoaded {
            id,
            result: Ok(("items.csv".into(), file)),
        },
    );
    assert_eq!(
        draft(&mut s).import_map,
        [Some("id".to_string()), Some("name".to_string()), None],
        "mapped by name, unknown columns skipped"
    );
    let fx = send(&mut s, DbMsg::ImportRun(id));
    match jobs(&fx).as_slice() {
        [DbJob::Import { statements, .. }] => {
            assert_eq!(statements.len(), 2);
            assert!(
                statements[0]
                    .sql
                    .starts_with("INSERT INTO `shop`.`items` (`id`, `name`)")
            );
            assert_eq!(statements[1].params, [Some("8".into()), None]);
        }
        other => panic!("{other:?}"),
    }
    assert!(session(&s).import.as_ref().unwrap().running);
    // Rolled back: the dialog stays with the error; the log says so.
    let fx = update(
        &mut s,
        Msg::Db(DbMsg::Imported {
            id,
            result: Err("Row 2 of 2: duplicate key — nothing was imported".into()),
        }),
        Instant::now(),
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::Db(DbEffect::Log(l))
        if l.outcome == telepad_domain::history::Outcome::RolledBack)));
    assert!(session(&s).import.is_some());
    assert!(session(&s).error.as_deref().unwrap().contains("Row 2"));
    // Done: the dialog closes and the page reloads.
    send(&mut s, DbMsg::ImportRun(id));
    let fx = send(&mut s, DbMsg::Imported { id, result: Ok(2) });
    assert!(session(&s).import.is_none());
    assert!(jobs(&fx).iter().any(|j| matches!(j, DbJob::Page { .. })));
}

#[test]
fn import_is_refused_on_read_only_connections_and_without_a_map() {
    use telepad_domain::db::io::{Format, ImportFile};
    let mut s = state();
    let id = open_items(&mut s, true);
    s.model.db[0].read_only = true;
    assert!(send(&mut s, DbMsg::ImportOpen(id)).is_empty());
    assert!(session(&s).error.as_deref().unwrap().contains("Read-only"));
    s.model.db[0].read_only = false;
    send(
        &mut s,
        DbMsg::ImportLoaded {
            id,
            result: Ok((
                "x.csv".into(),
                ImportFile {
                    format: Format::Csv,
                    headers: vec!["zzz".into()],
                    rows: vec![vec![Some("1".into())]],
                    ..Default::default()
                },
            )),
        },
    );
    assert!(jobs(&send(&mut s, DbMsg::ImportRun(id))).is_empty());
    assert!(
        session(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("map at least one column")
    );
}

/// Rows `from..from + n` of the items table.
fn rows(from: usize, n: usize) -> Grid {
    Grid {
        columns: vec!["id".into(), "name".into()],
        rows: (from..from + n)
            .map(|i| vec![Cell::Text(i.to_string()), Cell::Text(format!("item {i}"))])
            .collect(),
        truncated: false,
    }
}

#[test]
fn continuous_mode_adds_the_next_rows_one_request_at_a_time() {
    // #152: scrolled to the bottom, the next page is added after the rows
    // shown; edits keep their rows; the mode switch starts again.
    let mut s = state();
    let id = open_items(&mut s, true);
    draft(&mut s).pager.per_page_text = "20".into();
    draft(&mut s).pager.apply_per_page();
    send(&mut s, DbMsg::DataGo(id));
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Ok(rows(0, 20)),
            total: Some(45),
        },
    );
    draft(&mut s).pager.toggle();
    assert!(
        send(&mut s, DbMsg::DataGo(id)).is_empty(),
        "same first page"
    );
    // An unsaved edit on row 3 survives the added rows.
    send(
        &mut s,
        DbMsg::SetCell {
            id,
            row: RowRef::Existing(3),
            col: 1,
            value: Some("changed".into()),
        },
    );
    let fx = send(&mut s, DbMsg::DataMore(id));
    assert!(matches!(
        jobs(&fx).as_slice(),
        [DbJob::Page {
            offset: 20,
            limit: 20,
            ..
        }]
    ));
    assert!(
        send(&mut s, DbMsg::DataMore(id)).is_empty(),
        "one request at a time"
    );
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 20,
            result: Ok(rows(20, 20)),
            total: Some(45),
        },
    );
    let g = session(&s).data.grid.as_ref().unwrap();
    assert_eq!(g.rows.len(), 40);
    assert_eq!(g.rows[39][0], Cell::Text("39".into()));
    assert_eq!(session(&s).data.offset, 0, "the grid still starts at row 1");
    assert_eq!(draft(&mut s).pager.loaded, 40);
    assert!(session(&s).data.edits.changed.contains_key(&(3, 1)));
    // The last page comes back short: nothing more to ask for.
    send(&mut s, DbMsg::Discard(id));
    send(&mut s, DbMsg::DataMore(id));
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 40,
            result: Ok(rows(40, 5)),
            total: Some(45),
        },
    );
    assert_eq!(session(&s).data.grid.as_ref().unwrap().rows.len(), 45);
    assert!(
        send(&mut s, DbMsg::DataMore(id)).is_empty(),
        "all rows shown"
    );
    // Back to pages: the grid reloads its first page.
    draft(&mut s).pager.toggle();
    let fx = send(&mut s, DbMsg::DataGo(id));
    assert!(matches!(
        jobs(&fx).as_slice(),
        [DbJob::Page {
            offset: 0,
            limit: 20,
            ..
        }]
    ));
    assert!(!draft(&mut s).pager.continuous);
}

// #244: compressed exports, Export database, Run SQL file, zip entries.

fn all_effects(s: &mut State, m: DbMsg) -> Vec<DbEffect> {
    update(s, Msg::Db(m), Instant::now())
        .into_iter()
        .filter_map(|e| match e {
            Effect::Db(d) => Some(d),
            _ => None,
        })
        .collect()
}

fn logged(fx: &[DbEffect]) -> Vec<telepad_domain::history::Entry> {
    fx.iter()
        .filter_map(|e| match e {
            DbEffect::Log(e) => Some(e.clone()),
            _ => None,
        })
        .collect()
}

fn shop_tables(s: &mut State, id: DbId) {
    send(
        s,
        DbMsg::TablesLoaded {
            id,
            database: "shop".into(),
            schema: String::new(),
            result: Ok(vec![
                TableSummary {
                    name: "items".into(),
                    kind: TableKind::Table,
                    ..Default::default()
                },
                TableSummary {
                    name: "parts".into(),
                    kind: TableKind::Table,
                    ..Default::default()
                },
                TableSummary {
                    name: "v_items".into(),
                    kind: TableKind::View,
                    ..Default::default()
                },
            ]),
        },
    );
}

#[test]
fn table_export_can_be_compressed() {
    use telepad_domain::db::compress::Compression;
    use telepad_domain::db::io::{ExportDone, Format};
    let mut s = state();
    let id = open_items(&mut s, true);
    send(
        &mut s,
        DbMsg::PageLoaded {
            id,
            table: items(),
            offset: 0,
            result: Ok(grid()),
            total: Some(2),
        },
    );
    send(&mut s, DbMsg::ExportOpen(id));
    let f = draft(&mut s).export.as_mut().unwrap();
    f.format = Format::Sql;
    f.compression = Compression::Gzip;
    let fx = send(&mut s, DbMsg::ExportRun(id));
    let [DbEffect::Export { name, job, .. }] = &fx[..] else {
        panic!("{fx:?}")
    };
    assert_eq!(name, "items.sql.gz");
    assert!(matches!(job, DbJob::Export { spec, .. } if spec.compression == Compression::Gzip));
    send(
        &mut s,
        DbMsg::Exported {
            id,
            result: Ok(ExportDone {
                rows: 2,
                cut: 0,
                file: "items.sql.gz".into(),
                raw: 4096,
                stored: 512,
            }),
        },
    );
    let n = session(&s).notice.clone().unwrap();
    assert!(
        n.contains("2 row(s) to items.sql.gz") && n.contains("on disk"),
        "{n}"
    );
}

#[test]
fn export_database_picks_tables_and_runs_on_read_only_too() {
    use telepad_domain::db::dump::{DumpDone, DumpProgress};
    let mut s = state();
    let id = connected(&mut s, Engine::MySql, &["shop"]);
    // Read-only does not stop a dump: it only reads.
    send(
        &mut s,
        DbMsg::ReadOnlySet {
            id,
            on: true,
            result: Ok(()),
        },
    );
    let fx = send(
        &mut s,
        DbMsg::DumpOpen {
            id,
            database: "shop".into(),
            schema: String::new(),
        },
    );
    assert_eq!(
        jobs(&fx),
        vec![DbJob::Tables {
            database: "shop".into(),
            schema: String::new()
        }],
        "the table list is read first"
    );
    assert!(send(&mut s, DbMsg::DumpRun(id)).is_empty());
    assert!(
        session(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("still loading")
    );
    shop_tables(&mut s, id);
    let form = draft(&mut s).dump.as_mut().unwrap();
    form.unticked.insert("parts".into());
    form.rows_per_insert = "0".into();
    assert!(send(&mut s, DbMsg::DumpRun(id)).is_empty());
    assert!(
        session(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("Rows per INSERT")
    );
    draft(&mut s).dump.as_mut().unwrap().rows_per_insert = "250".into();
    let fx = send(&mut s, DbMsg::DumpRun(id));
    let [DbEffect::Export { name, job, .. }] = &fx[..] else {
        panic!("{fx:?}")
    };
    assert_eq!(name, "shop.sql.gz");
    let DbJob::Dump { spec, .. } = job else {
        panic!()
    };
    assert_eq!(
        spec.tables,
        ["items"],
        "views are not tables; parts unticked"
    );
    assert_eq!(spec.rows_per_insert, 250);
    assert!(draft(&mut s).dump.is_none());
    assert!(session(&s).dumping.is_some());
    // One file job at a time.
    send(
        &mut s,
        DbMsg::DumpOpen {
            id,
            database: "shop".into(),
            schema: String::new(),
        },
    );
    assert!(draft(&mut s).dump.is_none());
    assert!(session(&s).error.as_deref().unwrap().contains("running"));
    send(
        &mut s,
        DbMsg::DumpProgress {
            id,
            progress: DumpProgress {
                what: "items".into(),
                rows: 1200,
                ..Default::default()
            },
        },
    );
    assert_eq!(session(&s).dumping.as_ref().unwrap().rows, 1200);
    let fx = all_effects(
        &mut s,
        DbMsg::Dumped {
            id,
            database: "shop".into(),
            result: Ok(DumpDone {
                file: "shop.sql.gz".into(),
                tables: 1,
                rows: 1500,
                views: 1,
                raw: 1 << 20,
                stored: 1 << 16,
                notes: vec!["event tidy".into()],
                ..Default::default()
            }),
        },
    );
    assert!(session(&s).dumping.is_none());
    let n = session(&s).notice.clone().unwrap();
    assert!(n.contains("1 table(s), 1500 row(s), 1 view(s)"), "{n}");
    assert!(n.contains("event tidy"), "{n}");
    let log = logged(&fx);
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].title, "Export database shop to shop.sql.gz");
    // Cancel: no file, logged as cancelled.
    let fx = all_effects(
        &mut s,
        DbMsg::Dumped {
            id,
            database: "shop".into(),
            result: Err(telepad_domain::db::JobError::Cancelled),
        },
    );
    assert_eq!(
        logged(&fx)[0].outcome,
        telepad_domain::history::Outcome::Cancelled
    );
}

fn sql_file(text: &str) -> crate::db_dump::SqlFile {
    let plan = telepad_domain::db::restore::plan(Engine::MySql, text);
    crate::db_dump::SqlFile {
        name: "shop.sql.gz".into(),
        inner: "shop.sql".into(),
        packing: "gzip".into(),
        stored: 100,
        text: crate::db_dump::SqlText(text.into()),
        plan: std::sync::Arc::new(plan),
    }
}

#[test]
fn run_sql_file_needs_the_name_typed_and_never_runs_on_read_only() {
    use telepad_domain::db::restore::{Failure, RunDone};
    let mut s = state();
    let id = connected(&mut s, Engine::MySql, &["shop"]);
    let fx = send(
        &mut s,
        DbMsg::RunFileOpen {
            id,
            database: "shop".into(),
            schema: String::new(),
        },
    );
    assert!(matches!(
        &fx[..],
        [DbEffect::PickRunFile { database, path: None, entry: None, .. }] if database == "shop"
    ));
    let text = "USE `other`;\nDROP TABLE IF EXISTS `items`;\nCREATE TABLE `items` (a INT);";
    send(
        &mut s,
        DbMsg::RunFileLoaded {
            id,
            database: "shop".into(),
            schema: String::new(),
            result: Ok(sql_file(text)),
        },
    );
    let v = session(&s).run_file.clone().unwrap();
    assert_eq!(v.file.plan.dangers.len(), 1);
    assert_eq!(v.file.plan.switches.len(), 1);
    let lost = unsaved(&s.model.db[0], &s.drafts.db[&id]);
    assert!(lost.contains(&"SQL file waiting for Run".to_string()));
    // Not typed, or typed wrong: nothing runs.
    assert!(jobs(&send(&mut s, DbMsg::RunFileRun(id))).is_empty());
    assert!(
        session(&s)
            .error
            .as_deref()
            .unwrap()
            .contains("Type the database name shop")
    );
    draft(&mut s).run_typed = "Shop".into();
    assert!(jobs(&send(&mut s, DbMsg::RunFileRun(id))).is_empty());
    draft(&mut s).run_typed = " shop ".into();
    let fx = send(&mut s, DbMsg::RunFileRun(id));
    let [
        DbJob::RunFile {
            database,
            opts,
            plan,
            ..
        },
    ] = &jobs(&fx)[..]
    else {
        panic!("{fx:?}")
    };
    assert_eq!(database, "shop");
    assert!(opts.stop_on_error && opts.skip_switches);
    assert_eq!(plan.to_run(opts.skip_switches), 2, "USE is left out");
    assert!(session(&s).run_file.as_ref().unwrap().running);
    assert!(
        jobs(&send(&mut s, DbMsg::RunFileRun(id))).is_empty(),
        "once"
    );
    send(&mut s, DbMsg::RunFileClose(id));
    assert!(session(&s).run_file.is_some(), "not closed while running");
    assert!(matches!(
        &send(&mut s, DbMsg::Cancel(id))[..],
        [DbEffect::Cancel(_)]
    ));
    let fx = all_effects(
        &mut s,
        DbMsg::RunFileDone {
            id,
            result: Ok(RunDone {
                ran: 1,
                total: 2,
                failed: 1,
                failures: vec![Failure {
                    number: 2,
                    line: 3,
                    head: "CREATE TABLE `items` (a INT)".into(),
                    error: "ERROR 1050 (42S01): Table 'items' already exists".into(),
                }],
                ..Default::default()
            }),
        },
    );
    let v = session(&s).run_file.clone().unwrap();
    assert!(!v.running && v.done.is_some());
    assert!(
        session(&s)
            .notice
            .as_deref()
            .unwrap()
            .contains("1 of 2 statement(s) ran, 1 failed")
    );
    let log = logged(&fx);
    assert_eq!(log[0].outcome, telepad_domain::history::Outcome::Failed);
    assert!(log[0].title.starts_with("Run SQL file shop.sql.gz:"));
    assert!(log[0].detail.contains("line 3"));
    assert!(
        jobs(&fx).contains(&DbJob::Databases),
        "the tree is read again"
    );
    send(&mut s, DbMsg::RunFileClose(id));
    assert!(session(&s).run_file.is_none());

    // Read-only: refused before any dialog, and at Run.
    send(
        &mut s,
        DbMsg::ReadOnlySet {
            id,
            on: true,
            result: Ok(()),
        },
    );
    let fx = send(
        &mut s,
        DbMsg::RunFileOpen {
            id,
            database: "shop".into(),
            schema: String::new(),
        },
    );
    assert!(fx.is_empty());
    assert!(session(&s).error.as_deref().unwrap().contains("Read-only"));
    send(
        &mut s,
        DbMsg::RunFileLoaded {
            id,
            database: "shop".into(),
            schema: String::new(),
            result: Ok(sql_file(text)),
        },
    );
    draft(&mut s).run_typed = "shop".into();
    assert!(jobs(&send(&mut s, DbMsg::RunFileRun(id))).is_empty());
}

#[test]
fn a_zip_with_several_files_asks_which() {
    use crate::db_dump::ZipFor;
    let mut s = state();
    let id = connected(&mut s, Engine::MySql, &["shop"]);
    let ask = |s: &mut State| {
        send(
            s,
            DbMsg::ZipChoose {
                id,
                purpose: ZipFor::RunFile {
                    database: "shop".into(),
                    schema: String::new(),
                },
                path: "backup.zip".into(),
                entries: vec!["shop.sql".into(), "crm.sql".into()],
            },
        )
    };
    ask(&mut s);
    assert_eq!(session(&s).zip_choice.as_ref().unwrap().entries.len(), 2);
    assert!(send(&mut s, DbMsg::ZipPick { id, entry: None }).is_empty());
    assert!(session(&s).zip_choice.is_none());
    ask(&mut s);
    let fx = send(
        &mut s,
        DbMsg::ZipPick {
            id,
            entry: Some("crm.sql".into()),
        },
    );
    assert!(matches!(
        &fx[..],
        [DbEffect::PickRunFile { path: Some(p), entry: Some(e), .. }]
            if p.to_str() == Some("backup.zip") && e == "crm.sql"
    ));
}
