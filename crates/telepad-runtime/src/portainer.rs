//! Portainer pages: reads and the changes the user clicked.

use std::sync::mpsc::Sender;

use telepad_app::Msg;
use telepad_core::history;

use crate::Runtime;
use crate::dialog::Pick;
use crate::history_log::HistCmd;
use crate::vault;

/// A connection to a Portainer with its saved token (#173).
pub(crate) fn token_conn(
    v: &dyn vault::Vault,
    s: &telepad_core::collector::SshSettings,
    host: &telepad_core::config::HostEntry,
    p: &telepad_core::portainer::Portainer,
) -> Result<telepad_core::portainer::Conn, telepad_core::portainer::ReadError> {
    use telepad_core::portainer as pc;
    let token = match v.token_load(&p.name) {
        Ok(Some(t)) => t,
        Ok(None) => return Err(pc::ReadError::NoToken),
        Err(e) => return Err(pc::ReadError::Other(format!("password store: {e}"))),
    };
    pc::Conn::open(s, host, p, &token, None)
}

/// The path of a request without its query.
pub(crate) fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

/// A Portainer change in `history.db` (#173): never a token or a value.
pub(crate) fn log_portainer(
    log: &Option<Sender<HistCmd>>,
    p: &telepad_core::portainer::Portainer,
    title: &str,
    detail: &str,
    result: &Result<(), String>,
    started: std::time::Instant,
) {
    let Some(tx) = log else { return };
    let (outcome, error) = match result {
        Ok(()) => (history::Outcome::Done, String::new()),
        Err(e) => (history::Outcome::Failed, e.clone()),
    };
    let _ = tx.send(HistCmd::Add(Box::new(history::Entry {
        kind: history::Kind::Portainer,
        host: p.alias.clone(),
        target: format!("portainer:{}", p.name),
        title: title.to_string(),
        detail: detail.to_string(),
        outcome,
        error,
        duration_ms: Some(started.elapsed().as_millis() as u64),
        method: "Portainer API".into(),
        ..Default::default()
    })));
}

