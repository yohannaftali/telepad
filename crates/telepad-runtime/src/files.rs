//! File windows: listings, transfers, archives, previews, the editor's files.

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
use crate::file_workers::{
    Extra, FileJob, FileWorker, FmOpOut, PreviewJob, PreviewWorker, ThumbWorker, archive_dir,
    archive_end, clipboard_paths, open_remote, preview_job, progress, restart, run_file_op,
    scan_usage, verify_copies,
};
use crate::history_log::{HistCmd, HistReply};

impl Runtime {
    pub(crate) fn run_files(&mut self, e: FmEffect) -> Option<Msg> {
        use telepad_core::files::{
            self as cf, between, fallback, rsync as crsync, sftp::Sftp, transfer,
        };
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
                Self::history_export(&entries, "telepad-file-history.csv")
            }
            FmEffect::Preview {
                id,
                seq,
                side,
                path,
                name,
                is_dir,
                limit,
            } => {
                let ssh = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let w = self.files.get_mut(&id)?;
                let local = side == Side::Local || w.host.is_local();
                let host = w.host.clone();
                let pw = w.preview.get_or_insert_with(|| {
                    let (jobs, inbox) = mpsc::channel::<PreviewJob>();
                    let latest = Arc::new(std::sync::atomic::AtomicU64::new(0));
                    let l2 = latest.clone();
                    thread::spawn(move || {
                        let mut sftp = None;
                        for job in inbox {
                            if l2.load(Ordering::Relaxed) != job.seq {
                                continue;
                            }
                            let read = telepad_core::caught(|| {
                                Ok(preview_job(&job, &mut sftp, &ssh, &host, &l2))
                            });
                            let Some(r) = read.unwrap_or_else(|e| {
                                sftp = None;
                                Some(Err(e))
                            }) else {
                                continue;
                            };
                            if l2.load(Ordering::Relaxed) != job.seq {
                                continue;
                            }
                            let _ = tx.send(fm(FmMsg::Previewed {
                                id,
                                seq: job.seq,
                                result: r.map(Arc::new),
                            }));
                            win.repaint();
                        }
                    });
                    PreviewWorker { jobs, latest }
                });
                pw.latest.store(seq, Ordering::Relaxed);
                let job = PreviewJob {
                    seq,
                    local,
                    path,
                    name,
                    is_dir,
                    limit,
                };
                pw.jobs.send(job).err().map(|_| {
                    fm(FmMsg::Previewed {
                        id,
                        seq,
                        result: Err("Not connected — click Retry".into()),
                    })
                })
            }
            FmEffect::Search {
                id,
                seq,
                side,
                root,
                text,
            } => {
                use telepad_core::files::search::{self, Query};
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                if let Some(old) = w.search.take() {
                    old.store(true, Ordering::Relaxed);
                }
                let cancel = Arc::new(AtomicBool::new(false));
                w.search = Some(cancel.clone());
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::SearchDone {
                            id,
                            seq,
                            result: Err(e),
                        })
                    },
                    move || {
                        let send = |m: FmMsg| {
                            let _ = tx.send(fm(m));
                            win.repaint();
                        };
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        let result = Query::parse(&text, now).and_then(|q| {
                            let mut found = |hits| send(FmMsg::SearchFound { id, seq, hits });
                            if local {
                                Ok(search::local(&root, &q, &cancel, &mut found))
                            } else {
                                search::remote(&ssh, &host, &root, &q, &cancel, &mut found)
                            }
                        });
                        send(FmMsg::SearchDone { id, seq, result });
                    },
                );
                None
            }
            FmEffect::Thumbs { id, items } => {
                let ssh = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let w = self.files.get_mut(&id)?;
                let host = w.host.clone();
                let t =
                    (w.thumbs).get_or_insert_with(|| ThumbWorker::start(id, ssh, host, tx, win));
                if let Ok(mut q) = t.want.0.lock() {
                    q.items = items.into();
                }
                t.want.1.notify_all();
                None
            }
            FmEffect::Sizes {
                id,
                side,
                dir,
                names,
            } => {
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.sizes);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(Msg::Notice, move || {
                    for name in names {
                        let path = telepad_app::files::join(local, &dir, &name);
                        let r = scan_usage(&ssh, &host, local, &path, &cancel, &mut |_| {});
                        let partial = r.as_ref().is_ok_and(|s| s.partial());
                        let result = r.map(|s| s.root.total());
                        let _ = tx.send(fm(FmMsg::SizeDone {
                            id,
                            side,
                            dir: dir.clone(),
                            name,
                            result,
                            partial,
                        }));
                        win.repaint();
                    }
                });
                None
            }
            FmEffect::Usage {
                id,
                seq,
                side,
                root,
            } => {
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.usage);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::UsageDone {
                            id,
                            seq,
                            result: Err(e),
                        })
                    },
                    move || {
                        let mut progress = |items| {
                            let _ = tx.send(fm(FmMsg::UsageProgress { id, seq, items }));
                            win.repaint();
                        };
                        let result = scan_usage(&ssh, &host, local, &root, &cancel, &mut progress);
                        let _ = tx.send(fm(FmMsg::UsageDone { id, seq, result }));
                        win.repaint();
                    },
                );
                None
            }
            FmEffect::ArchiveOpen {
                id,
                side,
                path,
                size,
                then,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let (p2, t2) = (path.clone(), then.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::ArchiveOpened {
                            id,
                            side,
                            path: p2,
                            then: t2,
                            result: Err(e),
                        })
                    },
                    move || {
                        let send = |m: FmMsg| {
                            let _ = tx.send(fm(m));
                            win.repaint();
                        };
                        let result = (|| {
                            let copy = if local {
                                std::path::PathBuf::from(&path)
                            } else {
                                let dir = archive_dir(id);
                                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                                let n = std::fs::read_dir(&dir).map_or(0, |r| r.count());
                                let to = dir.join(format!("{n}.archive"));
                                let mut src = archive_end(&ssh, &host, false)?;
                                let mut f =
                                    std::fs::File::create(&to).map_err(|e| e.to_string())?;
                                let mut last = std::time::Instant::now();
                                src.get(&path, &mut f, &cancel, &mut |done| {
                                    if last.elapsed().as_millis() > 200 {
                                        send(FmMsg::ArchiveProgress { id, side, done });
                                        last = std::time::Instant::now();
                                    }
                                })?;
                                if cancel.load(Ordering::Relaxed) {
                                    let _ = std::fs::remove_file(&to);
                                    return Err("Cancelled".to_string());
                                }
                                let got = std::fs::metadata(&to).map_or(0, |m| m.len());
                                if got != size {
                                    return Err(format!("read {got} of {size} bytes"));
                                }
                                to
                            };
                            let ix = archive::index(&copy, &cancel, &mut |_| {})?;
                            Ok((copy.display().to_string(), Arc::new(ix)))
                        })();
                        send(FmMsg::ArchiveOpened {
                            id,
                            side,
                            path,
                            then,
                            result,
                        });
                    },
                );
                None
            }
            FmEffect::ArchivePlan { id, job } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let _ = restart(&mut w.archive);
                let host = w.host.clone();
                let local = job.to == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| fm(FmMsg::ArchivePlanned { id, result: Err(e) }),
                    move || {
                        let result = (|| {
                            let mut p = archive::plan(&job.index, &job.inside, &job.picked, local)?;
                            let mut dest = archive_end(&ssh, &host, local)?;
                            for f in &p.files {
                                let target = f
                                    .rel
                                    .split('/')
                                    .fold(job.dest.clone(), |acc, x| dest.join(&acc, x));
                                if let Some((size, mtime)) = dest.exists(&target) {
                                    p.existing.push((f.rel.clone(), size, mtime));
                                }
                            }
                            Ok(p)
                        })();
                        let _ = tx.send(fm(FmMsg::ArchivePlanned { id, result }));
                        win.repaint();
                    },
                );
                None
            }
            FmEffect::ArchiveExtract {
                id,
                job,
                plan,
                password,
                decision,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let side = job.to;
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::ArchiveDone {
                            id,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let file = std::path::PathBuf::from(&job.local);
                        let pw = password.as_ref().map(|p| p.expose());
                        let result = (|| -> Result<_, FileError> {
                            if let Some(pw) = pw
                                && plan.encrypted
                                && !archive::password_ok(&file, &job.index, pw)?
                            {
                                return Err(FileError::WrongPassword);
                            }
                            let mut dest = archive_end(&ssh, &host, local)?;
                            let mut last = std::time::Instant::now();
                            archive::extract(
                                &file,
                                &job.index,
                                &plan,
                                pw,
                                dest.as_mut(),
                                &job.dest,
                                decision,
                                &cancel,
                                &mut |done| {
                                    if last.elapsed().as_millis() > 200 {
                                        let _ =
                                            tx.send(fm(FmMsg::ArchiveProgress { id, side, done }));
                                        win.repaint();
                                        last = std::time::Instant::now();
                                    }
                                },
                            )
                        })();
                        drop(password);
                        let _ = tx.send(fm(FmMsg::ArchiveDone { id, result }));
                        win.repaint();
                    },
                );
                None
            }
            FmEffect::Compress {
                id,
                side,
                dir,
                names,
                name,
                format,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let n2 = name.clone();
                self.spawn(
                    move |e| {
                        fm(FmMsg::Compressed {
                            id,
                            side,
                            name: n2,
                            result: Err(e),
                        })
                    },
                    move || {
                        let result = (|| {
                            let mut src = archive_end(&ssh, &host, local)?;
                            let target = src.join(&dir, &name);
                            if src.exists(&target).is_some() {
                                return Err(format!("{name} already exists"));
                            }
                            let tmp = archive_dir(id);
                            std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
                            let packed = tmp.join("packing.archive");
                            let out = std::fs::File::create(&packed).map_err(|e| e.to_string())?;
                            let mut last = std::time::Instant::now();
                            let mut progress = |done| {
                                if last.elapsed().as_millis() > 200 {
                                    let _ = tx.send(fm(FmMsg::ArchiveProgress { id, side, done }));
                                    win.repaint();
                                    last = std::time::Instant::now();
                                }
                            };
                            let rep = archive::compress(
                                src.as_mut(),
                                &dir,
                                &names,
                                format,
                                out,
                                &tmp,
                                &cancel,
                                &mut progress,
                            );
                            let rep = match rep {
                                Ok(r) if !r.cancelled => r,
                                Ok(_) => {
                                    let _ = std::fs::remove_file(&packed);
                                    return Err("Cancelled".into());
                                }
                                Err(e) => {
                                    let _ = std::fs::remove_file(&packed);
                                    return Err(e);
                                }
                            };
                            // Into place through .telepad-part, never over a file.
                            let part = format!("{target}.telepad-part");
                            let mut f = std::fs::File::open(&packed).map_err(|e| e.to_string())?;
                            let put = src.put(&mut f, &part, None, &cancel, &mut |_| {});
                            drop(f);
                            let _ = std::fs::remove_file(&packed);
                            if let Err(e) = put {
                                let _ = src.remove(&part);
                                return Err(e);
                            }
                            if cancel.load(Ordering::Relaxed) || src.exists(&target).is_some() {
                                let _ = src.remove(&part);
                                return Err("Cancelled, or the name was taken meanwhile".into());
                            }
                            src.rename(&part, &target)?;
                            Ok(rep)
                        })();
                        let _ = tx.send(fm(FmMsg::Compressed {
                            id,
                            side,
                            name,
                            result,
                        }));
                        win.repaint();
                    },
                );
                None
            }
            FmEffect::ArchiveCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.archive.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::PickFolder { id, side } => {
                let dest = rfd::FileDialog::new()
                    .set_title("Extract to")
                    .pick_folder()
                    .map(|p| p.display().to_string());
                Some(fm(FmMsg::ArchivePicked { id, side, dest }))
            }
            FmEffect::UsageCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.usage.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Checksum { id, side, path } => {
                use telepad_core::files::{checksum, sftp::Sftp};
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.checksum);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let p2 = path.clone();
                self.spawn(
                    move |e| {
                        fm(FmMsg::Checksummed {
                            id,
                            path: p2,
                            result: Err(e),
                        })
                    },
                    move || {
                        let result = if local {
                            checksum::local(&path, &cancel, &mut |_| {})
                        } else {
                            checksum::remote(&ssh, &host, &path, &cancel).and_then(|r| match r {
                                Some(s) => Ok(s),
                                None => {
                                    let mut c = Sftp::connect(&ssh, &host).map_err(|e| {
                                        format!(
                                            "no sha256sum / md5sum on the host and SFTP failed: {e}"
                                        )
                                    })?;
                                    let mut h = checksum::Hasher::default();
                                    c.download(&path, &mut h, &cancel, &mut |_| {})?;
                                    if cancel.load(Ordering::Relaxed) {
                                        return Err("Cancelled".into());
                                    }
                                    Ok(h.finish("read over SFTP"))
                                }
                            })
                        };
                        let _ = tx.send(fm(FmMsg::Checksummed { id, path, result }));
                        win.repaint();
                    },
                );
                None
            }
            FmEffect::ChecksumCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.checksum.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::SearchCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.search.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::PreviewCancel(id) => {
                if let Some(pw) = self.files.get(&id).and_then(|w| w.preview.as_ref()) {
                    pw.latest.store(0, Ordering::Relaxed);
                }
                None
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
            FmEffect::Connect { id, host } => {
                let ssh = self.ssh.clone()?;
                let remembered = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.files_paths(&host.alias).ok().flatten());
                // Favorites and visited folders of both sides (#249).
                for alias in [telepad_core::config::LOCAL_ALIAS, &host.alias] {
                    if let Ok(places) = self.with_store(|s| s.files_places(alias)) {
                        let _ = self.tx.send(fm(FmMsg::PlacesLoaded {
                            alias: alias.to_string(),
                            places,
                        }));
                    }
                }
                // Transfer settings of this host (#131).
                if let Some(o) = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.files_options(&host.alias).ok().flatten())
                {
                    let _ = self.tx.send(fm(FmMsg::OptionsLoaded {
                        id,
                        opts: telepad_core::files::transfer::Options::from_setting(&o),
                    }));
                }
                let (jobs, inbox) = mpsc::channel::<FileJob>();
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = self.files.insert(
                    id,
                    FileWorker {
                        jobs,
                        cancels: HashMap::new(),
                        pauses: HashMap::new(),
                        extra: Default::default(),
                        stop: stop.clone(),
                        host: host.clone(),
                        preview: None,
                        thumbs: None,
                        search: None,
                        usage: None,
                        sizes: None,
                        checksum: None,
                        archive: None,
                    },
                ) {
                    old.stop.store(true, Ordering::Relaxed);
                    for c in old.cancels.values() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let (h2, s2) = (host.clone(), ssh.clone());
                let both_local = host.is_local();
                self.background(
                    move |e| fm(FmMsg::RsyncChecked { id, result: Err(e) }),
                    move || {
                        fm(FmMsg::RsyncChecked {
                            id,
                            result: if both_local {
                                Err("not used between two folders of this computer".into())
                            } else {
                                crsync::local_available()
                                    .and_then(|()| crsync::remote_available(&s2, &h2))
                            },
                        })
                    },
                );
                let home = telepad_core::files::local_home();
                self.spawn(
                    move |e| {
                        fm(FmMsg::Connected {
                            id,
                            result: Err(e),
                            local_home: home,
                        })
                    },
                    move || {
                        let send = |m: Msg| {
                            let _ = tx.send(m);
                            win.repaint();
                        };
                        let local_home = cf::local_home();
                        // SFTP first; hosts without an SFTP server get the sh / scp fallback.
                        let mut sftp = None;
                        let result = if both_local {
                            // My Computer (#129): this computer on both sides.
                            Ok((Mode::Local, local_home.clone(), remembered))
                        } else {
                            match Sftp::connect(&ssh, &host).and_then(|mut c| {
                                let home = c.realpath(".")?;
                                Ok((c, home))
                            }) {
                                Ok((c, home)) => {
                                    sftp = Some(c);
                                    Ok((Mode::Sftp, home, remembered))
                                }
                                Err(SftpError::NoServer) => fallback::list(&ssh, &host, "~")
                                    .map(|(home, _)| (Mode::Fallback, home, remembered)),
                                Err(e) => Err(e.to_string()),
                            }
                        };
                        let ok = result.is_ok();
                        send(fm(FmMsg::Connected {
                            id,
                            result,
                            local_home,
                        }));
                        if !ok {
                            return;
                        }
                        use telepad_core::files::{edit, text};
                        // Which computer a pane's job runs on: the right pane is
                        // this computer too for My Computer.
                        let on = |side: Side| if both_local { Side::Local } else { side };
                        for job in inbox {
                            let (side, path, browse) = match job {
                                FileJob::List(side, path) => (side, path, false),
                                FileJob::Browse(side, path) => (side, path, true),
                                FileJob::Load {
                                    tab,
                                    side,
                                    path,
                                    load,
                                    charset,
                                } => {
                                    let read = match (on(side), sftp.as_mut()) {
                                        (Side::Local, _) => edit::read_local(&path),
                                        (Side::Remote, Some(c)) => edit::read_remote(c, &path),
                                        (Side::Remote, None) => {
                                            Err("Needs SFTP on the host".into())
                                        }
                                    };
                                    let result = read.and_then(|(bytes, stamp)| {
                                        text::decode_with(&bytes, charset).map(|doc| (doc, stamp))
                                    });
                                    send(fm(FmMsg::Editor {
                                        id,
                                        msg: EdMsg::Loaded { tab, load, result },
                                    }));
                                    continue;
                                }
                                FileJob::Save {
                                    tab,
                                    side,
                                    path,
                                    bytes,
                                    expect,
                                } => {
                                    let result = match (on(side), sftp.as_mut()) {
                                        (Side::Local, _) => edit::save_local(&path, &bytes, expect),
                                        (Side::Remote, Some(c)) => {
                                            edit::save_remote(c, &path, &bytes, expect)
                                        }
                                        (Side::Remote, None) => Err(edit::SaveError::Failed(
                                            "Needs SFTP on the host".into(),
                                        )),
                                    };
                                    send(fm(FmMsg::Editor {
                                        id,
                                        msg: EdMsg::Saved { tab, result },
                                    }));
                                    continue;
                                }
                                FileJob::Op(side, op) => {
                                    let undo = matches!(op, FileOp::Undo { .. });
                                    let out = match (on(side), sftp.as_mut()) {
                                        (Side::Local, _) => run_file_op(
                                            &mut telepad_core::files::ops::LocalFs,
                                            true,
                                            op,
                                            &stop,
                                        ),
                                        (Side::Remote, Some(c)) => run_file_op(c, false, op, &stop),
                                        (Side::Remote, None) => {
                                            Err("Needs SFTP on the host".to_string())
                                        }
                                    };
                                    send(fm(match out {
                                        Ok(FmOpOut::Measured(result)) => {
                                            FmMsg::Measured { id, side, result }
                                        }
                                        Ok(FmOpOut::Done(result)) => {
                                            FmMsg::OpDone { id, side, result }
                                        }
                                        Ok(FmOpOut::Undone(r)) => {
                                            FmMsg::Undone { id, result: Ok(r) }
                                        }
                                        Err(e) if undo => FmMsg::Undone { id, result: Err(e) },
                                        Err(e) => FmMsg::OpDone {
                                            id,
                                            side,
                                            result: Err(e),
                                        },
                                    }));
                                    continue;
                                }
                            };
                            let result = match on(side) {
                                Side::Local => {
                                    let p = telepad_core::expand_home(path.trim())
                                        .display()
                                        .to_string();
                                    cf::list_local_at(&p)
                                }
                                Side::Remote => match sftp.as_mut() {
                                    Some(c) => c
                                        .realpath(&path)
                                        .and_then(|abs| c.list(&abs).map(|v| (abs, v))),
                                    None => fallback::list(&ssh, &host, &path),
                                },
                            };
                            if browse {
                                send(fm(FmMsg::Editor {
                                    id,
                                    msg: EdMsg::Browsed(result),
                                }));
                            } else {
                                let shown = result.as_ref().ok().map(|(p, _)| p.clone());
                                send(fm(FmMsg::Listed { id, side, result }));
                                // After the list, which never waits for it (#250).
                                if let Some(path) = shown {
                                    let space = match (on(side), sftp.as_mut()) {
                                        (Side::Local, _) => cf::local_space(&path),
                                        (Side::Remote, c) => c.and_then(|c| c.space(&path)),
                                    };
                                    send(fm(FmMsg::Space {
                                        id,
                                        side,
                                        path,
                                        space,
                                    }));
                                }
                            }
                        }
                    },
                );
                None
            }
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
            FmEffect::Plan {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
                opts,
            } => {
                let (ssh, cancel, host) = self.new_attempt(id, tid)?;
                self.background(
                    move |e| {
                        fm(FmMsg::Planned {
                            id,
                            transfer: tid,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let result = open_remote(&ssh, &host)
                            .map_err(|e| FileError::after(&cancel, e))
                            .and_then(|mut c| {
                                transfer::plan(
                                    c.as_mut(),
                                    direction,
                                    &sources,
                                    &dest,
                                    &opts,
                                    &cancel,
                                )
                            });
                        fm(FmMsg::Planned {
                            id,
                            transfer: tid,
                            result,
                        })
                    },
                );
                None
            }
            FmEffect::Run {
                id,
                transfer: tid,
                direction,
                items,
                decisions,
                opts,
            } => {
                let (ssh, cancel, host) = self.transfer_setup(id, tid)?;
                let pause = self.pause_flag(id, tid);
                let all = self.files.get(&id)?.extra.clone();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let send = |m: Msg| {
                            let _ = tx.send(m);
                            win.repaint();
                        };
                        let mut c = match open_remote(&ssh, &host) {
                            Ok(c) => c,
                            Err(e) => {
                                send(fm(FmMsg::Finished {
                                    id,
                                    transfer: tid,
                                    result: Err(FileError::after(&cancel, e)),
                                }));
                                return;
                            }
                        };
                        let extra = Extra {
                            all,
                            mine: Default::default(),
                        };
                        let open = || match extra.take() {
                            true => open_remote(&ssh, &host),
                            false => Err("enough connections are open".to_string()),
                        };
                        let ctl = transfer::Control {
                            cancel: &cancel,
                            pause: &pause,
                        };
                        // Copied files and the name each got (Keep both).
                        let mut copied = std::collections::BTreeMap::new();
                        let mut report = progress(id, tid, &send);
                        let counts = transfer::run_many(
                            c.as_mut(),
                            Some(&open),
                            direction,
                            &items,
                            &decisions,
                            &opts,
                            &ctl,
                            &mut |e| {
                                match &e {
                                    transfer::Event::Done(i, Ok(true)) => {
                                        copied.entry(*i).or_insert_with(|| items[*i].dst.clone());
                                    }
                                    transfer::Event::Wrote(i, dst) => {
                                        copied.insert(*i, dst.clone());
                                    }
                                    _ => {}
                                }
                                report(e)
                            },
                        );
                        drop(report);
                        drop(extra);
                        if opts.verify && !cancel.load(Ordering::Relaxed) {
                            let (checked, problems) = verify_copies(
                                &ssh,
                                &host,
                                c.as_mut(),
                                direction,
                                &items,
                                &copied,
                                &opts,
                                &cancel,
                            );
                            send(fm(FmMsg::Verified {
                                id,
                                transfer: tid,
                                checked,
                                problems,
                            }));
                        }
                        let result = if cancel.load(Ordering::Relaxed) {
                            Err(FileError::Cancelled)
                        } else {
                            Ok(counts)
                        };
                        send(fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result,
                        }));
                    },
                );
                None
            }
            FmEffect::PlanBetween {
                id,
                transfer: tid,
                from,
                to,
                job,
            } => {
                let (ssh, cancel, _) = self.new_attempt(id, tid)?;
                self.background(
                    move |e| {
                        fm(FmMsg::Planned {
                            id,
                            transfer: tid,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let result = open_remote(&ssh, &from)
                            .and_then(|mut a| {
                                if job.same {
                                    return between::plan(a.as_mut(), None, &job, &cancel);
                                }
                                let mut b = open_remote(&ssh, &to)?;
                                between::plan(a.as_mut(), Some(b.as_mut()), &job, &cancel)
                            })
                            .map_err(|e| FileError::after(&cancel, e));
                        fm(FmMsg::Planned {
                            id,
                            transfer: tid,
                            result,
                        })
                    },
                );
                None
            }
            FmEffect::RunBetween {
                id,
                transfer: tid,
                from,
                to,
                job,
                items,
                decisions,
            } => {
                let (ssh, cancel, _) = self.transfer_setup(id, tid)?;
                let pause = self.pause_flag(id, tid);
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    move |e| {
                        fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let send = |m: Msg| {
                            let _ = tx.send(m);
                            win.repaint();
                        };
                        let result = open_remote(&ssh, &from)
                            .and_then(|a| open_remote(&ssh, &to).map(|b| (a, b)))
                            .map(|(mut a, mut b)| {
                                let mut report = progress(id, tid, &send);
                                between::run(
                                    a.as_mut(),
                                    b.as_mut(),
                                    &job,
                                    &items,
                                    &decisions,
                                    &cancel,
                                    // Paused: waits here, between chunks (#256).
                                    &mut |e| {
                                        report(e);
                                        while pause.load(Ordering::Relaxed)
                                            && !cancel.load(Ordering::Relaxed)
                                        {
                                            thread::sleep(Duration::from_millis(100));
                                        }
                                    },
                                )
                            });
                        let result = result.and_then(|o| {
                            let counts = (o.copied, o.skipped, o.failed);
                            send(fm(FmMsg::Relocated {
                                id,
                                transfer: tid,
                                outcome: o,
                            }));
                            if cancel.load(Ordering::Relaxed) {
                                Err("Cancelled".to_string())
                            } else {
                                Ok(counts)
                            }
                        });
                        let result = result.map_err(|e| FileError::after(&cancel, e));
                        send(fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result,
                        }));
                    },
                );
                None
            }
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
            FmEffect::Scp {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
            } => {
                let (ssh, cancel, host) = self.transfer_setup(id, tid)?;
                self.background(
                    move |e| {
                        fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result: Err(e.into()),
                        })
                    },
                    move || {
                        let (mut copied, mut failed, mut last_err) = (0, 0, None);
                        for (src, _) in &sources {
                            let r = match direction {
                                transfer::Direction::Upload => {
                                    fallback::copy(&ssh, &host, true, src, &dest, &cancel)
                                }
                                transfer::Direction::Download => {
                                    fallback::copy(&ssh, &host, false, &dest, src, &cancel)
                                }
                            };
                            match r {
                                Ok(()) => copied += 1,
                                Err(e) => {
                                    failed += 1;
                                    last_err = Some(e);
                                }
                            }
                            if cancel.load(Ordering::Relaxed) {
                                break;
                            }
                        }
                        let result = match (cancel.load(Ordering::Relaxed), copied, last_err) {
                            (true, _, _) => Err(FileError::Cancelled),
                            (false, 0, Some(e)) => Err(FileError::Other(e)),
                            _ => Ok((copied, 0, failed)),
                        };
                        fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result,
                        })
                    },
                );
                None
            }
            FmEffect::Rsync {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
                dry_run,
                opts,
            } => {
                let (ssh, cancel, host) = self.new_attempt(id, tid)?;
                self.background(
                    move |e| {
                        let e = FileError::from(e);
                        fm(match dry_run {
                            true => FmMsg::RsyncPreviewed {
                                id,
                                transfer: tid,
                                result: Err(e),
                            },
                            false => FmMsg::Finished {
                                id,
                                transfer: tid,
                                result: Err(e),
                            },
                        })
                    },
                    move || {
                        let upload = direction == transfer::Direction::Upload;
                        let result = crsync::run(
                            &crsync::args(&ssh, &host, upload, &sources, &dest, dry_run, &opts),
                            &cancel,
                        );
                        if dry_run {
                            fm(FmMsg::RsyncPreviewed {
                                id,
                                transfer: tid,
                                result,
                            })
                        } else {
                            fm(FmMsg::Finished {
                                id,
                                transfer: tid,
                                result: result.map(|changed| (changed.len(), 0, 0)),
                            })
                        }
                    },
                );
                None
            }
            FmEffect::Cancel { id, transfer: tid } => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.cancels.get(&tid)) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Pause {
                id,
                transfer: tid,
                on,
            } => {
                if let Some(p) = self.files.get(&id).and_then(|w| w.pauses.get(&tid)) {
                    p.store(on, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Notify { title, body } => {
                // Only when Telepad is not the window in front.
                if !self.win.focused() {
                    thread::spawn(move || telepad_core::platform::notify(&title, &body));
                }
                None
            }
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
            FmEffect::SyncPlan {
                id,
                left,
                right,
                req,
                opts,
            } => {
                let ssh = self.ssh.clone()?;
                let host = self.files.get(&id)?.host.clone();
                self.background(
                    move |e| fm(FmMsg::SyncPlanned { id, result: Err(e) }),
                    move || {
                        let never = AtomicBool::new(false);
                        let result = open_remote(&ssh, &host).and_then(|mut c| {
                            telepad_core::files::compare::sync_plan(
                                c.as_mut(),
                                &left,
                                &right,
                                req,
                                &opts,
                                &never,
                            )
                        });
                        fm(FmMsg::SyncPlanned { id, result })
                    },
                );
                None
            }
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
