//! Remote Desktop: open, settings, saved password.

use super::*;

impl Runtime {
    /// Remote Desktop.
    pub(crate) fn run_rdp(&mut self, effect: Effect) -> Option<Msg> {
        match effect {
            Effect::OpenRdp(h) => {
                let host = if h.hostname.is_empty() {
                    h.alias.as_str()
                } else {
                    h.hostname.as_str()
                };
                // RDP-only hosts keep their RDP port in `port`.
                let port = if h.access == telepad_core::config::Access::Rdp {
                    h.port
                } else {
                    3389
                };
                let saved = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.rdp_all().ok())
                    .and_then(|mut m| m.remove(h.alias.as_str()));
                let text = match saved {
                    Some(r) => match platform::open_rdp_with(&r, host, port, &h.alias) {
                        Ok(not) if not.is_empty() => {
                            format!("Opened Remote Desktop to {} with its settings", h.alias)
                        }
                        Ok(not) => format!(
                            "Opened Remote Desktop to {}; not available in this client: {}",
                            h.alias,
                            not.join(", ")
                        ),
                        Err(e) => e,
                    },
                    None => match platform::open_rdp(host, port) {
                        Ok(()) => format!("Opened Remote Desktop to {}", h.alias),
                        Err(e) => e,
                    },
                };
                Some(Msg::Notice(text))
            }
            Effect::SaveRdp { alias, settings } => {
                let ws = self.ws.as_ref()?;
                let r = ws
                    .store
                    .set_rdp(&alias, settings.as_ref())
                    .map_err(|e| e.to_string());
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                Some(Msg::RdpSaved(r))
            }
            // Windows Credential Manager, off the UI thread (#299).
            Effect::RdpCredCheck { address } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || Msg::RdpCredState {
                        saved: v.rdp_saved(&address),
                        address,
                        result: Ok(String::new()),
                    },
                );
                None
            }
            Effect::RdpCredSave {
                address,
                user,
                password,
            } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || {
                        let r = v
                            .rdp_save(&address, &user, password.expose())
                            .map(|()| format!("Saved in Windows Credential Manager for {user}"));
                        Msg::RdpCredState {
                            saved: v.rdp_saved(&address),
                            address,
                            result: r,
                        }
                    },
                );
                None
            }
            Effect::RdpCredForget { address } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || {
                        let r = v
                            .rdp_forget(&address)
                            .map(|()| "Removed from Windows Credential Manager".to_string());
                        Msg::RdpCredState {
                            saved: v.rdp_saved(&address),
                            address,
                            result: r,
                        }
                    },
                );
                None
            }
            Effect::PickRdpFile => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Remote Desktop file")
                    .add_filter("Remote Desktop", &["rdp"]);
                self.pick(Pick::File, ask, |rt, path| {
                    let path = path?;
                    rt.background(
                        |e| Msg::RdpPicked(Err(e)),
                        move || {
                            let r = std::fs::metadata(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|m| {
                                    if m.len() > 1 << 20 {
                                        Err("too large for a .rdp file".to_string())
                                    } else {
                                        std::fs::read(&path).map_err(|e| e.to_string())
                                    }
                                })
                                .map(|b| {
                                    telepad_core::rdp::RdpSettings::parse(
                                        &telepad_core::rdp::decode_file(&b),
                                    )
                                })
                                .map_err(|e| format!("Cannot read {}: {e}", path.display()));
                            Msg::RdpPicked(r)
                        },
                    );
                    None
                })
            }
            Effect::ExportRdp { alias, text } => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Save Remote Desktop file")
                    .set_file_name(format!("{alias}.rdp"))
                    .add_filter("Remote Desktop", &["rdp"]);
                self.pick(Pick::Save, ask, move |rt, path| {
                    let path = path?;
                    rt.background(Msg::Notice, move || {
                        Msg::Notice(
                            match std::fs::write(&path, telepad_core::rdp::encode_file(&text)) {
                                Ok(()) => format!("Saved {}", path.display()),
                                Err(e) => format!("Cannot write {}: {e}", path.display()),
                            },
                        )
                    });
                    None
                })
            }
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
