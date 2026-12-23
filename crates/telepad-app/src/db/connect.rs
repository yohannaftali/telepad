//! Connection of a database window, its SQL log.

use super::*;

/// Connect, saved connection, SQL log.
pub(super) fn connect(
    s: &mut DbSession,
    d: &mut DbDraft,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    connect_now: &mut bool,
    fx: &mut Vec<DbEffect>,
    msg: DbMsg,
) {
    let id = s.id;
    let engine = s.engine();
    match msg {
        DbMsg::LogLoaded { result, .. } => match result {
            Ok(mut v) => {
                // Entries of this session written meanwhile stay after them.
                v.extend(s.log.drain(..).filter(|e| e.at.is_none()));
                s.log = v;
            }
            Err(e) => s.notice = Some(format!("SQL log not available: {e}")),
        },
        DbMsg::LogClear(_) => {
            d.log_clear = false;
            s.log.clear();
            fx.push(DbEffect::ClearLog {
                key: s.target.key(),
            });
        }
        DbMsg::LogExport(_) => {
            let shown: Vec<_> = s
                .log
                .iter()
                .filter(|e| log_matches(e, &d.log_filter))
                .cloned()
                .collect();
            fx.push(DbEffect::ExportLog(shown));
        }
        DbMsg::Loaded {
            profile,
            store,
            saved_password,
            ..
        } => {
            s.saved_password = saved_password && store.is_ok();
            if let Some(p) = profile {
                d.user = p.user;
                d.database = p.database;
                d.save_password = p.save_password && store.is_ok();
                s.read_only = p.read_only;
            }
            if let Some((db, _)) = s.restore.as_ref().filter(|(db, _)| !db.is_empty()) {
                d.database = db.clone();
            }
            s.store = Some(store);
            if std::mem::take(&mut s.auto_connect) && s.saved_password && d.save_password {
                *connect_now = true;
            }
        }
        DbMsg::EnvUser { user, .. } => {
            if let Some(u) = user
                && d.user == engine.default_user()
                && !s.saved_password
            {
                d.user = u;
            }
        }
        DbMsg::Connect(_) => {
            if s.status != DbStatus::Login {
                return;
            }
            let Some(host) = host_entry(&s.target.host) else {
                s.error = Some(format!(
                    "Host {} is not in the inventory any more",
                    s.target.host
                ));
                return;
            };
            let password = std::mem::take(&mut d.password);
            let save = d.save_password && s.store.as_ref().is_some_and(Result::is_ok);
            s.status = DbStatus::Connecting;
            s.error = None;
            fx.push(DbEffect::Connect {
                id,
                target: s.target.clone(),
                host,
                use_saved_password: password.is_empty() && s.saved_password && save,
                login: Login {
                    user: d.user.trim().to_string(),
                    password,
                    database: d.database.trim().to_string(),
                },
                profile: Profile {
                    key: s.target.key(),
                    user: d.user.trim().to_string(),
                    database: d.database.trim().to_string(),
                    save_password: save,
                    read_only: s.read_only,
                },
            });
        }
        DbMsg::Connected { result, .. } => match result {
            Ok(info) => {
                s.status = DbStatus::Ready;
                s.version = info.version;
                s.saved_password = d.save_password;
                fx.push(DbEffect::SaveProfile(Profile {
                    key: s.target.key(),
                    user: d.user.trim().to_string(),
                    database: d.database.trim().to_string(),
                    save_password: d.save_password,
                    read_only: s.read_only,
                }));
                s.databases = info
                    .databases
                    .into_iter()
                    .map(|info| DbNode {
                        info,
                        ..Default::default()
                    })
                    .collect();
                s.tab = DbTab::Host;
                let db = d.database.trim().to_string();
                if s.node(&db).is_some() {
                    select_database(s, &db, fx);
                }
            }
            Err(e) => {
                s.status = DbStatus::Login;
                s.error = Some(e);
            }
        },
        DbMsg::Reconnect(_) => {
            fx.push(DbEffect::Close(id));
            let keep = std::mem::take(s);
            *s = DbSession {
                id,
                target: keep.target,
                store: keep.store,
                saved_password: keep.saved_password,
                read_only: keep.read_only,
                queries: keep.queries,
                query_tab: keep.query_tab,
                ..Default::default()
            };
            for q in &mut s.queries {
                q.running = false;
            }
        }
        DbMsg::Forget(_) => fx.push(DbEffect::Forget {
            id,
            key: s.target.key(),
        }),
        DbMsg::Forgotten { result, .. } => match result {
            Ok(()) => {
                s.saved_password = false;
                d.save_password = false;
                d.user = engine.default_user().into();
                d.database.clear();
                s.notice = Some("Saved connection and password removed".into());
            }
            Err(e) => s.error = Some(e),
        },
        DbMsg::SetReadOnly(_, on) => {
            if s.status == DbStatus::Ready {
                job(fx, id, DbJob::ReadOnly(on));
            } else {
                s.read_only = on;
            }
        }
        DbMsg::ReadOnlySet { on, result, .. } => match result {
            Ok(()) => {
                s.read_only = on;
                s.notice = Some(if on {
                    "Read-only: the server refuses changes from this window".into()
                } else {
                    "Editable".into()
                });
                fx.push(DbEffect::SaveProfile(Profile {
                    key: s.target.key(),
                    user: d.user.trim().to_string(),
                    database: d.database.trim().to_string(),
                    save_password: s.saved_password,
                    read_only: on,
                }));
            }
            Err(e) => s.error = Some(e),
        },
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