impl Runtime {
    pub(crate) fn run_portainer(&mut self, e: telepad_app::portainer::PtEffect) -> Option<Msg> {
        use telepad_app::portainer::{PtEffect, PtMsg};
        use telepad_core::portainer as pc;
        match e {
            PtEffect::Save { old, p, token } => {
                let ws = self.ws.as_mut()?;
                let saved = ws
                    .store
                    .save_portainer(old.as_deref(), &p)
                    .map_err(|e| e.to_string());
                // The token moves in the password store off the UI thread (#299).
                let v = self.vault.clone();
                self.background(
                    |e| Msg::Portainer(PtMsg::Saved(Err(e))),
                    move || {
                        let r = saved.and_then(|()| {
                            let renamed =
                                old.as_deref().filter(|o| !o.eq_ignore_ascii_case(&p.name));
                            vault::move_token(&*v, &p.name, token.as_ref(), renamed)
                                .map_err(|e| format!("Saved, but the token was not stored: {e}"))
                        });
                        Msg::Portainer(PtMsg::Saved(r))
                    },
                );
                None
            }
            PtEffect::Delete(name) => {
                let ws = self.ws.as_mut()?;
                let removed = ws.store.delete_portainer(&name).map_err(|e| e.to_string());
                let v = self.vault.clone();
                self.background(
                    |e| Msg::Portainer(PtMsg::Saved(Err(e))),
                    move || {
                        let r = removed.and_then(|()| v.token_forget(&name));
                        Msg::Portainer(PtMsg::Saved(r))
                    },
                );
                None
            }
            PtEffect::PickEnvFile { editor } => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Import variables from a .env file")
                    .add_filter("Environment files", &["env", "txt"])
                    .add_filter("All files", &["*"]);
                self.pick(Pick::File, ask, move |rt, path| {
                    let path = path?;
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let (failed, name2) = (name.clone(), name);
                    rt.background(
                        move |e| {
                            Msg::Portainer(PtMsg::VarsFile {
                                editor,
                                name: failed,
                                result: Err(e),
                            })
                        },
                        move || {
                            let result = match std::fs::metadata(&path) {
                                Ok(md) if md.len() > 1024 * 1024 => {
                                    Err("larger than 1 MiB: not a .env file?".to_string())
                                }
                                Ok(_) => std::fs::read(&path)
                                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                                    .map_err(|e| e.to_string()),
                                Err(e) => Err(e.to_string()),
                            };
                            Msg::Portainer(PtMsg::VarsFile {
                                editor,
                                name: name2,
                                result,
                            })
                        },
                    );
                    None
                })
            }
            PtEffect::Pin { name, fingerprint } => {
                let ws = self.ws.as_mut()?;
                match ws.store.pin_portainer(&name, &fingerprint) {
                    Ok(()) => None,
                    Err(e) => Some(Msg::Notice(format!("Portainer {name}: {e}"))),
                }
            }
            PtEffect::Read { p, host, accept } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                let name = p.name.clone();
                self.background(
                    |e| {
                        Msg::Portainer(PtMsg::Read {
                            name,
                            result: Box::new(Err(pc::ReadError::Other(e))),
                        })
                    },
                    move || {
                        let result = match v.token_load(&p.name) {
                            Ok(Some(t)) => pc::read(&s, &host, &p, &t, accept.as_deref()),
                            Ok(None) => Err(pc::ReadError::NoToken),
                            Err(e) => Err(pc::ReadError::Other(format!("password store: {e}"))),
                        };
                        Msg::Portainer(PtMsg::Read {
                            name: p.name,
                            result: Box::new(result),
                        })
                    },
                );
                None
            }
            PtEffect::Containers {
                p,
                host,
                editor,
                stack,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(
                    move |e| {
                        Msg::Portainer(PtMsg::StackContainers {
                            editor,
                            result: Err(e),
                        })
                    },
                    move || {
                        let result = token_conn(&*v, &s, &host, &p)
                            .and_then(|c| c.stack_containers(&stack))
                            .map_err(|e| e.to_string());
                        Msg::Portainer(PtMsg::StackContainers { editor, result })
                    },
                );
                None
            }
            PtEffect::LoadStack {
                p,
                host,
                editor,
                stack,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(
                    move |e| {
                        Msg::Portainer(PtMsg::StackLoaded {
                            editor,
                            result: Box::new(Err(pc::ReadError::Other(e))),
                        })
                    },
                    move || {
                        let result = token_conn(&*v, &s, &host, &p).and_then(|c| c.stack(stack));
                        Msg::Portainer(PtMsg::StackLoaded {
                            editor,
                            result: Box::new(result),
                        })
                    },
                );
                None
            }
            PtEffect::Act {
                p,
                host,
                origin,
                act,
                title,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                let log = self.history.as_ref().map(|(tx, _)| tx.clone());
                let (name, act2, title2, origin2) =
                    (p.name.clone(), act.clone(), title.clone(), origin);
                self.background(
                    move |e| {
                        Msg::Portainer(PtMsg::Acted {
                            portainer: name,
                            origin: origin2,
                            act: act2,
                            title: title2,
                            result: Err(e),
                        })
                    },
                    move || {
                        let started = std::time::Instant::now();
                        let result = token_conn(&*v, &s, &host, &p)
                            .and_then(|c| c.act(&act))
                            .map_err(|e| e.to_string());
                        let (method, path) = act.request();
                        log_portainer(
                            &log,
                            &p,
                            &title,
                            &format!("{method} {}", path_only(&path)),
                            &result,
                            started,
                        );
                        Msg::Portainer(PtMsg::Acted {
                            portainer: p.name,
                            origin,
                            act,
                            title,
                            result,
                        })
                    },
                );
                None
            }
            PtEffect::Update {
                p,
                host,
                editor,
                upd,
                expect,
                summary,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                let log = self.history.as_ref().map(|(tx, _)| tx.clone());
                self.background(
                    move |e| {
                        Msg::Portainer(PtMsg::StackUpdated {
                            editor,
                            result: Err(pc::ReadError::Other(e)),
                        })
                    },
                    move || {
                        let started = std::time::Instant::now();
                        let result = token_conn(&*v, &s, &host, &p)
                            .and_then(|c| c.update_stack(&upd, expect));
                        // A stack changed meanwhile sent nothing: not logged.
                        if !matches!(result, Err(pc::ReadError::Changed)) {
                            let r = result.clone().map_err(|e| e.to_string());
                            let title = format!(
                                "Update stack {} (environment {}{}{})",
                                upd.id,
                                upd.env,
                                if upd.repull { ", re-pull" } else { "" },
                                if upd.prune { ", prune" } else { "" }
                            );
                            log_portainer(&log, &p, &title, &summary, &r, started);
                        }
                        Msg::Portainer(PtMsg::StackUpdated { editor, result })
                    },
                );
                None
            }
            PtEffect::Test { p, host, token } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(
                    |e| Msg::Portainer(PtMsg::Tested(Err(e))),
                    move || {
                        let token = match token {
                            Some(t) => Ok(Some(t)),
                            None => v.token_load(&p.name),
                        };
                        let r = match token {
                            Ok(Some(t)) => match pc::read(&s, &host, &p, &t, None) {
                                Ok((snap, _)) => Ok(format!(
                                    "Portainer {} · {} environment(s) · {} stack(s)",
                                    snap.version,
                                    snap.environments.len(),
                                    snap.stacks.len()
                                )),
                                // A changed certificate is the saved one's business: the test only asks whether it answers.
                                Err(e) => Err(e.to_string()),
                            },
                            Ok(None) => Err(pc::ReadError::NoToken.to_string()),
                            Err(e) => Err(format!("password store: {e}")),
                        };
                        Msg::Portainer(PtMsg::Tested(r))
                    },
                );
                None
            }
        }
    }
}
