//! Portainer pages: list, reads, environments.

use super::*;

/// List and pages.
pub(super) fn page(
    m: &mut Model,
    d: &mut PtDraft,
    fx: &mut Vec<Effect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: PtMsg,
) {
    match msg {
        PtMsg::Loaded(Ok(list)) => {
            let old = std::mem::take(&mut m.portainers);
            m.portainers = list
                .into_iter()
                .map(|p| {
                    match old.iter().find(|r| r.p.name.eq_ignore_ascii_case(&p.name)) {
                        // Same server: what was read stays.
                        Some(r) if same_server(&r.p, &p) => PtRow { p, ..r.clone() },
                        _ => PtRow {
                            p,
                            status: PtStatus::Unknown,
                            data: None,
                            checked: None,
                            reading: false,
                        },
                    }
                })
                .collect();
            m.portainers_loaded = true;
            // A page whose Portainer was renamed follows it; a deleted one closes.
            m.pt_editors
                .retain(|e| m.portainers.iter().any(|r| r.p.name == e.portainer));
            m.pt_pages.retain_mut(|pg| {
                match m
                    .portainers
                    .iter()
                    .find(|r| r.p.name.eq_ignore_ascii_case(&pg.name))
                {
                    Some(r) => {
                        pg.name = r.p.name.clone();
                        true
                    }
                    None => false,
                }
            });
            // Pages and the open list read what they show.
            let mut want: Vec<String> = m.pt_pages.iter().map(|p| p.name.clone()).collect();
            if m.ws.is_open(Win::Portainers) {
                want.extend(m.portainers.iter().map(|r| r.p.name.clone()));
            }
            for name in want {
                if m.pt(&name)
                    .is_some_and(|r| r.checked.is_none() && !r.reading)
                {
                    fx.extend(read(m, &name, None, now, say));
                }
            }
        }
        PtMsg::Loaded(Err(e)) => say(m, format!("Portainers: {e}")),
        PtMsg::OpenList => {
            m.ws.open(Win::Portainers);
            let names: Vec<String> = m
                .portainers
                .iter()
                .filter(|r| r.checked.is_none() && !r.reading)
                .map(|r| r.p.name.clone())
                .collect();
            for n in names {
                fx.extend(read(m, &n, None, now, say));
            }
        }
        PtMsg::Open(name) => {
            let Some(row) = m.pt(&name) else {
                say(m, format!("Portainer '{name}' no longer exists"));
                return;
            };
            let name = row.p.name.clone();
            let fresh = row.checked.is_none() && !row.reading;
            match m.pt_pages.iter().find(|p| p.name == name) {
                // Its window comes to the front (#136).
                Some(p) => m.ws.open(Win::Portainer(p.id)),
                // Its window opens with the workspace sync.
                None => {
                    m.pt_pages_next += 1;
                    let id = m.pt_pages_next;
                    m.pt_pages.push(PtPage {
                        id,
                        name: name.clone(),
                        ..Default::default()
                    });
                }
            }
            if fresh {
                fx.extend(read(m, &name, None, now, say));
            }
        }
        PtMsg::ClosePage(id) => m.pt_pages.retain(|p| p.id != id),
        PtMsg::SelectStack { page, stack } => {
            if let Some(pg) = m.pt_pages.iter_mut().find(|p| p.id == page) {
                pg.stack = stack;
            }
        }
        PtMsg::Refresh(name) => fx.extend(read(m, &name, None, now, say)),
        PtMsg::RefreshAll => {
            let names: Vec<String> = m.portainers.iter().map(|r| r.p.name.clone()).collect();
            for n in names {
                fx.extend(read(m, &n, None, now, say));
            }
        }
        PtMsg::Read { name, result } => {
            let Some(at) = m
                .portainers
                .iter()
                .position(|r| r.p.name.eq_ignore_ascii_case(&name))
            else {
                return;
            };
            let row = &mut m.portainers[at];
            row.reading = false;
            row.checked = Some(now);
            match *result {
                Ok((snap, seen)) => {
                    row.status = PtStatus::Ok;
                    row.data = Some(snap);
                    // Trust on first use (or the accepted change): pin it.
                    if let Some(fp) = seen.filter(|fp| !row.p.fingerprint.eq_ignore_ascii_case(fp))
                    {
                        row.p.fingerprint = fp.clone();
                        fx.push(Effect::Portainer(PtEffect::Pin {
                            name: row.p.name.clone(),
                            fingerprint: fp,
                        }));
                    }
                }
                Err(e) => row.status = PtStatus::Error(e),
            }
            sync_stacks(m, &name);
            if let Some((alias, sname)) = m.pt_pending_open.clone()
                && !m.portainers.iter().any(|r| r.reading)
            {
                m.pt_pending_open = None;
                let found = stack_refs(m, &alias, &sname);
                match found.len() {
                    0 => say(
                        m,
                        format!("No registered Portainer has a stack {sname} on {alias}"),
                    ),
                    1 => fx.extend(open_stack(
                        m,
                        d,
                        &found[0].portainer,
                        found[0].stack,
                        StackTab::Containers,
                    )),
                    _ => d.choose = Some(found),
                }
            }
        }
        PtMsg::AcceptCert(name) => {
            let seen = match m.pt(&name).map(|r| &r.status) {
                Some(PtStatus::Error(ReadError::CertChanged { seen, .. })) => seen.clone(),
                _ => return,
            };
            fx.extend(read(m, &name, Some(seen), now, say));
        }
        PtMsg::SelectEnv { page, env } => {
            if let Some(p) = m.pt_pages.iter_mut().find(|p| p.id == page) {
                p.env = env;
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
