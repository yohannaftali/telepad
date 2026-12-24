//! File windows: listings, transfers, archives, previews, the editor's files.

mod archive;
mod connection;
mod copies;
mod look;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self};
use std::thread;
use std::time::Duration;

use telepad_app::Msg;
use telepad_app::editor::EdMsg;
use telepad_app::files::{FileOp, FmEffect, FmId, FmMsg, Mode, Side};
use telepad_core::collector::SshSettings;
use telepad_core::files::error::FileError;
use telepad_core::files::sftp::SftpError;
use telepad_core::history;

use crate::Runtime;
use crate::dialog::Pick;
use crate::file_workers::{
    Extra, FileJob, FileWorker, FmOpOut, PreviewJob, PreviewWorker, ThumbWorker, archive_dir,
    archive_end, clipboard_paths, open_remote, preview_job, progress, restart, run_file_op,
    scan_usage, verify_copies,
};
use crate::history_log::{HistCmd, HistReply};

impl Runtime {
    pub(crate) fn run_files(&mut self, e: FmEffect) -> Option<Msg> {
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
            FmEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            FmEffect::LoadHistory { id, alias } => {
                self.history_load(history::Scope::Files(alias), HistReply::Files(id))
            }
            FmEffect::ClearHistory { alias } => {
                self.history_send(HistCmd::Clear(history::Scope::Files(alias)))
            }
            FmEffect::ExportHistory(entries) => {
                self.history_export(entries, "telepad-file-history.csv")
            }
            e @ (FmEffect::Preview { .. }
            | FmEffect::Search { .. }
            | FmEffect::Thumbs { .. }
            | FmEffect::Sizes { .. }
            | FmEffect::Usage { .. }
            | FmEffect::UsageCancel(..)
            | FmEffect::Checksum { .. }
            | FmEffect::ChecksumCancel(..)
            | FmEffect::SearchCancel(..)
            | FmEffect::PreviewCancel(..)) => self.file_look(e),
            e @ (FmEffect::ArchiveOpen { .. }
            | FmEffect::ArchivePlan { .. }
            | FmEffect::ArchiveExtract { .. }
            | FmEffect::Compress { .. }
            | FmEffect::ArchiveCancel(..)) => self.file_archive(e),
            FmEffect::PickFolder { id, side } => {
                let ask = rfd::AsyncFileDialog::new().set_title("Extract to");
                self.pick(Pick::Folder, ask, move |_, path| {
                    let dest = path.map(|p| p.display().to_string());
                    Some(fm(FmMsg::ArchivePicked { id, side, dest }))
                })
            }
            FmEffect::OpenFile(path) => telepad_core::platform::open_file(Path::new(&path))
                .err()
                .map(Msg::Notice),
            FmEffect::Reveal(path) => telepad_core::platform::reveal(Path::new(&path))
                .err()
                .map(Msg::Notice),
            FmEffect::OpenFolder(path) => telepad_core::platform::open_folder(Path::new(&path))
                .err()
                .map(Msg::Notice),
            e @ FmEffect::Connect { .. } => self.file_connect(e),
            FmEffect::Browse { id, side, path } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::Browse(side, path)).err().map(|_| {
                    fm(FmMsg::Editor {
                        id,
                        msg: EdMsg::Browsed(Err("Not connected — click Retry".into())),
                    })
                }),
                None => None,
            },
            FmEffect::List { id, side, path } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::List(side, path)).err().map(|_| {
                    fm(FmMsg::Listed {
                        id,
                        side,
                        result: Err("Not connected — click Retry".into()),
                    })
                }),
                None => None,
            },
            e @ (FmEffect::Plan { .. }
            | FmEffect::Run { .. }
            | FmEffect::PlanBetween { .. }
            | FmEffect::RunBetween { .. }) => self.file_copy(e),
            FmEffect::ReadClipboard { id, side } => {
                let (mut files, mut text) = (Vec::new(), String::new());
                if let Ok(mut c) = arboard::Clipboard::new() {
                    files = c.get().file_list().unwrap_or_default();
                    text = c.get_text().unwrap_or_default();
                }
                let files: Vec<String> = if files.is_empty() {
                    clipboard_paths(&text)
                } else {
                    files.iter().map(|p| p.display().to_string()).collect()
                };
                Some(fm(FmMsg::Pasted {
                    id,
                    side,
                    files,
                    text,
                }))
            }
            e @ (FmEffect::Scp { .. }
            | FmEffect::Rsync { .. }
            | FmEffect::Cancel { .. }
            | FmEffect::Pause { .. }
            | FmEffect::Notify { .. }
            | FmEffect::SyncPlan { .. }) => self.file_copy_other(e),
            FmEffect::Op { id, side, op } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::Op(side, op)).err().map(|_| {
                    fm(FmMsg::OpDone {
                        id,
                        side,
                        result: Err("Not connected — click Retry".into()),
                    })
                }),
                None => None,
            },
            FmEffect::Load {
                id,
                tab,
                side,
                path,
                load,
                charset,
            } => self.files.get(&id).and_then(|w| {
                w.jobs
                        .send(FileJob::Load {
                            tab,
                            side,
                            path,
                            load,
                            charset,
                        })
                        .err()
                        .map(|_| {
                            fm(FmMsg::Editor {
                                id,
                                msg: EdMsg::Loaded {
                                    tab,
                                    load,
                                    result: Err(
                                        "Not connected — click Retry in the file window".into()
                                    ),
                                },
                            })
                        })
            }),
            FmEffect::Save {
                id,
                tab,
                side,
                path,
                bytes,
                expect,
            } => self.files.get(&id).and_then(|w| {
                w.jobs
                    .send(FileJob::Save {
                        tab,
                        side,
                        path,
                        bytes,
                        expect,
                    })
                    .err()
                    .map(|_| {
                        fm(FmMsg::Editor {
                            id,
                            msg: EdMsg::Saved {
                                tab,
                                result: Err(telepad_core::files::edit::SaveError::Failed(
                                    "Not connected — click Retry in the file window".into(),
                                )),
                            },
                        })
                    })
            }),
            FmEffect::CopyText(text) => {
                let n = text.lines().count();
                // Straight to the OS clipboard, whatever the window does.
                if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    return Some(Msg::Notice(format!("Could not copy: {e}")));
                }
                Some(Msg::Notice(if n > 1 {
                    format!("{n} paths copied to clipboard")
                } else {
                    "Path copied to clipboard".into()
                }))
            }
            FmEffect::Close(id) => {
                if let Some(w) = self.files.remove(&id) {
                    if let Some(c) = &w.archive {
                        c.store(true, Ordering::Relaxed);
                    }
                    let dir = archive_dir(id);
                    // After the worker saw the cancel.
                    thread::spawn(move || {
                        thread::sleep(std::time::Duration::from_secs(2));
                        let _ = std::fs::remove_dir_all(dir);
                    });
                    w.stop.store(true, Ordering::Relaxed);
                    for c in w.cancels.values() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
                None
            }
            FmEffect::SavePaths {
                alias,
                local,
                remote,
            } => self
                .with_store(|s| s.set_files_paths(&alias, &local, &remote))
                .err()
                .map(Msg::Notice),
            FmEffect::SavePlaces { alias, places } => self
                .with_store(|s| s.set_files_places(&alias, &places))
                .err()
                .map(Msg::Notice),
            FmEffect::SaveOptions { alias, opts } => self
                .with_store(|s| s.set_files_options(&alias, &opts.to_setting()))
                .err()
                .map(Msg::Notice),
        }
    }

    /// ssh settings, a cancel flag and the host for one transfer.
    /// [`Self::transfer_setup`] with a new cancel flag: a Retry starts without
    /// the Cancel of the attempt before it.
    pub(crate) fn new_attempt(
        &mut self,
        id: FmId,
        tid: u64,
    ) -> Option<(
        SshSettings,
        Arc<AtomicBool>,
        telepad_core::config::HostEntry,
    )> {
        self.files.get_mut(&id)?.cancels.remove(&tid);
        self.transfer_setup(id, tid)
    }

    pub(crate) fn transfer_setup(
        &mut self,
        id: FmId,
        tid: u64,
    ) -> Option<(
        SshSettings,
        Arc<AtomicBool>,
        telepad_core::config::HostEntry,
    )> {
        let ssh = self.ssh.clone()?;
        let w = self.files.get_mut(&id)?;
        let flag = w
            .cancels
            .entry(tid)
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone();
        Some((ssh, flag, w.host.clone()))
    }

    /// The pause flag of a transfer (#256), clear when it starts.
    pub(crate) fn pause_flag(&mut self, id: FmId, tid: u64) -> Arc<AtomicBool> {
        let p = Arc::new(AtomicBool::new(false));
        if let Some(w) = self.files.get_mut(&id) {
            w.pauses.insert(tid, p.clone());
        }
        p
    }
}
