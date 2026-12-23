//! The connection of a database window: its worker thread.

use super::*;

impl Runtime {
    /// Connect and start the worker that runs the jobs.
    pub(crate) fn db_connect(&mut self, e: DbEffect) -> Option<Msg> {
        match e {
            DbEffect::Connect {
                id,
                target,
                host,
                mut login,
                use_saved_password,
                profile,
            } => {
                let ssh = self.ssh.clone()?;
                let (jobs, inbox) = mpsc::channel::<DbJob>();
                let slot: CancelSlot = Arc::new(Mutex::new(None));
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = self.db.insert(
                    id,
                    DbWorker {
                        jobs,
                        cancel: slot.clone(),
                        stop: stop.clone(),
                    },
                ) {
                    old.stop.store(true, Ordering::Relaxed);
                    cancel(&old.cancel);
                }
                let (tx, win, v) = (self.tx.clone(), self.win.clone(), self.vault.clone());
                self.spawn(
                    move |e| Msg::Db(DbMsg::Connected { id, result: Err(e) }),
                    move || {
                        let send = |m: Msg| {
                            let _ = tx.send(m);
                            win.repaint();
                        };
                        if use_saved_password {
                            match v.db_load(&profile.key) {
                                Ok(Some(p)) => login.password = p,
                                Ok(None) => {}
                                Err(e) => {
                                    send(Msg::Db(DbMsg::Connected {
                                        id,
                                        result: Err(format!("Cannot read the saved password: {e}")),
                                    }));
                                    return;
                                }
                            }
                        }
                        let password = login.password.clone();
                        let (session, info) = match Session::connect(
                            &ssh,
                            &host,
                            &target,
                            login,
                            profile.read_only,
                        ) {
                            Ok(v) => v,
                            Err(e) => {
                                send(Msg::Db(DbMsg::Connected { id, result: Err(e) }));
                                return;
                            }
                        };
                        if profile.save_password {
                            if !password.is_empty()
                                && let Err(e) = v.db_save(&profile.key, &password)
                            {
                                send(Msg::Notice(format!("Password not saved: {e}")));
                            }
                        } else {
                            let _ = v.db_forget(&profile.key);
                        }
                        send(Msg::Db(DbMsg::Connected {
                            id,
                            result: Ok(info),
                        }));
                        let mut session = session.with_cancel_slot(slot);
                        for job in inbox {
                            stop.store(false, Ordering::Relaxed);
                            // Exports, dumps and SQL files report their progress (#139, #244).
                            let msg = match job {
                                DbJob::Export { .. } => export_job(&mut session, id, job, &send),
                                DbJob::Dump { spec, path } => {
                                    dump_job(&mut session, id, spec, path, &stop, &send)
                                }
                                DbJob::RunFile {
                                    database,
                                    schema,
                                    text,
                                    plan,
                                    opts,
                                } => {
                                    let mut last = Instant::now();
                                    let result = telepad_core::db::restore::run(
                                        &mut session,
                                        (&database, &schema),
                                        &text.0,
                                        &plan,
                                        opts,
                                        &mut |p| {
                                            if last.elapsed() >= Duration::from_millis(150) {
                                                last = Instant::now();
                                                send(Msg::Db(DbMsg::RunFileProgress {
                                                    id,
                                                    progress: *p,
                                                }));
                                            }
                                        },
                                        &stop,
                                    );
                                    DbMsg::RunFileDone { id, result }
                                }
                                job => db_job(&mut session, id, job),
                            };
                            send(Msg::Db(msg));
                        }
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
