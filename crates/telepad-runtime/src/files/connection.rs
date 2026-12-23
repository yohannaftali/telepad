//! The connection of a file window: its worker thread.

use super::*;

impl Runtime {
    /// Log in and start the worker that lists, loads and saves.
    pub(crate) fn file_connect(&mut self, e: FmEffect) -> Option<Msg> {
        use telepad_core::files::{self as cf, fallback, rsync as crsync, sftp::Sftp};
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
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
                                        text::decode_with(&bytes, charset)
                                            .map(|doc| (doc, stamp))
                                            .map_err(|e| e.to_string())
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
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
