//! `preference.db`: named workspaces and their writer thread.

use std::path::Path;
use std::sync::mpsc::{self};
use std::thread;

use telepad_app::Msg;
use telepad_core::prefs::{self, Prefs, WorkspacePrefs};
use telepad_core::store;

use crate::Runtime;

impl Runtime {
    /// Close every database connection and its SSH tunnel (app exit).
    /// Open `preference.db`, bring in the old `ui_workspace` layout once,
    /// read the workspaces and start its writer thread.
    pub(crate) fn open_prefs(
        &mut self,
        db: &Path,
        cli: Option<&str>,
        store: &store::Store,
    ) -> Result<WorkspacePrefs, String> {
        let path = prefs::prefs_path(db, cli);
        let p = Prefs::open(&path).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(p.permission_warning().map(str::to_string));
        let legacy = store.ui_prefs().map(|u| u.workspace).unwrap_or_default();
        p.import_legacy(&legacy).map_err(|e| e.to_string())?;
        let loaded = p.load().map_err(|e| e.to_string())?;
        let (wtx, wrx) = mpsc::channel::<WorkspacePrefs>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            while let Ok(mut next) = wrx.recv() {
                // Only the newest state matters.
                while let Ok(newer) = wrx.try_recv() {
                    next = newer;
                }
                if let Err(e) = p.save(&next) {
                    let _ = tx.send(Msg::PrefsSaved(Err(e.to_string())));
                    win.repaint();
                }
            }
        });
        self.prefs = Some((wtx, handle));
        Ok(loaded)
    }

    /// On exit: write workspaces that are still waiting for the autosave,
    /// and wait for the writer.
    pub fn flush_prefs(&mut self, m: &telepad_app::Model) {
        if let Some((w, handle)) = self.prefs.take() {
            if m.prefs_dirty && m.prefs_ok {
                let _ = w.send(m.wss.clone());
            }
            drop(w);
            let _ = handle.join();
        }
    }
}
