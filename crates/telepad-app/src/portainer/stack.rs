//! Stack pages and actions on stacks and containers.

use super::*;

/// Stack page, actions and their confirmation.
pub(super) fn stack(
    m: &mut Model,
    d: &mut PtDraft,
    fx: &mut Vec<Effect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: PtMsg,
) {
    match msg {
        PtMsg::Ask {
            origin,
            act,
            title,
            type_name,
        } => {
            let Some(portainer) = origin_portainer(m, origin) else {
                return;
            };
            if needs_confirm(&act) {
                d.confirm = Some(PtConfirm {
                    portainer,
                    origin,
                    act,
                    title,
                    type_name,
                    typed: String::new(),
                });
            } else {
                fx.extend(run_action(m, &portainer, origin, act, title));
            }
        }
        PtMsg::ConfirmNo => d.confirm = None,
        PtMsg::ConfirmVolumes(v) => {
            if let Some(c) = &mut d.confirm
                && let Action::Container {
                    op: ContainerOp::Remove { volumes },
                    ..
                } = &mut c.act
            {
                *volumes = v;
            }
        }
        PtMsg::ConfirmYes => {
            let Some(c) = d.confirm.take() else {
                return;
            };
            // A stack delete runs only with its name typed.
            if !c.type_name.is_empty() && c.typed.trim() != c.type_name {
                d.confirm = Some(c);
                return;
            }
            fx.extend(run_action(m, &c.portainer, c.origin, c.act, c.title));
        }
        PtMsg::Acted {
            portainer,
            origin,
            act,
            title,
            result,
        } => {
            match origin {
                Origin::Page(page) => {
                    if let Some(pg) = m.pt_pages.iter_mut().find(|p| p.id == page) {
                        pg.busy = None;
                    }
                }
                Origin::Stack(ed) => {
                    if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == ed) {
                        e.busy = None;
                    }
                }
            }
            let ok = result.is_ok();
            match result {
                Ok(()) => say(m, format!("Portainer {portainer}: {title}: done")),
                Err(e) => say(m, format!("Portainer {portainer}: {title}: {e}")),
            }
            // A deleted stack's page closes.
            if ok && let Action::StackDelete { id, .. } = act {
                let gone: Vec<EditorId> = m
                    .pt_editors
                    .iter()
                    .filter(|e| e.portainer == portainer && e.stack_id == id)
                    .map(|e| e.id)
                    .collect();
                m.pt_editors.retain(|e| !gone.contains(&e.id));
                for g in gone {
                    d.editors.remove(&g);
                }
            }
            // What changed is read again: the stacks, and the containers shown.
            fx.extend(read(m, &portainer, None, now, say));
            let shown: Vec<EditorId> = m
                .pt_editors
                .iter()
                .filter(|e| e.portainer == portainer)
                .map(|e| e.id)
                .collect();
            for e in shown {
                fx.extend(load_containers(m, e));
            }
        }
        PtMsg::OpenStack {
            portainer,
            stack,
            tab,
        } => fx.extend(open_stack(m, d, &portainer, stack, tab)),
        PtMsg::OpenStackFor { alias, name } => {
            let found = stack_refs(m, &alias, &name);
            match found.len() {
                1 => {
                    let r = &found[0];
                    fx.extend(open_stack(
                        m,
                        d,
                        &r.portainer,
                        r.stack,
                        StackTab::Containers,
                    ));
                    return;
                }
                n if n > 1 => {
                    d.choose = Some(found);
                    return;
                }
                _ => {}
            }
            if m.portainers.is_empty() {
                say(
                    m,
                    format!(
                        "No Portainer registered: add the one that manages {alias} on the Portainers page"
                    ),
                );
                return;
            }
            // Not known yet: read the Portainers not read, then look again.
            let unread: Vec<String> = m
                .portainers
                .iter()
                .filter(|r| r.data.is_none())
                .map(|r| r.p.name.clone())
                .collect();
            if unread.is_empty() {
                say(
                    m,
                    format!("No registered Portainer has a stack {name} on {alias}"),
                );
            } else {
                m.pt_pending_open = Some((alias, name));
                for n in unread {
                    fx.extend(read(m, &n, None, now, say));
                }
            }
        }
        PtMsg::ChooseStack(pick) => {
            d.choose = None;
            if let Some(r) = pick {
                fx.extend(open_stack(
                    m,
                    d,
                    &r.portainer,
                    r.stack,
                    StackTab::Containers,
                ));
            }
        }
        PtMsg::SetTab { editor, tab } => {
            if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) {
                e.tab = tab;
            }
        }
        PtMsg::RefreshStack(editor) => {
            if let Some(name) = m
                .pt_editors
                .iter()
                .find(|e| e.id == editor)
                .map(|e| e.portainer.clone())
            {
                fx.extend(read(m, &name, None, now, say));
            }
            fx.extend(load_containers(m, editor));
        }
        PtMsg::StackContainers { editor, result } => {
            if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) {
                e.loading_containers = false;
                e.containers = Some(result);
            }
        }
        PtMsg::StackLoaded { editor, result } => {
            let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) else {
                return;
            };
            e.loading = false;
            match *result {
                Ok(detail) => {
                    e.error = None;
                    e.conflict = false;
                    let dr = d.editors.entry(editor).or_default();
                    dr.file = detail.file.clone();
                    dr.vars = detail.env.clone();
                    dr.review = false;
                    e.detail = Some(detail);
                }
                Err(err) => e.error = Some(err.to_string()),
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
