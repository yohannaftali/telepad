//! My keys and Log info.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use telepad_app::Msg;
use telepad_core::collector::{self};
use telepad_core::platform;

use crate::Runtime;
use crate::Window;
use crate::dialog::Pick;

impl Runtime {
    /// My keys tab (#101): scan, ssh-keygen and conversions run on a thread;
    /// so does what follows the save / open dialogs.
    pub(crate) fn run_mykeys(&mut self, e: telepad_app::mykeys::MkEffect) -> Option<Msg> {
        use telepad_app::mykeys::{MkEffect, MkMsg};
        use telepad_core::local_keys;
        let send = |tx: Sender<Msg>, win: Arc<dyn Window>, m: MkMsg| {
            let _ = tx.send(Msg::MyKeys(m));
            win.repaint();
        };
        match e {
            MkEffect::Scan { extra } => {
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    |e| {
                        Msg::MyKeys(MkMsg::Loaded {
                            dir: Default::default(),
                            names: Default::default(),
                            used: Default::default(),
                            user_host: String::new(),
                            result: Err(e),
                        })
                    },
                    move || {
                        let dir = telepad_core::expand_home("~/.ssh");
                        let paths: Vec<std::path::PathBuf> = extra
                            .iter()
                            .map(|f| telepad_core::expand_home(f.trim()))
                            .collect();
                        let keys = local_keys::scan(&dir, &paths);
                        send(
                            tx,
                            win,
                            MkMsg::Loaded {
                                names: local_keys::file_names(&dir),
                                used: local_keys::identities(&extra, &keys),
                                dir,
                                user_host: telepad_core::platform::user_at_host(),
                                result: Ok(keys),
                            },
                        );
                    },
                );
                None
            }
            MkEffect::Generate {
                kind,
                path,
                comment,
                pass,
            } => {
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(
                    |e| Msg::MyKeys(MkMsg::Generated(Err(e))),
                    move || {
                        let r = match local_keys::check_new_path(&path) {
                            Some(e) => Err(e),
                            None => local_keys::generate(kind, &path, &comment, pass.expose()),
                        };
                        if let Ok((_, Some(w))) = &r {
                            let _ = tx.send(Msg::Notice(format!(
                                "Key created, but its permissions could not be narrowed: {w}"
                            )));
                        }
                        send(tx, win, MkMsg::Generated(r.map(|(p, _)| p)));
                    },
                );
                None
            }
            MkEffect::Convert {
                source,
                pass_in,
                target,
                pass_out,
                suggest,
                user_id,
            } => {
                let mut ask =
                    rfd::AsyncFileDialog::new().set_title(format!("Save as {}", target.label()));
                if let Some(dir) = suggest.parent().filter(|d| d.is_dir()) {
                    ask = ask.set_directory(dir);
                }
                if let Some(name) = suggest.file_name() {
                    ask = ask.set_file_name(name.to_string_lossy());
                }
                self.pick(Pick::Save, ask, move |rt, dest| {
                    let Some(dest) = dest else {
                        return Some(Msg::MyKeys(MkMsg::Converted(Err("Not saved".into()))));
                    };
                    rt.background(
                        |e| Msg::MyKeys(MkMsg::Converted(Err(e))),
                        move || {
                            Msg::MyKeys(MkMsg::Converted(local_keys::convert_file(
                                &source,
                                pass_in.expose(),
                                target,
                                pass_out.expose(),
                                &dest,
                                &user_id,
                            )))
                        },
                    );
                    None
                })
            }
            MkEffect::PickImport { dir } => {
                let mut ask = rfd::AsyncFileDialog::new().set_title("Import a key file");
                if dir.is_dir() {
                    ask = ask.set_directory(&dir);
                }
                self.pick(Pick::File, ask, |rt, path| {
                    let path = path?;
                    rt.background(Msg::Notice, move || {
                        Msg::MyKeys(MkMsg::Picked(Some(local_keys::inspect(&path))))
                    });
                    None
                })
            }
            MkEffect::CopyText(text) => {
                if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    return Some(Msg::Notice(format!("Could not copy: {e}")));
                }
                Some(Msg::Notice("Public key copied".into()))
            }
            MkEffect::OpenFolder(path) => telepad_core::platform::open_folder(&path)
                .err()
                .map(Msg::Notice),
        }
    }

    /// Log info pages (#126): read in the background; the access terminal
    /// opens at once.
    pub(crate) fn run_logins(&mut self, e: telepad_app::logins::LgEffect) -> Option<Msg> {
        use telepad_app::logins::{LgEffect, LgMsg};
        match e {
            LgEffect::Read { id, host } => {
                let s = self.ssh.clone()?;
                self.background(
                    move |e| {
                        Msg::Logins(LgMsg::Loaded {
                            id,
                            result: Box::new(Err(e)),
                        })
                    },
                    move || {
                        Msg::Logins(LgMsg::Loaded {
                            id,
                            result: Box::new(telepad_core::login_log::read(&s, &host)),
                        })
                    },
                );
                None
            }
            LgEffect::ReadEvents { id, host, days } => {
                let s = self.ssh.clone()?;
                self.background(
                    move |e| {
                        Msg::Logins(LgMsg::EventsLoaded {
                            id,
                            result: Box::new(Err(e)),
                        })
                    },
                    move || {
                        Msg::Logins(LgMsg::EventsLoaded {
                            id,
                            result: Box::new(collector::run_security_job(
                                &s,
                                &host,
                                "logs",
                                &[format!("days|{days}")],
                            )),
                        })
                    },
                );
                None
            }
            LgEffect::Terminal { host, register } => {
                let s = self.ssh.as_ref()?;
                let args = telepad_core::login_log::terminal_args(s, &host, register);
                let what = if register { "Register" } else { "Unregister" };
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened {what} Systemd Journal on {}: press Enter there, type your sudo password, then Refresh",
                        host.alias
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
        }
    }
}
