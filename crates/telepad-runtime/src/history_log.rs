//! `history.db`: its one writer and reader thread.

use std::path::Path;
use std::sync::mpsc::{self};
use std::thread;

use telepad_app::Msg;
use telepad_app::db::{DbId, DbMsg};
use telepad_app::files::{FmId, FmMsg};
use telepad_core::history;
use telepad_core::store;

use crate::Runtime;
use crate::dialog::Pick;
use crate::unix_now;

/// Work for the `history.db` thread (#100).
pub(crate) enum HistCmd {
    Add(Box<history::Entry>),
    Load(history::Scope, HistReply),
    Clear(history::Scope),
}

/// Which window gets the entries it asked for.
pub(crate) enum HistReply {
    Files(FmId),
    Db(DbId),
}

impl Runtime {
    /// Open `history.db` (trimmed to 90 days / 50 000 entries) and start
    /// its thread.
    pub(crate) fn open_history(&mut self, db: &Path, cli: Option<&str>) -> Result<(), String> {
        let path = history::history_path(db, cli);
        let h = history::History::open(&path, unix_now()).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(h.permission_warning().map(str::to_string));
        let (htx, hrx) = mpsc::channel::<HistCmd>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            let mut failed = false;
            while let Ok(cmd) = hrx.recv() {
                match cmd {
                    HistCmd::Add(e) => {
                        if let Err(e) = h.add(&e, unix_now())
                            && !failed
                        {
                            failed = true;
                            let _ = tx.send(Msg::Notice(format!("Cannot write the history: {e}")));
                            win.repaint();
                        }
                    }
                    HistCmd::Load(scope, reply) => {
                        let result = h
                            .list(&scope, history::LOAD_LIMIT)
                            .map_err(|e| e.to_string());
                        let msg = match reply {
                            HistReply::Files(id) => Msg::Files(FmMsg::HistoryLoaded { id, result }),
                            HistReply::Db(id) => Msg::Db(DbMsg::LogLoaded { id, result }),
                        };
                        let _ = tx.send(msg);
                        win.repaint();
                    }
                    HistCmd::Clear(scope) => {
                        if let Err(e) = h.clear(&scope) {
                            let _ = tx.send(Msg::Notice(format!("Cannot clear the history: {e}")));
                            win.repaint();
                        }
                    }
                }
            }
        });
        self.history = Some((htx, handle));
        Ok(())
    }

    pub(crate) fn history_send(&self, cmd: HistCmd) -> Option<Msg> {
        let (tx, _) = self.history.as_ref()?;
        let _ = tx.send(cmd);
        None
    }

    /// Ask for a window's history; without `history.db` the window says so.
    pub(crate) fn history_load(&self, scope: history::Scope, reply: HistReply) -> Option<Msg> {
        if self.history.is_some() {
            return self.history_send(HistCmd::Load(scope, reply));
        }
        let result = Err("history.db is not open".to_string());
        Some(match reply {
            HistReply::Files(id) => Msg::Files(FmMsg::HistoryLoaded { id, result }),
            HistReply::Db(id) => Msg::Db(DbMsg::LogLoaded { id, result }),
        })
    }

    /// Save history entries as CSV where the user says (native dialog).
    pub(crate) fn history_export(
        &mut self,
        entries: Vec<history::Entry>,
        name: &str,
    ) -> Option<Msg> {
        let ask = rfd::AsyncFileDialog::new()
            .set_title("Export history")
            .set_file_name(name)
            .add_filter("CSV", &["csv"]);
        self.pick(Pick::Save, ask, |rt, path| {
            let path = path?;
            rt.background(Msg::Notice, move || {
                Msg::Notice(match std::fs::write(&path, history::to_csv(&entries)) {
                    Ok(()) => format!("{} entries written to {}", entries.len(), path.display()),
                    Err(e) => format!("Cannot write {}: {e}", path.display()),
                })
            });
            None
        })
    }

    /// On exit: wait until the history thread wrote everything sent to it.
    pub fn flush_history(&mut self) {
        if let Some((tx, handle)) = self.history.take() {
            drop(tx);
            let _ = handle.join();
        }
    }
}
