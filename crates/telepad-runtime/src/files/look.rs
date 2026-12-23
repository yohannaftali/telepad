//! Previews, search, sizes, disk use, checksums.

use super::*;

impl Runtime {
    /// Previews, search, sizes and checksums.
    pub(crate) fn file_look(&mut self, e: FmEffect) -> Option<Msg> {
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
