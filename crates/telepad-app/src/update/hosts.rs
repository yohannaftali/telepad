//! The inventory: hosts, their editor, Remote Desktop.

use super::*;
use crate::state::Drafts;

/// Hosts and the host editor.
pub(super) fn hosts(m: &mut Model, d: &mut Drafts, fx: &mut Vec<Effect>, now: Instant, msg: Msg) {
    match msg {
        Msg::Select(i) => {
            m.selected = i.filter(|&i| i < m.hosts.len());
            if m.selected.is_some() {
                m.ws.open(crate::workspace::Win::Host);
            }
        }
        Msg::MoveHost { from, to } => {
            if from != to && from < m.hosts.len() && to < m.hosts.len() {
                let selected = selected_id(m);
                let h = m.hosts.remove(from);
                m.hosts.insert(to, h);
                m.selected =
                    selected.and_then(|id| m.hosts.iter().position(|h| h.entry.id == Some(id)));
                fx.push(Effect::SaveOrder(
                    m.hosts.iter().filter_map(|h| h.entry.id).collect(),
                ));
            }
        }
        Msg::OrderSaved(Ok(())) => {}
        Msg::OrderSaved(Err(e)) => {
            say(m, now, format!("Cannot save the host order: {e}"));
            // Back to the order in the database; results are kept by host id.
            fx.push(Effect::LoadHosts);
        }
        Msg::SelectAlias(alias) => {
            m.selected = m.hosts.iter().position(|h| h.entry.alias == alias);
            if m.selected.is_some() {
                m.ws.open(crate::workspace::Win::Host);
            }
        }
        Msg::AddHost => {
            d.editor = Some(Editor::empty());
            fx.push(Effect::FindKeys);
        }
        Msg::Edit(i) => {
            if let Some(h) = m.hosts.get(i) {
                let mut ed = Editor::new(h.entry.clone());
                ed.set_rdp(m.rdp.get(h.entry.alias.as_str()));
                if telepad_domain::rdp::RDP_CREDENTIALS {
                    fx.push(Effect::RdpCredCheck {
                        address: ed.rdp_address(),
                    });
                }
                d.editor = Some(ed);
                fx.push(Effect::FindKeys);
            }
        }
        Msg::Clone(i) => {
            if let Some(h) = m.hosts.get(i) {
                let mut ed = Editor::clone_of(&h.entry);
                // The copy's settings are new for the clone (saved with it).
                ed.set_rdp(m.rdp.get(h.entry.alias.as_str()));
                ed.rdp_saved = None;
                d.editor = Some(ed);
                fx.push(Effect::FindKeys);
            }
        }
        Msg::KeysFound(keys) => {
            if let Some(ed) = &mut d.editor {
                ed.key_choices = keys;
            }
        }
        Msg::Delete(i) => {
            if let Some(h) = m.hosts.get(i)
                && let Some(id) = h.entry.id
            {
                m.pending_delete = Some((id, h.entry.alias.to_string()));
            }
        }
        Msg::ConfirmDelete => {
            if let Some((id, alias)) = m.pending_delete.take() {
                fx.push(Effect::DeleteHost { id, alias });
            }
        }
        Msg::CancelDelete => m.pending_delete = None,
        Msg::EditorSave => {
            if let Some(ed) = &mut d.editor {
                match (ed.build(), ed.build_rdp()) {
                    (Ok(entry), Ok(rdp)) => {
                        // Written after the host itself (Msg::HostSaved).
                        ed.rdp_pending = (rdp != ed.rdp_saved).then_some(rdp);
                        fx.push(Effect::SaveHost(entry));
                    }
                    (Err(e), _) | (_, Err(e)) => ed.error = Some(e),
                }
            }
        }
        Msg::EditorDelete => {
            if let Some(ed) = d.editor.take()
                && let Some(id) = ed.entry.id
            {
                fx.push(Effect::DeleteHost {
                    id,
                    alias: ed.entry.alias.to_string(),
                });
            }
        }
        Msg::EditorClose => d.editor = None,
        Msg::EditorBrowseKey => {
            let current = d
                .editor
                .as_ref()
                .map(|e| e.identity.clone())
                .unwrap_or_default();
            fx.push(Effect::PickKeyFile(current));
        }
        Msg::KeyPicked(p) => {
            if let Some(ed) = &mut d.editor {
                ed.identity = p.display().to_string();
            }
        }
        Msg::HostsLoaded {
            hosts,
            refused,
            ssh_config_error,
        } => {
            if !refused.is_empty() {
                say(
                    m,
                    now,
                    format!(
                        "Hosts left out, their name is not a valid alias: {}",
                        refused.join(", ")
                    ),
                );
            }
            if let Some(e) = ssh_config_error {
                say(m, now, e);
            }
            match hosts {
                Ok(entries) => reconcile(m, entries, now, fx),
                Err(e) => say(m, now, format!("Cannot read hosts: {e}")),
            }
        }
        Msg::HostSaved(Ok((id, alias))) => {
            if let Some(settings) = d.editor.take().and_then(|ed| ed.rdp_pending) {
                fx.push(Effect::SaveRdp {
                    alias: alias.clone(),
                    settings,
                });
            }
            m.select_after_load = Some(id);
            say(m, now, format!("Saved {alias}"));
            fx.push(Effect::LoadHosts);
        }
        Msg::HostSaved(Err(e)) => {
            if let Some(ed) = &mut d.editor {
                ed.error = Some(e);
            }
        }
        Msg::HostDeleted { id, alias, result } => match result {
            Ok(()) => {
                if selected_id(m) == Some(id) {
                    m.selected = None;
                }
                say(m, now, format!("Deleted {alias}"));
                fx.push(Effect::LoadHosts);
            }
            Err(e) => say(m, now, format!("Cannot delete {alias}: {e}")),
        },
        other => debug_assert!(false, "not here: {other:?}"),
    }
}

