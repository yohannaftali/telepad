//! The inventory: hosts, sets, import and export.

use super::config_page::export;
use super::*;

impl Runtime {
    /// Hosts, groups and clusters, import and export.
    pub(crate) fn run_inventory(&mut self, effect: Effect) -> Option<Msg> {
        match effect {
            Effect::LoadHosts => {
                let ws = self.ws.as_ref()?;
                let ssh_config_error = ws
                    .sync_ssh_config()
                    .err()
                    .map(|e| format!("Cannot write {}: {e}", ws.ssh_config.display()));
                // Groups and clusters come with the hosts (#144, #145).
                let sets = telepad_core::config::SetKind::ALL
                    .iter()
                    .map(|&k| ws.store.sets(k).map(|v| (k, v)))
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string());
                let _ = self
                    .tx
                    .send(Msg::Sets(telepad_app::sets::StMsg::Loaded(sets)));
                // Registered Portainers come with the hosts (#171).
                let _ = self
                    .tx
                    .send(Msg::Portainer(telepad_app::portainer::PtMsg::Loaded(
                        ws.store.portainers().map_err(|e| e.to_string()),
                    )));
                // Remote Desktop settings come with the hosts (#102).
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                let (hosts, refused) = match ws.store.checked_hosts() {
                    Ok((hosts, refused)) => (Ok(hosts), refused),
                    Err(e) => (Err(e.to_string()), Vec::new()),
                };
                Some(Msg::HostsLoaded {
                    hosts,
                    refused,
                    ssh_config_error,
                })
            }
            Effect::SaveHost(entry) => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostSaved(
                    ws.store
                        .save_host(&entry)
                        .map(|id| (id, entry.alias.to_string()))
                        .map_err(|e| e.to_string()),
                ))
            }
            Effect::DeleteHost { id, alias } => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostDeleted {
                    id,
                    alias,
                    result: ws.store.delete_host(id).map_err(|e| e.to_string()),
                })
            }
            Effect::PickImportFile => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Import hosts (OpenSSH config or JSON host list)")
                    .add_filter("All files", &["*"])
                    .add_filter("JSON", &["json"]);
                self.pick(Pick::File, ask, |rt, path| {
                    let path = path?;
                    rt.background(Msg::Notice, move || read_import(path));
                    None
                })
            }
            Effect::Sets(e) => {
                use telepad_app::sets::{StEffect, StMsg};
                let ws = self.ws.as_mut()?;
                let r = match e {
                    StEffect::Save { kind, old, set } => {
                        ws.store.save_set(kind, old.as_deref(), &set)
                    }
                    StEffect::Delete { kind, name } => ws.store.delete_set(kind, &name),
                    StEffect::Order { kind, names } => ws.store.order_sets(kind, &names),
                    StEffect::Assign { kind, ids, name } => ws.store.assign_set(kind, &ids, &name),
                };
                // The generated ssh config carries the names as comments.
                let r = r
                    .map_err(|e| e.to_string())
                    .and_then(|()| ws.sync_ssh_config());
                Some(Msg::Sets(StMsg::Saved(r)))
            }
            Effect::SaveOrder(ids) => {
                let ws = self.ws.as_mut()?;
                let saved = ws.store.save_order(&ids).map_err(|e| e.to_string());
                Some(Msg::OrderSaved(saved.and_then(|()| ws.sync_ssh_config())))
            }
            Effect::ReadPasted(text) => {
                let (inventory, problems) = store::parse_pasted(&text);
                Some(Msg::PasteRead {
                    inventory,
                    problems,
                })
            }
            Effect::ReadUserSshConfig => {
                Some(read_import(telepad_core::expand_home("~/.ssh/config")))
            }
            Effect::PreviewImport { inventory, mode } => Some(Msg::ImportPreviewed(
                self.with_store(|s| s.preview_import(&inventory, mode)),
            )),
            Effect::ApplyImport { inventory, mode } => {
                let ws = self.ws.as_mut()?;
                Some(Msg::Imported(
                    ws.store.import(&inventory, mode).map_err(|e| e.to_string()),
                ))
            }
            Effect::PickExportFile => {
                let ask = rfd::AsyncFileDialog::new()
                    .set_title("Export hosts")
                    .set_file_name("telepad-hosts.json")
                    .add_filter("JSON (re-importable, keeps everything)", &["json"])
                    .add_filter("OpenSSH config", &["config", "conf", "txt"]);
                self.pick(Pick::Save, ask, |rt, path| {
                    let path = path?;
                    let inv = match rt.with_store(|s| s.inventory()) {
                        Ok(inv) => inv,
                        Err(e) => return Some(Msg::Exported(Err(e))),
                    };
                    rt.background(
                        |e| Msg::Exported(Err(e)),
                        move || Msg::Exported(export(&inv, &path).map(|n| (n, path))),
                    );
                    None
                })
            }
            Effect::PickKeyFile(current) => {
                // Start where keys live: ~/.ssh is hidden on macOS/Linux, so a
                // dialog opened in the home folder would not show it.
                let current = telepad_core::expand_home(current.trim());
                let start = current
                    .parent()
                    .filter(|d| !current.as_os_str().is_empty() && d.is_dir())
                    .map(Path::to_path_buf)
                    .or_else(|| Some(telepad_core::expand_home("~/.ssh")).filter(|d| d.is_dir()));
                let mut ask = rfd::AsyncFileDialog::new().set_title("Private key");
                if let Some(dir) = start {
                    ask = ask.set_directory(dir);
                }
                self.pick(Pick::File, ask, |_, path| path.map(Msg::KeyPicked))
            }
            Effect::FindKeys => Some(Msg::KeysFound(telepad_core::find_ssh_keys())),
            other => {
                debug_assert!(false, "not here: {other:?}");
                None
            }
        }
    }
}
