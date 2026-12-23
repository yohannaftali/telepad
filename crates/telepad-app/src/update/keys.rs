//! Authorized keys page.

use super::*;
use crate::state::Drafts;

/// Lists, add and revoke.
pub(super) fn keys(m: &mut Model, d: &mut Drafts, fx: &mut Vec<Effect>, now: Instant, msg: Msg) {
    match msg {
        Msg::KeysOpen => {
            if d.keys.is_none() {
                d.keys = Some(KeysDraft::default());
            }
            if m.auth_keys.is_empty() {
                fx.extend(load_keys(m, None));
            }
            if m.key_run.as_ref().is_some_and(|r| !r.running()) {
                m.key_run = None;
            }
        }
        Msg::KeysClose => {
            d.keys = None;
            if m.key_run.as_ref().is_some_and(|r| !r.running()) {
                m.key_run = None;
            }
        }
        Msg::KeysSelectAll(on) => {
            if let Some(k) = &mut d.keys {
                for i in k.listed(m) {
                    let e = &m.hosts[i].entry;
                    if let (Some(id), true) = (e.id, key_selectable(e)) {
                        if on {
                            k.selected.insert(id);
                        } else {
                            k.selected.remove(&id);
                        }
                    }
                }
            }
        }
        Msg::KeysToggle(id) => {
            if let Some(k) = &mut d.keys
                && m.hosts
                    .iter()
                    .any(|h| h.entry.id == Some(id) && key_selectable(&h.entry))
                && !k.selected.remove(&id)
            {
                k.selected.insert(id);
            }
        }
        Msg::KeysAsk(action) => {
            if let Some(k) = &mut d.keys
                && PublicKey::parse(&k.text).is_ok()
                && !k.chosen(m).is_empty()
                && !m.key_run.as_ref().is_some_and(KeyRun::running)
            {
                k.confirm = Some(action);
                k.typed.clear();
            }
        }
        Msg::AkLoad(aliases) => fx.extend(load_keys(m, aliases)),
        Msg::AkListed { alias, result } => {
            if m.hosts.iter().any(|h| h.entry.alias == alias) {
                let v = match result {
                    Ok(k) => crate::state::AkHost::Ready(k),
                    Err(e) => crate::state::AkHost::Failed(e),
                };
                m.auth_keys.insert(alias, v);
            }
        }
        Msg::AkTab(tab) => {
            if let Some(k) = &mut d.keys {
                k.tab = tab;
            }
            if tab == crate::state::KeysTab::MyKeys
                && m.my_keys.keys.is_none()
                && !m.my_keys.loading
            {
                fx.extend(my_keys(m, d, crate::mykeys::MkMsg::Load));
            }
        }
        Msg::MyKeys(mk) => fx.extend(my_keys(m, d, mk)),
        Msg::AkPrepare {
            action,
            line,
            aliases,
        } => {
            let k = d.keys.get_or_insert_with(KeysDraft::default);
            if k.confirm.is_none() && !m.key_run.as_ref().is_some_and(KeyRun::running) {
                k.text = line;
                k.selected = m
                    .hosts
                    .iter()
                    .filter(|h| {
                        aliases.iter().any(|a| *a == h.entry.alias) && key_selectable(&h.entry)
                    })
                    .filter_map(|h| h.entry.id)
                    .collect();
                k.tab = crate::state::KeysTab::AddRevoke;
                k.typed.clear();
                if PublicKey::parse(&k.text).is_ok() && !k.chosen(m).is_empty() {
                    k.confirm = Some(action);
                }
            }
        }
        Msg::KeysConfirmCancel => {
            if let Some(k) = &mut d.keys {
                k.confirm = None;
                k.typed.clear();
            }
        }
        Msg::KeysRun => {
            let Some(k) = &mut d.keys else { return };
            let Some(action) = k.confirm else { return };
            if k.typed.trim() != action.word() || m.key_run.as_ref().is_some_and(KeyRun::running) {
                return;
            }
            let Ok(key) = PublicKey::parse(&k.text) else {
                return;
            };
            let hosts: Vec<HostEntry> = k.chosen(m).into_iter().cloned().collect();
            let group = match telepad_domain::authorized_keys::check_group(&k.group) {
                Ok(g)
                    if g.is_empty()
                        || action != telepad_domain::authorized_keys::KeyAction::Add =>
                {
                    None
                }
                Ok(g) => Some(g),
                Err(e) => {
                    say(m, now, e);
                    return;
                }
            };
            k.confirm = None;
            k.typed.clear();
            if hosts.is_empty() {
                return;
            }
            m.key_run = Some(KeyRun {
                action,
                fingerprint: key.fingerprint(),
                comment: key.comment.clone(),
                results: hosts.iter().map(|h| (h.alias.to_string(), None)).collect(),
            });
            fx.push(Effect::ApplyKey {
                action,
                key,
                hosts,
                group,
            });
        }
        Msg::KeyResult { alias, outcome } => {
            let was_running = m.key_run.as_ref().is_some_and(KeyRun::running);
            if let Some(run) = &mut m.key_run
                && let Some(slot) = run
                    .results
                    .iter_mut()
                    .find(|(a, r)| *a == alias && r.is_none())
            {
                slot.1 = Some(outcome);
                if !run.running() {
                    let ok = run
                        .results
                        .iter()
                        .filter(|(_, r)| r.as_ref().is_some_and(KeyOutcome::ok))
                        .count();
                    let total = run.results.len();
                    let text = format!(
                        "{}: {ok} of {total} host(s) done{}",
                        run.action.title(),
                        if ok < total {
                            format!(", {} failed or refused", total - ok)
                        } else {
                            String::new()
                        }
                    );
                    say(m, now, text);
                }
            }
            // The run just finished: read the changed hosts again so the
            // lists show the result.
            let changed: Option<Vec<String>> = m
                .key_run
                .as_ref()
                .filter(|r| was_running && !r.running())
                .map(|r| r.results.iter().map(|(a, _)| a.clone()).collect());
            if let Some(c) = changed {
                fx.extend(load_keys(m, Some(c)));
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
