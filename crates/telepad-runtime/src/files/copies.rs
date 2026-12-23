//! Uploads, downloads, copies between computers, rsync.

use super::*;

impl Runtime {
    /// Plan and run copies.
    pub(crate) fn file_copy(&mut self, e: FmEffect) -> Option<Msg> {
        use telepad_core::files::{between, transfer};
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }

    /// scp, rsync, Synchronize, pause and cancel.
    pub(crate) fn file_copy_other(&mut self, e: FmEffect) -> Option<Msg> {
        use telepad_core::files::{fallback, rsync as crsync, transfer};
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
