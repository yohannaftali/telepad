//! Config page: export, import and apply of all settings.

use std::path::Path;
use std::thread;

use telepad_app::Msg;
use telepad_app::config::Applied;
use telepad_core::config;
use telepad_core::config_bundle::{self, Paths, TelepadConfig};
use telepad_core::history;
use telepad_core::store;

use crate::Runtime;
use crate::dialog::Pick;
use crate::unix_now;

pub(crate) fn export(inv: &config::Inventory, path: &Path) -> Result<usize, String> {
    let json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let text = if json {
        store::export_json(inv).map_err(|e| e.to_string())?
    } else {
        config::to_ssh_config(inv)
    };
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(inv.hosts.len())
}

/// Back up, then write an import, with connections of its own (#313: runs on
/// a worker thread). The history comes first: it goes in whole or not at all,
/// so an error there leaves the settings as they were.
fn apply(
    paths: &Paths,
    ssh_config: &Path,
    config: &TelepadConfig,
    mode: store::ImportMode,
    entries: &[history::Entry],
) -> Result<Box<Applied>, String> {
    let now = unix_now();
    let backups = config_bundle::backup(paths, !entries.is_empty(), now)?;
    let history_added = if entries.is_empty() {
        0
    } else {
        history::History::open(&paths.history, now)
            .and_then(|h| h.add_missing(entries, now))
            .map_err(|e| format!("history: {e}"))?
    };
    let mut db = store::Store::open(&paths.db).map_err(|e| e.to_string())?;
    config_bundle::apply_store(&mut db, paths, config, mode)?;
    db.write_ssh_config(ssh_config).map_err(|e| e.to_string())?;
    Ok(Box::new(Applied {
        backups,
        ui_prefs: db.ui_prefs().unwrap_or_default(),
        update_config: db.update_config().map_err(|e| e.to_string())?,
        history_added,
        places: config_bundle::places(config),
        notes: config_bundle::after_import_notes(config),
    }))
}

impl Runtime {
    /// Config page (#226): read the files, export / import a zip, apply.
    pub(crate) fn run_config(&mut self, e: telepad_app::config::CfgEffect) -> Option<Msg> {
        use telepad_app::config::{CfgEffect, CfgMsg, Read};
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
                let r =
                    cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused).and_then(|c| {
                        Ok(Box::new(Read {
                            files: cb::files(&paths),
                            json: cb::to_json(&c),
                            config: c,
                            unnamed: ws.store.checked_hosts().map_err(|e| e.to_string())?.1,
                        }))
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
                let now = unix_now();
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Export all settings")
                    .set_file_name(cb::zip_name(now))
                    .add_filter("Telepad config (zip)", &["zip"]);
                self.pick(Pick::Save, ask, move |rt, path| {
                    let done = |r| Msg::Config(CfgMsg::Exported(r));
                    let Some(path) = path else {
                        return Some(done(Ok(None)));
                    };
                    let ws = rt.ws.as_ref()?;
                    let c = match cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused) {
                        Ok(c) => c,
                        Err(e) => return Some(done(Err(e))),
                    };
                    // History can be large: read and zip off the UI thread.
                    rt.background(
                        move |e| done(Err(e)),
                        move || {
                            let zip = || {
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
                                Ok(Some(path.clone()))
                            };
                            done(zip())
                        },
                    );
                    None
                })
            }
            CfgEffect::PickImport => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Import settings (Telepad config zip)")
                    .add_filter("Telepad config (zip)", &["zip"]);
                self.pick(Pick::File, ask, |rt, path| {
                    let Some(p) = path else {
                        return Some(Msg::Config(CfgMsg::ImportRead(Ok(None))));
                    };
                    rt.background(
                        |e| Msg::Config(CfgMsg::ImportRead(Err(e))),
                        move || {
                            let r = cb::read_zip(&p).map(|b| Some((p, Box::new(b))));
                            Msg::Config(CfgMsg::ImportRead(r))
                        },
                    );
                    None
                })
            }
            CfgEffect::Apply {
                config,
                mode,
                history: entries,
            } => {
                let ssh_config = self.ws.as_ref()?.ssh_config.clone();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.applying = Some(thread::spawn(move || {
                    let r = telepad_core::caught(|| {
                        apply(&paths, &ssh_config, &config, mode, &entries)
                    });
                    let _ = tx.send(Msg::Config(CfgMsg::Applied(r)));
                    win.repaint();
                }));
                None
            }
        }
    }
}
