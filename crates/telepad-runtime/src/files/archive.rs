//! Zip and tar archives: open, extract, compress.

use super::*;

impl Runtime {
    /// Work on archives.
    pub(crate) fn file_archive(&mut self, e: FmEffect) -> Option<Msg> {
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
