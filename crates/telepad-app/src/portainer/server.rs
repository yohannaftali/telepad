//! The dialog of a registered Portainer.

use super::*;

/// Add, edit, test, delete.
pub(super) fn server(
    m: &mut Model,
    d: &mut PtDraft,
    fx: &mut Vec<Effect>,
    say: &mut dyn FnMut(&mut Model, String),
    msg: PtMsg,
) {
    match msg {
        PtMsg::Add => {
            // The first host that runs a Portainer server, with its port.
            let (alias, port, https) = suggestions(m).into_iter().next().unwrap_or_default();
            d.form = Some(PtForm {
                alias,
                port: if port == 0 {
                    "9443".into()
                } else {
                    port.to_string()
                },
                https: port == 0 || https,
                ..Default::default()
            });
        }
        PtMsg::Edit(name) => {
            if let Some(r) = m.pt(&name) {
                d.form = Some(PtForm {
                    original: Some(r.p.name.clone()),
                    name: r.p.name.clone(),
                    alias: r.p.alias.clone(),
                    port: r.p.port.to_string(),
                    https: r.p.https,
                    ..Default::default()
                });
            }
        }
        PtMsg::FormCancel => d.form = None,
        PtMsg::FormSave => {
            let Some(form) = d.form.as_mut().filter(|f| !f.saving) else {
                return;
            };
            match checked_form(m, form) {
                Ok(p) => {
                    form.error = None;
                    if form.original.is_none() && form.token.is_empty() {
                        form.error = Some("Paste the API access token (Portainer: My account ▸ Access tokens ▸ Add access token)".into());
                        return;
                    }
                    let token = (!form.token.is_empty()).then(|| form.token.clone());
                    form.saving = true;
                    fx.push(Effect::Portainer(PtEffect::Save {
                        old: form.original.clone(),
                        p,
                        token,
                    }));
                }
                Err(e) => form.error = Some(e),
            }
        }
        PtMsg::FormTest => {
            let Some(form) = &mut d.form else {
                return;
            };
            let p = match checked_form(m, form) {
                Ok(p) => p,
                Err(e) => {
                    form.error = Some(e);
                    return;
                }
            };
            form.error = None;
            let Some(host) = m.hosts.iter().find(|h| h.entry.alias == p.alias) else {
                return;
            };
            // A token typed now, else the one saved for this Portainer.
            let token = (!form.token.is_empty()).then(|| form.token.clone());
            if token.is_none() && form.original.is_none() {
                form.test = Some(Err("Paste the API access token first".into()));
                return;
            }
            let p = Portainer {
                name: form.original.clone().unwrap_or(p.name),
                ..p
            };
            form.testing = true;
            form.test = None;
            fx.push(Effect::Portainer(PtEffect::Test {
                p,
                host: host.entry.clone(),
                token,
            }));
        }
        PtMsg::Tested(r) => {
            if let Some(f) = &mut d.form {
                f.testing = false;
                f.test = Some(r);
            }
        }
        PtMsg::Delete(name) => d.delete = Some(name),
        PtMsg::DeleteNo => d.delete = None,
        PtMsg::DeleteYes => {
            if let Some(name) = d.delete.take() {
                fx.push(Effect::Portainer(PtEffect::Delete(name)));
            }
        }
        PtMsg::Saved(Ok(())) => {
            // A renamed Portainer keeps its open page.
            if let Some(PtForm {
                original: Some(old),
                name,
                ..
            }) = d.form.take()
            {
                for p in m.pt_pages.iter_mut().filter(|p| p.name == old) {
                    p.name = name.trim().to_string();
                }
                if let Some(r) = m.portainers.iter_mut().find(|r| r.p.name == old) {
                    r.p.name = name.trim().to_string();
                }
            }
            d.delete = None;
            fx.push(Effect::LoadHosts);
        }
        PtMsg::Saved(Err(e)) => {
            match &mut d.form {
                Some(f) => {
                    f.saving = false;
                    f.error = Some(e);
                }
                None => say(m, e),
            }
            fx.push(Effect::LoadHosts);
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