/// Remote Desktop settings and password.
pub(super) fn remote_desktop(
    m: &mut Model,
    d: &mut Drafts,
    fx: &mut Vec<Effect>,
    now: Instant,
    msg: Msg,
) {
    match msg {
        Msg::OpenRdp(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(Effect::OpenRdp(h.entry.clone()));
            }
        }
        Msg::RdpLoaded(Ok(map)) => m.rdp = map,
        Msg::RdpLoaded(Err(e)) => say(m, now, format!("Remote Desktop settings: {e}")),
        Msg::EditorRdpImport => fx.push(Effect::PickRdpFile),
        Msg::RdpPicked(Ok(r)) => {
            if let Some(ed) = &mut d.editor {
                let saved = ed.rdp_saved.clone();
                ed.set_rdp(Some(&r));
                ed.rdp_saved = saved;
                if ed.entry.hostname.trim().is_empty() && !r.address.is_empty() {
                    ed.entry.hostname = r.address.clone();
                }
                say(
                    m,
                    now,
                    "Remote Desktop settings read from the file; Save keeps them",
                );
            }
        }
        Msg::RdpPicked(Err(e)) => say(m, now, e),
        Msg::EditorRdpExport => {
            if let Some(ed) = &mut d.editor {
                match (ed.build(), ed.build_rdp()) {
                    (Ok(e), Ok(r)) => {
                        let host = if e.hostname.is_empty() {
                            e.alias.to_string()
                        } else {
                            e.hostname.clone()
                        };
                        let port = if e.access == Access::Rdp {
                            e.port
                        } else {
                            3389
                        };
                        fx.push(Effect::ExportRdp {
                            alias: e.alias.to_string(),
                            text: r.unwrap_or_default().render(&host, port),
                        });
                    }
                    (Err(x), _) | (_, Err(x)) => ed.error = Some(x),
                }
            }
        }
        Msg::EditorRdpCredCheck => {
            if let Some(ed) = &mut d.editor {
                ed.rdp_cred_saved = None;
                fx.push(Effect::RdpCredCheck {
                    address: ed.rdp_address(),
                });
            }
        }
        Msg::EditorRdpCredSave => {
            if let Some(ed) = &mut d.editor
                && !ed.rdp_cred_busy
            {
                let login = ed.rdp_login();
                ed.rdp_cred_note = if login.is_empty() {
                    Some(Err(
                        "Set the user first (Remote Desktop settings or User)".into()
                    ))
                } else if ed.rdp_cred_pass.is_empty() {
                    Some(Err("Type the password".into()))
                } else if ed.rdp_cred_pass != ed.rdp_cred_pass2 {
                    Some(Err("The two passwords differ".into()))
                } else {
                    fx.push(Effect::RdpCredSave {
                        address: ed.rdp_address(),
                        user: login,
                        password: std::mem::take(&mut ed.rdp_cred_pass),
                    });
                    ed.rdp_cred_pass2 = Default::default();
                    ed.rdp_cred_busy = true;
                    None
                };
            }
        }
        Msg::EditorRdpCredForget => {
            if let Some(ed) = &mut d.editor
                && !ed.rdp_cred_busy
            {
                ed.rdp_cred_busy = true;
                fx.push(Effect::RdpCredForget {
                    address: ed.rdp_address(),
                });
            }
        }
        Msg::RdpCredState {
            address,
            saved,
            result,
        } => {
            if let Some(ed) = &mut d.editor
                && ed.rdp_address() == address
            {
                ed.rdp_cred_saved = Some(saved);
                ed.rdp_cred_busy = false;
                ed.rdp_cred_note = match result {
                    Ok(t) if t.is_empty() => None,
                    r => Some(r),
                };
            }
        }
        Msg::RdpSaved(Ok(())) => {}
        Msg::RdpSaved(Err(e)) => say(m, now, format!("Remote Desktop settings not saved: {e}")),
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
