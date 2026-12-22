//! `update.db`: strategy and last known facts; the ping rounds.

use std::path::Path;
use std::sync::mpsc::{self};
use std::thread;
use std::time::Duration;

use telepad_app::{Msg, PingJob};
use telepad_core::collector::{Reach, reach};
use telepad_core::store;
use telepad_core::strategy::{self, Strategy, UpdateDb};

use crate::Runtime;
use crate::{WORKERS, unix_now};

/// Work for the `update.db` thread (#122).
pub(crate) enum StrategyCmd {
    Save(Strategy),
    Facts(Box<strategy::Facts>),
    Prune(Vec<String>),
    HostPaused(String, bool),
    /// Security baseline approvals (#237), stamped when written.
    Approve(String, Vec<telepad_core::security::baseline::Item>),
    /// Last result of a daily security job: alias, kind, JSON.
    SecJob(String, String, String),
    /// A renamed host keeps its baseline: old, new.
    SecRename(String, String),
}

/// Ping every host (no SSH), [`WORKERS`] at a time; (alias, ms or no reply).
/// Ping round (#122); hosts marked `port` (down at the last look) also get the
/// TCP check of their SSH port when ping stays silent (#125).
pub(crate) fn ping_all(hosts: &[PingJob]) -> Vec<(String, Reach)> {
    let mut out = Vec::with_capacity(hosts.len());
    for chunk in hosts.chunks(WORKERS) {
        thread::scope(|s| {
            let running: Vec<_> = chunk
                .iter()
                .map(|j| {
                    (
                        j.host.alias.clone(),
                        s.spawn(move || reach(&j.host, j.port, Duration::from_secs(3))),
                    )
                })
                .collect();
            for (alias, t) in running {
                out.push((alias, t.join().unwrap_or(Reach::Silent)));
            }
        });
    }
    out
}

impl Runtime {
    /// Open `update.db` (#122), read the strategy and the last known facts,
    /// and start its writer thread.
    pub(crate) fn open_strategy(
        &mut self,
        db: &Path,
        cli: Option<&str>,
    ) -> Result<strategy::Loaded, String> {
        let path = strategy::strategy_path(db, cli);
        let u = UpdateDb::open(&path).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(u.permission_warning().map(str::to_string));
        let loaded = u.load(unix_now()).map_err(|e| e.to_string())?;
        let (stx, srx) = mpsc::channel::<StrategyCmd>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            let mut failed = false;
            while let Ok(cmd) = srx.recv() {
                let r = match cmd {
                    StrategyCmd::Save(s) => u.save_strategy(&s),
                    StrategyCmd::Facts(f) => u.save_facts(&f, unix_now()),
                    StrategyCmd::Prune(keep) => u.prune(&keep),
                    StrategyCmd::HostPaused(alias, paused) => u.set_host_paused(&alias, paused),
                    StrategyCmd::Approve(alias, items) => u.approve(&alias, &items, unix_now()),
                    StrategyCmd::SecJob(alias, kind, json) => {
                        u.save_job(&alias, &kind, &json, unix_now())
                    }
                    StrategyCmd::SecRename(old, new) => u.rename_security(&old, &new),
                };
                // Said once: the same problem would repeat on every collection.
                if let Err(e) = r
                    && !failed
                {
                    failed = true;
                    let _ = tx.send(Msg::Notice(format!("Cannot write update.db: {e}")));
                    win.repaint();
                }
            }
        });
        self.strategy = Some((stx, handle));
        Ok(loaded)
    }

    pub(crate) fn strategy_send(&self, cmd: StrategyCmd) -> Option<Msg> {
        let (tx, _) = self.strategy.as_ref()?;
        tx.send(cmd)
            .err()
            .map(|_| Msg::Notice("update.db is not open".into()))
    }

    /// On exit: wait until the `update.db` thread wrote everything sent to it.
    pub fn flush_strategy(&mut self) {
        if let Some((tx, handle)) = self.strategy.take() {
            drop(tx);
            let _ = handle.join();
        }
    }
}
