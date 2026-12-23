//! Changes that wait for Apply.

use super::*;

/// Collect, change and undo pending changes.
pub(super) fn pending(hs: &mut HostSync, d: &mut HostSyncDraft, db: &[HostEntry], msg: HsMsg) {
    match msg {
        HsMsg::ToConfig(aliases) => {
            for a in &aliases {
                if let Err(e) = to_config(hs, db, a) {
                    hs.error = Some(e);
                }
            }
        }
        HsMsg::ToTelepad(aliases) => {
            for a in &aliases {
                to_telepad(hs, a);
            }
        }
        HsMsg::Delete { side, aliases } => {
            for a in aliases {
                match side {
                    Side::Telepad => {
                        if db.iter().any(|h| h.alias == a) {
                            hs.telepad.insert(a, Pending::Delete);
                        } else {
                            hs.telepad.remove(&a);
                        }
                    }
                    Side::Config => {
                        if hs
                            .file
                            .as_ref()
                            .is_some_and(|f| f.hosts().iter().any(|h| h.alias == a))
                        {
                            hs.config.insert(a, Pending::Delete);
                        } else {
                            hs.config.remove(&a);
                        }
                    }
                }
            }
        }
        HsMsg::Bulk { from, mode } => {
            let rows = hs.rows.clone();
            for r in &rows {
                let (src, dst) = match from {
                    Side::Telepad => (&r.db, &r.cfg),
                    Side::Config => (&r.cfg, &r.db),
                };
                match (src, dst) {
                    (Some(_), _) if r.state != RowState::Same => match from {
                        Side::Telepad => {
                            if !r.cfg_read_only {
                                let _ = to_config(hs, db, &r.alias);
                            }
                        }
                        Side::Config => to_telepad(hs, &r.alias),
                    },
                    (None, Some(_)) if mode == Mode::Replace && !r.cfg_read_only => match from {
                        Side::Telepad => {
                            hs.config.insert(r.alias.clone(), Pending::Delete);
                        }
                        Side::Config => {
                            hs.telepad.insert(r.alias.clone(), Pending::Delete);
                        }
                    },
                    _ => {}
                }
            }
            hs.conflicts.clear();
        }
        HsMsg::Sync => {
            let rows = hs.rows.clone();
            for r in &rows {
                match r.state {
                    RowState::OnlyTelepad if !r.cfg_read_only => {
                        let _ = to_config(hs, db, &r.alias);
                    }
                    RowState::OnlyConfig => to_telepad(hs, &r.alias),
                    RowState::Different => {
                        hs.conflicts.insert(r.alias.clone());
                    }
                    _ => {}
                }
            }
        }
        HsMsg::Undo(aliases) => {
            for a in &aliases {
                hs.telepad.remove(a);
                hs.config.remove(a);
                hs.conflicts.remove(a);
                // A renamed Telepad host is pending under its old alias.
                hs.telepad
                    .retain(|_, p| !matches!(p, Pending::Upsert(h) if &h.alias == a));
            }
        }
        HsMsg::Discard => {
            hs.telepad.clear();
            hs.config.clear();
            hs.conflicts.clear();
            hs.preview = None;
            hs.error = None;
        }
        HsMsg::Edit { side, alias } => {
            let h = match side {
                Side::Telepad => db_entry(db, hs, &alias),
                Side::Config => cfg_entry(hs, &alias),
            };
            d.form = Some(HostForm::from_entry(side, h.as_ref()));
        }
        HsMsg::Add(side) => {
            let mut f = HostForm::from_entry(side, None);
            f.port = "22".into();
            d.form = Some(f);
        }
        HsMsg::FormCancel => d.form = None,
        HsMsg::FormSave => {
            let Some(form) = d.form.as_mut() else {
                return;
            };
            let entry = match form.entry() {
                Ok(e) => e,
                Err(e) => {
                    form.error = Some(e);
                    return;
                }
            };
            let side = form.side.unwrap_or(Side::Telepad);
            let exists = match side {
                Side::Telepad => db_entry(db, hs, &entry.alias).is_some(),
                Side::Config => cfg_entry(hs, &entry.alias).is_some(),
            };
            if exists && form.original.as_deref() != Some(entry.alias.as_str()) {
                form.error = Some(format!(
                    "{} already exists in {}",
                    entry.alias,
                    side.title()
                ));
                return;
            }
            match side {
                Side::Telepad => {
                    // Key by the alias the host has in the database, so a rename
                    // updates the same row.
                    let key = form
                        .original
                        .as_ref()
                        .and_then(|o| {
                            hs.telepad
                                .iter()
                                .find(|(_, p)| matches!(p, Pending::Upsert(h) if &h.alias == o))
                                .map(|(k, _)| k.clone())
                                .or_else(|| Some(o.clone()))
                        })
                        .unwrap_or_else(|| entry.alias.to_string());
                    hs.telepad.insert(key, Pending::Upsert(Box::new(entry)));
                }
                Side::Config => {
                    if hs
                        .file
                        .as_ref()
                        .is_some_and(|f| f.shared_aliases().contains(entry.alias.as_str()))
                    {
                        form.error = Some(format!(
                            "{} is on a shared Host line in the config; change it there by hand",
                            entry.alias
                        ));
                        return;
                    }
                    if let Some(o) = form.original.as_ref().filter(|o| **o != entry.alias) {
                        if hs
                            .file
                            .as_ref()
                            .is_some_and(|f| f.hosts().iter().any(|h| &h.alias == o))
                        {
                            hs.config.insert(o.clone(), Pending::Delete);
                        } else {
                            hs.config.remove(o);
                        }
                    }
                    hs.config
                        .insert(entry.alias.to_string(), Pending::Upsert(Box::new(entry)));
                }
            }
            d.form = None;
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
