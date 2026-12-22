//! Config page: export, import and apply of all settings.

use std::path::Path;
use std::thread;

use telepad_app::Msg;
use telepad_core::history;
use telepad_core::store;
use telepad_core::{Workspace, config};

use crate::Runtime;
use crate::unix_now;

pub(crate) fn export(ws: &Workspace, path: &Path) -> Result<usize, String> {
    let inv = ws.store.inventory().map_err(|e| e.to_string())?;
    let json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let text = if json {
        store::export_json(&inv).map_err(|e| e.to_string())?
    } else {
        config::to_ssh_config(&inv)
    };
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(inv.hosts.len())
}

impl Runtime {
    /// Portainers (#171): store changes here, tokens and reads on a thread
    /// (the read opens an SSH tunnel and only sends GET requests).
    /// Config page (#226): read the files, export / import a zip, apply.
    pub(crate) fn run_config(&mut self, e: telepad_app::config::CfgEffect) -> Option<Msg> {
        use telepad_app::config::{Applied, CfgEffect, CfgMsg, Read};
        use telepad_core::config_bundle as cb;
        let msg = |m: CfgMsg| Some(Msg::Config(m));
        let paths = self.paths.clone()?;
        match e {
            CfgEffect::Load {
                workspaces,
                strategy,
                paused,
            } => {
                let ws = self.ws.as_ref()?;
                let r = cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused).map(|c| {
                    Box::new(Read {
                        files: cb::files(&paths),
                        json: cb::to_json(&c),
                        config: c,
                    })
                });
                msg(CfgMsg::Loaded(r))
            }
            CfgEffect::ReadJson { json, base } => msg(CfgMsg::JsonRead(
                cb::parse(&json).map(|c| Box::new((c, cb::parse(&base).ok()))),
            )),
            CfgEffect::Export {
                workspaces,
                strategy,
                paused,
                history,
            } => {
                let ws = self.ws.as_ref()?;
                let now = unix_now();
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Export all settings")
                    .set_file_name(cb::zip_name(now))
                    .add_filter("Telepad config (zip)", &["zip"])
                    .save_file()
                else {
                    return msg(CfgMsg::Exported(Ok(None)));
                };
                let c = match cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused) {
                    Ok(c) => c,
                    Err(e) => return msg(CfgMsg::Exported(Err(e))),
                };
                // History can be large: read and zip off the UI thread.
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let r = (|| {
                        let h = if history {
                            Some(
                                history::History::open(&paths.history, now)
                                    .and_then(|h| h.all(cb::HISTORY_MAX))
                                    .map_err(|e| e.to_string())?,
                            )
                        } else {
                            None
                        };
                        cb::export_zip(&path, &paths, &c, h.as_deref(), now)?;
                        Ok(Some(path))
                    })();
                    let _ = tx.send(Msg::Config(CfgMsg::Exported(r)));
                    win.repaint();
                });
                None
            }
            CfgEffect::PickImport => {
                let path = rfd::FileDialog::new()
                    .set_title("Import settings (Telepad config zip)")
                    .add_filter("Telepad config (zip)", &["zip"])
                    .pick_file();
                let r = match path {
                    None => Ok(None),
                    Some(p) => cb::read_zip(&p).map(|b| Some((p, Box::new(b)))),
                };
                msg(CfgMsg::ImportRead(r))
            }
            CfgEffect::Apply {
                config,
                mode,
                history: entries,
            } => {
                let now = unix_now();
                let r = (|| {
                    let backups = cb::backup(&paths, !entries.is_empty(), now)?;
                    let ws = self.ws.as_mut().ok_or("telepad.db is not open")?;
                    cb::apply_store(&mut ws.store, &paths, &config, mode)?;
                    ws.sync_ssh_config()?;
                    let mut added = 0;
                    if !entries.is_empty() {
                        let h = history::History::open(&paths.history, now)
                            .map_err(|e| e.to_string())?;
                        for e in &entries {
                            if !h.contains(e).map_err(|e| e.to_string())? {
                                h.add(e, now).map_err(|e| e.to_string())?;
                                added += 1;
                            }
                        }
                    }
                    Ok::<_, String>(Box::new(Applied {
                        backups,
                        ui_prefs: ws.store.ui_prefs().unwrap_or_default(),
                        update_config: ws.store.update_config().map_err(|e| e.to_string())?,
                        history_added: added,
                        places: cb::places(&config),
                        notes: cb::after_import_notes(&config),
                    }))
                })();
                msg(CfgMsg::Applied(r))
            }
        }
    }
}
