//! Security reads, helper terminals, hunts and certificates.

use std::thread;

use telepad_app::Msg;
use telepad_app::security::IocFormat;
use telepad_core::collector::{self};
use telepad_core::platform;
use telepad_core::security::{ioc, profiles};
use telepad_core::store;

use crate::Runtime;
use crate::dialog::Pick;
use crate::history_log::HistCmd;
use crate::schedule::StrategyCmd;
use crate::unix_now;

/// Security jobs running at once (#237, #238, #240).
pub(crate) const SEC_JOBS: usize = 4;

impl Runtime {
    /// Security page effects (#235-#240).
    pub(crate) fn run_security(&mut self, e: telepad_app::security::ScEffect) -> Option<Msg> {
        use telepad_app::security::{ScEffect, ScMsg};
        let saved = |r: Result<(), store::StoreError>| {
            Some(Msg::Security(ScMsg::Saved(r.map_err(|e| e.to_string()))))
        };
        match e {
            ScEffect::Load => {
                let ws = self.ws.as_ref()?;
                let stored = ws.store.security().map_err(|e| e.to_string());
                let path = ws.ssh_config.with_file_name("security_rules.toml");
                let (text, unread) = match std::fs::read_to_string(&path) {
                    Ok(t) => (Some(t), None),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, None),
                    Err(e) => (None, Some(format!("{}: {e}", path.display()))),
                };
                let (rules, wrong) = profiles::merged(text.as_deref());
                Some(Msg::Security(ScMsg::Loaded {
                    stored,
                    rules,
                    rules_error: wrong.or(unread),
                    now: unix_now(),
                }))
            }
            ScEffect::Job {
                host,
                job,
                data,
                hunt,
            } => {
                let ssh = self.ssh.clone()?;
                let (slots, cancel) = (self.sec_slots.clone(), self.sec_cancel.clone());
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    {
                        let (m, cv) = &*slots;
                        let mut free = m.lock().unwrap_or_else(|p| p.into_inner());
                        while *free == 0 {
                            free = cv.wait(free).unwrap_or_else(|p| p.into_inner());
                        }
                        *free -= 1;
                    }
                    let cancelled = hunt
                        .is_some_and(|id| cancel.lock().map(|c| c.contains(&id)).unwrap_or(false));
                    let result = (!cancelled).then(|| {
                        // A panic must give the slot back (#315).
                        telepad_core::caught(|| {
                            collector::run_security_job(&ssh, &host, job.mode(), &data)
                        })
                    });
                    {
                        let (m, cv) = &*slots;
                        *m.lock().unwrap_or_else(|p| p.into_inner()) += 1;
                        cv.notify_one();
                    }
                    if let Some(result) = result {
                        let _ = tx.send(Msg::Security(ScMsg::JobDone {
                            alias: host.alias.to_string(),
                            job,
                            hunt,
                            result,
                            at: unix_now(),
                        }));
                        win.repaint();
                    }
                });
                None
            }
            ScEffect::CancelHunt(id) => {
                if let Ok(mut c) = self.sec_cancel.lock() {
                    c.insert(id);
                }
                None
            }
            ScEffect::SaveSettings(st) => {
                saved(self.ws.as_ref()?.store.save_security_settings(&st))
            }
            ScEffect::SaveAccept(mut a) => {
                a.who = std::env::var("USERNAME")
                    .or_else(|_| std::env::var("USER"))
                    .unwrap_or_default();
                a.at = unix_now();
                saved(self.ws.as_ref()?.store.save_accept(&a))
            }
            ScEffect::DeleteAccept { alias, check, key } => {
                saved(self.ws.as_ref()?.store.delete_accept(&alias, &check, &key))
            }
            ScEffect::SaveIocs(v) => {
                let st = &self.ws.as_ref()?.store;
                let r = st
                    .save_iocs(&v)
                    .and_then(|()| st.security())
                    .map(|s| s.iocs)
                    .map_err(|e| e.to_string());
                Some(Msg::Security(ScMsg::IocSaved(r)))
            }
            ScEffect::DeleteIocs(ids) => saved(self.ws.as_ref()?.store.delete_iocs(&ids)),
            ScEffect::SaveHostOpts { alias, opts } => {
                saved(self.ws.as_ref()?.store.save_sec_host(&alias, &opts))
            }
            ScEffect::PickIocFile => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Import IOCs (CSV, plain text or STIX 2.1 JSON)")
                    .add_filter("IOC lists", &["csv", "txt", "json"])
                    .add_filter("All files", &["*"]);
                self.pick(Pick::File, ask, |rt, path| {
                    let path = path?;
                    rt.background(
                        |e| Msg::Security(ScMsg::IocPicked(Err(e))),
                        move || {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let r = match std::fs::metadata(&path) {
                                Ok(md) if md.len() > 16 * 1024 * 1024 => {
                                    Err(format!("{name} is larger than 16 MiB"))
                                }
                                _ => std::fs::read(&path)
                                    .map(|b| {
                                        (
                                            ioc::import(&String::from_utf8_lossy(&b), &name),
                                            name.clone(),
                                        )
                                    })
                                    .map_err(|e| format!("{}: {e}", path.display())),
                            };
                            Msg::Security(ScMsg::IocPicked(r))
                        },
                    );
                    None
                })
            }
            ScEffect::ExportIocs { format, iocs, now } => {
                let ext = match format {
                    IocFormat::Csv => "csv",
                    IocFormat::Text => "txt",
                    IocFormat::Stix => "json",
                };
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Export IOCs")
                    .set_file_name(format!("telepad-iocs.{ext}"))
                    .add_filter(ext, &[ext]);
                self.pick(Pick::Save, ask, move |rt, path| {
                    let path = path?;
                    rt.background(Msg::Notice, move || {
                        let text = match format {
                            IocFormat::Csv => ioc::to_csv(&iocs),
                            IocFormat::Text => ioc::to_plain(&iocs),
                            IocFormat::Stix => ioc::to_stix(&iocs, now),
                        };
                        Msg::Notice(
                            match telepad_core::table_export::write(&path, text.as_bytes()) {
                                Ok(()) => format!("Exported to {}", path.display()),
                                Err(e) => format!("Export failed: {e}"),
                            },
                        )
                    });
                    None
                })
            }
            ScEffect::Approve { alias, items } => {
                self.strategy_send(StrategyCmd::Approve(alias, items))
            }
            ScEffect::SaveJob { alias, read } => {
                self.strategy_send(StrategyCmd::SecJob(alias, Box::new(read)))
            }
            ScEffect::RenameBaseline { old, new } => {
                self.strategy_send(StrategyCmd::SecRename(old, new))
            }
            ScEffect::Terminal { host, install } => {
                let s = self.ssh.as_ref()?;
                let args = collector::security_helper_args(s, &host, install);
                Some(Msg::Notice(
                    match platform::open_terminal(&s.ssh_program, &args) {
                        Ok(()) => format!(
                            "Opened {} security read access for {}: read it, press Enter, type your sudo password, then Refresh",
                            if install { "Set up" } else { "Remove" },
                            host.alias
                        ),
                        Err(e) => e,
                    },
                ))
            }
            ScEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            ScEffect::SaveCertSettings(st) => {
                saved(self.ws.as_ref()?.store.save_cert_settings(&st))
            }
            ScEffect::SaveCertHost { alias, opts } => {
                saved(self.ws.as_ref()?.store.save_cert_host(&alias, &opts))
            }
        }
    }
}
