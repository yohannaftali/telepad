//! The only place the [`Model`] changes. No I/O: anything outside the
//! process is requested as an [`Effect`], and the current time is a parameter.

use std::time::{Duration, Instant};

use telepad_domain::authorized_keys::{KeyOutcome, PublicKey};
use telepad_domain::collector::{self, Job, Scope};
use telepad_domain::config::{Access, HostEntry};
use telepad_domain::docker_actions::{ComposeProject, Plan};
use telepad_domain::model::{Container, Manager};
use telepad_domain::store::{ImportMode, ImportSummary};
use telepad_domain::update::{CHECK_EVERY, CURRENT_VERSION, RETRY_AFTER_FAILURE, UpdateConfig};

use crate::msg::{Effect, Msg, PingJob};
use crate::state::{
    Editor, HostState, ImportDialog, KeyRun, KeysDraft, Model, PasteImport, RunInfoView, Seen,
    State, UpdatePhase, key_selectable,
};

/// Apply `msg` to `state` at time `now`; return the effects to run.
pub fn update(state: &mut State, msg: Msg, now: Instant) -> Vec<Effect> {
    // Workspaces and the Config page (#226, it may switch workspace) need
    // the whole state.
    let early = match msg {
        Msg::Wk(wk) => Err(workspaces(state, wk, now)),
        Msg::Config(c) => Err(config_msg(state, c, now)),
        other => Ok(other),
    };
    let msg = match early {
        Ok(msg) => msg,
        Err(fx) => return after_whole_state(state, fx, now),
    };
    let mut fx = Vec::new();
    let State {
        model: m,
        drafts: d,
    } = state;
    let hosts_changed = matches!(msg, Msg::HostsLoaded { .. });
    let raise = raise_target(&msg);
    let collected_host = matches!(msg, Msg::Collected(collector::Update::Done { .. }));
    match msg {
        Msg::Started {
            db_path,
            ssh_config_path,
            imported_from,
            update_config,
            ui_prefs,
            prefs,
            strategy,
        } => {
            match strategy {
                Ok(l) => {
                    crate::security::restore(m, &l.security);
                    m.strategy = l.strategy;
                    m.strategy_ok = true;
                    m.restored = l.facts.into_iter().map(|f| (f.alias.clone(), f)).collect();
                    m.paused_hosts = l.paused_hosts.into_iter().collect();
                }
                Err(e) => {
                    m.strategy = Default::default();
                    m.strategy_ok = false;
                    say(m, now, format!("Update strategy is not saved: {e}"));
                }
            }
            m.paused_at = m.strategy.paused.then_some(now);
            d.strategy = crate::state::StrategyDraft {
                form: m.strategy,
                ..Default::default()
            };
            set_ui_prefs(m, d, &ui_prefs);
            m.ws_legacy = ui_prefs.workspace.clone();
            match prefs {
                Ok(p) => {
                    m.wss = p;
                    m.prefs_ok = true;
                }
                Err(e) => {
                    m.wss = Default::default();
                    m.prefs_ok = false;
                    say(m, now, format!("Workspaces are not saved: {e}"));
                }
            }
            restore_current(m);
            m.ws_saved = (crate::workspace::layout(m), m.ws.sidebar_collapsed);
            fx.extend(start_page_sessions(m, d));
            if let Some(src) = imported_from {
                say(
                    m,
                    now,
                    format!("Created {} from {}", db_path.display(), src.display()),
                );
            }
            m.db_path = Some(db_path);
            m.ssh_config_path = Some(ssh_config_path);
            match update_config {
                Ok(c) => {
                    d.update_form = c.clone();
                    m.update.config = Some(c);
                }
                Err(e) => m.update.error = Some(format!("update settings: {e}")),
            }
            fx.push(Effect::LoadHosts);
            fx.push(Effect::Security(crate::security::ScEffect::Load));
            if m.update.enabled() {
                start_check(m, now, false, &mut fx);
            }
        }
        Msg::Fatal(e) => {
            m.fatal = Some(format!("Cannot open the host database: {e}"));
            m.fatal_newer = None;
        }
        Msg::FatalNewer(n) => {
            m.fatal = Some(n.explanation());
            m.fatal_newer = Some(n);
            let cfg = UpdateConfig::default();
            d.update_form = cfg.clone();
            m.update.config = Some(cfg);
        }
        Msg::NewerDb(v) => m.newer_db = Some(v),
        Msg::FatalUpdate => {
            if m.update.config.is_none() {
                let cfg = UpdateConfig::default();
                d.update_form = cfg.clone();
                m.update.config = Some(cfg);
            }
            if m.update.can_install()
                && let Some(c) = m.update.check.clone()
            {
                m.update.fatal_install = false;
                m.update.phase = UpdatePhase::Installing;
                m.update.error = None;
                fx.push(Effect::InstallUpdate(c));
            } else if m.update.phase == crate::state::UpdatePhase::Idle {
                m.update.fatal_install = true;
                start_check(m, now, true, &mut fx);
            }
        }
        Msg::OpenFolder(p) => fx.push(Effect::OpenFolder(p)),
        Msg::CopyText { text, notice } => fx.push(Effect::CopyText { text, notice }),
        Msg::Tick { busy } => {
            m.busy = busy;
            let every = if m.update.error.is_some() {
                RETRY_AFTER_FAILURE
            } else {
                CHECK_EVERY
            };
            if m.update.enabled() && elapsed(m.update.last_check, now) >= Some(every) {
                start_check(m, now, false, &mut fx);
            }
            if !m.strategy.paused {
                automatic(m, busy, now, &mut fx);
            }
            local_due(m, now, &mut fx);
        }
        Msg::LocalRefresh => collect_local(m, true, &mut fx),
        Msg::LocalCollected {
            result,
            elapsed,
            slow,
        } => {
            if slow && result.is_ok() {
                m.local_slow = Some(now);
            }
            let l = &mut m.local;
            l.loading = false;
            l.updated = Some(now);
            l.elapsed = Some(elapsed);
            match result {
                Ok(mut r) => {
                    if !slow && let Some(prev) = &l.report {
                        telepad_domain::local::keep_slow(&mut r, prev);
                    }
                    l.report = Some(*r);
                    l.error = None;
                }
                Err(e) => l.error = Some(collector::ReadError::other(e)),
            }
        }
        Msg::LocalTerminal => fx.push(Effect::OpenLocalTerminal),
        Msg::SetPaused(paused) => {
            if m.strategy.paused != paused {
                m.strategy.paused = paused;
                m.paused_at = paused.then_some(now);
                say(
                    m,
                    now,
                    if paused {
                        "Automatic checks paused — Refresh all still works"
                    } else {
                        "Automatic checks resumed"
                    },
                );
                save_strategy(m, &mut fx);
                if !paused {
                    // Catch up at once on what came due while paused.
                    m.last_refresh = None;
                    m.last_ping = None;
                }
            }
        }
        Msg::PauseHosts { aliases, paused } => {
            let mut n = 0;
            for a in aliases {
                if !m.hosts.iter().any(|h| h.entry.alias == a) {
                    continue;
                }
                let changed = if paused {
                    m.paused_hosts.insert(a.clone())
                } else {
                    m.paused_hosts.remove(&a)
                };
                if changed {
                    n += 1;
                    if m.strategy_ok {
                        fx.push(Effect::SaveHostPaused { alias: a, paused });
                    }
                }
            }
            if n > 0 {
                let what = if n == 1 {
                    "1 host".to_string()
                } else {
                    format!("{n} hosts")
                };
                say(
                    m,
                    now,
                    if paused && n == 1 {
                        format!("Paused {what} — its own Refresh still reads it")
                    } else if paused {
                        format!("Paused {what} — their own Refresh still reads them")
                    } else {
                        format!("Resumed {what}")
                    },
                );
                if !paused {
                    // Read at once on the next tick.
                    m.last_refresh = None;
                    m.last_ping = None;
                }
            }
        }
        Msg::StrategyOpen => {
            d.strategy = crate::state::StrategyDraft {
                form: m.strategy,
                error: None,
                host_filter: std::mem::take(&mut d.strategy.host_filter),
            };
            m.ws.open(crate::workspace::Win::Strategy);
        }
        Msg::StrategyReset => {
            d.strategy.form = telepad_domain::strategy::Strategy {
                paused: m.strategy.paused,
                ..Default::default()
            };
            d.strategy.error = None;
        }
        Msg::StrategySave => {
            let form = telepad_domain::strategy::Strategy {
                paused: m.strategy.paused,
                ..d.strategy.form
            };
            match form.validate() {
                Err(e) => d.strategy.error = Some(e),
                Ok(()) => {
                    d.strategy.error = None;
                    d.strategy.form = form;
                    if form != m.strategy {
                        m.strategy = form;
                        save_strategy(m, &mut fx);
                        say(m, now, "Update strategy saved");
                    }
                }
            }
        }
        Msg::Pinged(results) => pinged(m, results, now, &mut fx),

        // Asked for by the user: everything, not only what is due.
        Msg::RefreshAll => refresh_all(m, now, true, &mut fx),
        Msg::Refresh(i) => {
            if let Some(h) = m.hosts.get(i).filter(|h| !h.entry.unmonitored) {
                fx.push(Effect::Collect(vec![full(&h.entry)]));
            }
        }
        Msg::Ssh(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(match h.entry.access {
                    Access::Rdp => Effect::OpenRdp(h.entry.clone()),
                    Access::Ssh => Effect::OpenSsh(h.entry.clone()),
                });
            }
        }
        Msg::CopySsh(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(Effect::CopySshCommand(h.entry.clone()));
            }
        }
        Msg::BmcSetup(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(Effect::OpenBmcSetup(h.entry.clone()));
            }
        }
        Msg::DockerAction {
            host,
            container,
            action,
        } => {
            let found = m.hosts.get(host).and_then(|h| {
                let c = h
                    .report
                    .as_ref()?
                    .docker
                    .containers
                    .iter()
                    .find(|c| c.id == container)?;
                Some((h.entry.clone(), Plan::container(c, action)))
            });
            match found {
                Some((entry, Ok(plan))) => fx.push(Effect::OpenDockerAction(entry, plan)),
                Some((_, Err(e))) => say(m, now, e),
                None => say(m, now, "That container is gone; refresh the host"),
            }
        }
        Msg::StackAction {
            host,
            stack,
            action,
        } => {
            let found = m.hosts.get(host).and_then(|h| {
                let d = &h.report.as_ref()?.docker;
                let cs: Vec<&Container> =
                    d.containers.iter().filter(|c| c.stack == stack).collect();
                let first = cs.first()?;
                let plan = match d.stack_manager(&cs) {
                    Manager::Portainer { .. } => Err(format!(
                        "{stack} is a Portainer stack: change it in Portainer"
                    )),
                    Manager::Standalone => Err(format!("{stack} is not a compose stack")),
                    Manager::Compose { .. } => {
                        ComposeProject::from_container(first).and_then(|p| Plan::stack(&p, action))
                    }
                };
                Some((h.entry.clone(), plan))
            });
            match found {
                Some((entry, Ok(plan))) => fx.push(Effect::OpenDockerAction(entry, plan)),
                Some((_, Err(e))) => say(m, now, e),
                None => say(m, now, "That stack is gone; refresh the host"),
            }
        }
        Msg::ShowRunInfo { host, container } => {
            let found = m.hosts.get(host).and_then(|h| {
                let c = h
                    .report
                    .as_ref()?
                    .docker
                    .containers
                    .iter()
                    .find(|c| c.id == container)?;
                Some((h.entry.clone(), c.clone()))
            });
            if let Some((entry, c)) = found {
                d.run_info = Some(RunInfoView::Loading {
                    host: entry.alias.to_string(),
                    container: c.name.clone(),
                });
                fx.push(Effect::FetchRunInfo(entry, Box::new(c)));
            }
        }
        Msg::CloseRunInfo => d.run_info = None,
        Msg::SwarmService {
            host,
            service,
            action,
        } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let ok = sw.services.iter().any(|s| s.name == service);
                (
                    e,
                    if ok {
                        Plan::swarm_service(&service, action)
                    } else {
                        Err(gone("service"))
                    },
                )
            });
            open_plan(m, now, &mut fx, plan);
        }
        Msg::SwarmStackRemove { host, stack } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let ok = sw.stacks.iter().any(|(s, _)| *s == stack);
                (
                    e,
                    if ok {
                        Plan::swarm_stack_remove(&stack)
                    } else {
                        Err(gone("stack"))
                    },
                )
            });
            open_plan(m, now, &mut fx, plan);
        }
        Msg::SwarmNode {
            host,
            node_id,
            action,
        } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let plan = match sw.nodes.iter().find(|n| n.id == node_id) {
                    Some(n) => Plan::swarm_node(&n.id, &n.hostname, action),
                    None => Err(gone("node")),
                };
                (e, plan)
            });
            open_plan(m, now, &mut fx, plan);
        }
        Msg::KubeWorkload {
            host,
            namespace,
            name,
            action,
        } => {
            let plan = m.hosts.get(host).and_then(|h| {
                let k = h.report.as_ref()?.cluster.kube.as_ref()?;
                let plan = match k
                    .workloads
                    .iter()
                    .find(|w| w.namespace == namespace && w.name == name)
                {
                    Some(w) => Plan::kube_workload(&k.tool, w, action),
                    None => Err(gone("workload")),
                };
                Some((h.entry.clone(), plan))
            });
            open_plan(m, now, &mut fx, plan);
        }
        Msg::RunInfoLoaded(info) => {
            // Ignore a late answer for a window that was closed or replaced.
            if matches!(&d.run_info, Some(RunInfoView::Loading { container, .. }) if *container == info.container)
            {
                d.run_info = Some(RunInfoView::Ready(info));
            }
        }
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
        Msg::ShowOverview(page) => {
            m.overview = page;
            m.ws.open(match page {
                crate::state::OverviewPage::Hosts => crate::workspace::Win::Overview,
                crate::state::OverviewPage::Docker => crate::workspace::Win::Docker,
            });
        }
        Msg::Ws(w) => {
            m.ws.update(w);
        }
        Msg::SortBy(key) => d.sort = d.sort.clicked(key),
        Msg::SetCompactHostList(compact) => {
            if d.compact_host_list != compact {
                d.compact_host_list = compact;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::SetGroupByStatus(group) => {
            if d.group_by_status != group {
                d.group_by_status = group;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::SetOverviewCards(cards) => {
            if d.overview_cards != cards {
                d.overview_cards = cards;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::SetSort(sort) => d.sort = sort,
        Msg::SetTheme(theme) => {
            if d.theme != theme {
                d.theme = theme;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::SetEditorScheme(key) => {
            if d.editor_scheme != key {
                d.editor_scheme = key;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::SetEditorKeymap(key) => {
            if d.editor_keymap != key {
                d.editor_keymap = key;
                fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
            }
        }
        Msg::UiPrefsSaved(Ok(())) => {}
        Msg::PrefsSaved(Ok(())) => {}
        Msg::PrefsSaved(Err(e)) => say(m, now, format!("Cannot save the workspaces: {e}")),
        Msg::Wk(_) | Msg::Config(_) => {}
        Msg::UiPrefsSaved(Err(e)) => say(m, now, format!("Cannot save view settings: {e}")),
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
        Msg::Import => fx.push(Effect::PickImportFile),
        Msg::ImportSshConfig => fx.push(Effect::ReadUserSshConfig),
        Msg::ImportOpened(Ok((path, inventory))) => {
            if inventory.hosts.is_empty() {
                say(m, now, format!("No hosts found in {}", path.display()));
            } else {
                fx.push(Effect::PreviewImport {
                    inventory: inventory.clone(),
                    mode: ImportMode::Merge,
                });
                m.import = Some(ImportDialog {
                    path,
                    inventory,
                    mode: ImportMode::Merge,
                    preview: Ok(ImportSummary::default()),
                    skipped: Vec::new(),
                });
            }
        }
        Msg::ImportOpened(Err((path, e))) => {
            say(m, now, format!("Cannot import {}: {e}", path.display()));
        }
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
            let Some(k) = &mut d.keys else { return fx };
            let Some(action) = k.confirm else { return fx };
            if k.typed.trim() != action.word() || m.key_run.as_ref().is_some_and(KeyRun::running) {
                return fx;
            }
            let Ok(key) = PublicKey::parse(&k.text) else {
                return fx;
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
                    return fx;
                }
            };
            k.confirm = None;
            k.typed.clear();
            if hosts.is_empty() {
                return fx;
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
        Msg::PasteImport => d.paste = Some(PasteImport::default()),
        Msg::PasteCancel => d.paste = None,
        Msg::PasteFromClipboard => fx.push(Effect::ReadClipboard),
        Msg::ClipboardRead(r) => match (&mut d.paste, r) {
            (Some(p), Ok(text)) => {
                if !p.text.trim().is_empty() && !p.text.ends_with('\n') {
                    p.text.push('\n');
                }
                p.text.push_str(&text);
            }
            (Some(p), Err(e)) => p.problems = vec![format!("Cannot read the clipboard: {e}")],
            (None, _) => {}
        },
        Msg::PasteApply => {
            if let Some(p) = &d.paste {
                fx.push(Effect::ReadPasted(p.text.clone()));
            }
        }
        Msg::PasteRead {
            inventory,
            problems,
        } => {
            if let Some(p) = &mut d.paste {
                if inventory.hosts.is_empty() {
                    p.problems = problems;
                    p.problems.insert(0, "No hosts found in the text".into());
                } else {
                    d.paste = None;
                    fx.push(Effect::PreviewImport {
                        inventory: inventory.clone(),
                        mode: ImportMode::Merge,
                    });
                    m.import = Some(ImportDialog {
                        path: "pasted text".into(),
                        inventory,
                        mode: ImportMode::Merge,
                        preview: Ok(ImportSummary::default()),
                        skipped: problems,
                    });
                }
            }
        }
        Msg::ImportMode(mode) => {
            if let Some(dlg) = &mut m.import
                && dlg.mode != mode
            {
                dlg.mode = mode;
                fx.push(Effect::PreviewImport {
                    inventory: dlg.inventory.clone(),
                    mode,
                });
            }
        }
        Msg::ImportPreviewed(r) => {
            if let Some(dlg) = &mut m.import {
                dlg.preview = r;
            }
        }
        Msg::ImportApply => {
            if let Some(dlg) = &m.import
                && dlg.preview.is_ok()
            {
                fx.push(Effect::ApplyImport {
                    inventory: dlg.inventory.clone(),
                    mode: dlg.mode,
                });
            }
        }
        Msg::Imported(Ok(s)) => {
            if let Some(dlg) = m.import.take() {
                say(
                    m,
                    now,
                    format!(
                        "Imported {}: {} added, {} updated, {} unchanged, {} removed",
                        dlg.path.display(),
                        s.added,
                        s.updated,
                        s.unchanged,
                        s.removed.len()
                    ),
                );
            }
            fx.push(Effect::LoadHosts);
        }
        Msg::Imported(Err(e)) => {
            if let Some(dlg) = &mut m.import {
                dlg.preview = Err(format!("Import failed, nothing changed: {e}"));
            }
        }
        Msg::ImportCancel => m.import = None,
        Msg::Export => fx.push(Effect::PickExportFile),
        Msg::Exported(r) => {
            let text = match r {
                Ok((n, path)) => format!("Exported {n} hosts to {}", path.display()),
                Err(e) => format!("Export failed: {e}"),
            };
            say(m, now, text);
        }

        Msg::UpdateWindow(open) => m.update.window = open,
        Msg::UpdateCheck => start_check(m, now, true, &mut fx),
        Msg::UpdateInstall => {
            if m.update.can_install()
                && let Some(c) = m.update.check.clone()
            {
                m.update.phase = UpdatePhase::Installing;
                m.update.error = None;
                fx.push(Effect::InstallUpdate(c));
            }
        }
        Msg::UpdateLater => {
            m.update.later = true;
            m.update.window = false;
        }
        Msg::UpdateSaveSettings => {
            let c = UpdateConfig {
                repo: d.update_form.repo.trim().to_string(),
                ..d.update_form.clone()
            };
            match c.validate() {
                Ok(()) => fx.push(Effect::SaveUpdateConfig(c)),
                Err(e) => d.update_form_error = Some(e),
            }
        }
        Msg::UpdateSettingsSaved(Ok(c)) => {
            d.update_form_error = None;
            d.update_form = c.clone();
            m.update.config = Some(c);
            m.update.check = None;
            say(m, now, "Update settings saved");
            if m.update.enabled() {
                start_check(m, now, true, &mut fx);
            }
        }
        Msg::UpdateSettingsSaved(Err(e)) => d.update_form_error = Some(e),
        Msg::Restart => fx.push(Effect::Relaunch),
        Msg::OpenUrl(url) => fx.push(Effect::OpenUrl(url)),

        Msg::Collected(u) => collected(m, u, now, &mut fx),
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
                Ok(entries) => reconcile(m, entries, now, &mut fx),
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
        Msg::UpdateChecked(r) => {
            m.update.phase = UpdatePhase::Idle;
            let install_now = std::mem::take(&mut m.update.fatal_install);
            match r {
                Ok(c) => {
                    m.update.error = None;
                    if c.newer {
                        say(m, now, format!("Update {} available", c.version));
                    } else if m.update.manual {
                        say(m, now, format!("Telepad {CURRENT_VERSION} is up to date"));
                    }
                    m.update.check = Some(c);
                    // Automatic install: only a newer release with a download for
                    // this OS, and not after the user chose "Later".
                    let auto = m.update.config.as_ref().is_some_and(|c| c.auto_install);
                    if (install_now || (auto && !m.update.later))
                        && m.update.can_install()
                        && let Some(c) = m.update.check.clone()
                    {
                        m.update.phase = UpdatePhase::Installing;
                        fx.push(Effect::InstallUpdate(c));
                    } else if install_now && let Some(c) = &m.update.check {
                        m.update.error = Some(if !c.newer {
                            format!(
                                "Telepad {CURRENT_VERSION} is already the latest release ({}).",
                                c.version
                            )
                        } else {
                            format!(
                                "Release {} has no {} download.",
                                c.version,
                                telepad_domain::update::asset_name(&c.version)
                            )
                        });
                    }
                }
                Err(e) => {
                    if m.update.manual {
                        say(m, now, format!("Update check failed: {e}"));
                    }
                    m.update.error = Some(e);
                }
            }
        }
        Msg::UpdateInstalled(Ok(v)) => {
            say(m, now, format!("Updated to {v} — restart to use it"));
            m.update.phase = UpdatePhase::Installed(v);
        }
        Msg::UpdateInstalled(Err(e)) => {
            m.update.phase = UpdatePhase::Idle;
            say(m, now, format!("Update failed: {e}"));
            m.update.error = Some(e);
        }
        Msg::Notice(text) => say(m, now, text),
        Msg::Db(dm) => {
            let hosts = &m.hosts;
            let entry = |alias: &str| host_of(hosts, alias);
            fx.extend(
                crate::db::update(&mut m.db, &mut d.db, &mut m.db_next, &entry, dm)
                    .into_iter()
                    .map(Effect::Db),
            );
        }
        Msg::Files(fm) => {
            // Saving ~/.ssh/authorized_keys in the editor: read that host's
            // list again (#85).
            let reload = match &fm {
                crate::files::FmMsg::Editor {
                    id,
                    msg: crate::editor::EdMsg::Saved { tab, result: Ok(_) },
                } => m.files.iter().find(|s| s.id == *id).and_then(|s| {
                    s.editor
                        .tab(*tab)
                        .filter(|t| {
                            t.side == crate::files::Side::Remote
                                && t.path.ends_with("/.ssh/authorized_keys")
                        })
                        .map(|_| s.host.alias.clone())
                }),
                _ => None,
            };
            if let Some(alias) = reload {
                fx.extend(load_keys(m, Some(vec![alias.to_string()])));
            }
            let hosts = &m.hosts;
            let entry = |alias: &str| host_of(hosts, alias);
            fx.extend(
                crate::files::update(
                    &mut m.files,
                    &mut d.files,
                    &mut m.files_next,
                    &mut m.file_places,
                    &mut m.file_clip,
                    &mut m.file_shelf,
                    &entry,
                    fm,
                    now,
                )
                .into_iter()
                .map(Effect::Files),
            );
        }
        Msg::Logins(lm) => fx.extend(logins(m, d, lm, now)),
        Msg::Security(sm) => fx.extend(crate::security::update(
            m,
            &mut d.security,
            sm,
            now,
            &mut |m, t| say(m, now, t),
        )),
        Msg::Table(tm) => fx.extend(table_msg(m, now, tm)),
        Msg::Sets(sm) => {
            let loaded = matches!(sm, crate::sets::StMsg::Loaded(Ok(_)));
            fx.extend(crate::sets::update(m, &mut d.sets, sm, now, &mut |m, t| {
                say(m, now, t)
            }));
            if loaded {
                m.sets_loaded = true;
                fx.extend(start_pending_sets(m, d, now));
            }
        }
        Msg::Portainer(pm) => {
            let loaded = matches!(pm, crate::portainer::PtMsg::Loaded(Ok(_)));
            fx.extend(crate::portainer::update(
                m,
                &mut d.pt,
                pm,
                now,
                &mut |m, t| say(m, now, t),
            ));
            if loaded {
                fx.extend(start_pending_portainers(m, d, now));
            }
        }
        Msg::HostSync(hm) => {
            let db: Vec<_> = m.hosts.iter().map(|h| h.entry.clone()).collect();
            let (effects, follow) =
                crate::hostsync::update(&mut m.host_sync, &mut d.host_sync, &db, hm);
            fx.extend(effects.into_iter().map(Effect::HostSync));
            if follow.iter().any(|f| f == "reload-hosts") {
                fx.push(Effect::LoadHosts);
            }
        }
    }
    if hosts_changed && let Some(hs) = m.host_sync.as_mut() {
        let db: Vec<_> = m.hosts.iter().map(|h| h.entry.clone()).collect();
        crate::hostsync::refresh(hs, &db);
    }
    // Authorized keys reopened from the saved layout: read the lists once the
    // hosts are known.
    if hosts_changed && d.keys.is_some() && m.auth_keys.is_empty() {
        fx.extend(load_keys(m, None));
    }
    // The session windows of a restored layout, once the hosts are known.
    if hosts_changed {
        place_pending_host(m);
        fx.extend(start_pending_files(m, d, now));
        fx.extend(start_pending_logins(m, d, now));
        fx.extend(start_pending_sets(m, d, now));
    }
    if hosts_changed || collected_host {
        fx.extend(start_pending_dbs(m, d, now));
    }
    // A file window left in the background closes when its transfers end.
    fx.extend(close_finished_background(m, d, now));
    // Session windows follow their sessions; save the layout when it changed.
    let mut ws = std::mem::take(&mut m.ws);
    ws.sync(m);
    ws.sync_keys(d.keys.is_some());
    m.ws = ws;
    // Asked for a page that is already open (#136): restore and raise it.
    if let Some(w) = raise.and_then(|r| raise_win(m, r))
        && m.ws.is_open(w)
    {
        m.ws.open(w);
    }
    if m.db_path.is_some() {
        autosave(m, d, now, &mut fx);
    }
    fx
}

/// A message that leads the user to a page (#136).
enum Raise {
    Files(String),
    Editor(crate::files::FmId),
    EditorOf(String),
    Db(String),
    Logins(String),
    SetHosts(telepad_domain::config::SetKind, String),
    Host,
    Keys,
    HostSync,
}

fn raise_target(msg: &Msg) -> Option<Raise> {
    use crate::editor::EdMsg;
    use crate::files::FmMsg;
    Some(match msg {
        Msg::Files(FmMsg::Open(a)) => Raise::Files(a.clone()),
        Msg::Files(FmMsg::OpenFile { alias, .. }) => Raise::EditorOf(alias.clone()),
        Msg::Files(FmMsg::Editor {
            id,
            msg: EdMsg::Open { .. } | EdMsg::OpenPath { .. },
        })
        | Msg::Files(FmMsg::Diff(id)) => Raise::Editor(*id),
        Msg::Db(crate::db::DbMsg::Open(t)) => Raise::Db(t.key()),
        Msg::Logins(crate::logins::LgMsg::Open(a)) => Raise::Logins(a.clone()),
        Msg::Sets(crate::sets::StMsg::OpenHosts { kind, name }) => {
            let name = if name.eq_ignore_ascii_case(kind.none_name()) {
                String::new()
            } else {
                name.clone()
            };
            Raise::SetHosts(*kind, name)
        }
        Msg::Select(Some(_)) | Msg::SelectAlias(_) => Raise::Host,
        Msg::KeysOpen => Raise::Keys,
        Msg::HostSync(crate::hostsync::HsMsg::Open) => Raise::HostSync,
        _ => return None,
    })
}

fn raise_win(m: &Model, r: Raise) -> Option<crate::workspace::Win> {
    use crate::workspace::Win;
    Some(match r {
        Raise::Files(a) => Win::Files(m.files.iter().find(|s| s.host.alias == a)?.id),
        Raise::Editor(id) => Win::Editor(id),
        Raise::EditorOf(a) => Win::Editor(m.files.iter().find(|s| s.host.alias == a)?.id),
        Raise::Db(k) => Win::Db(m.db.iter().find(|s| s.target.key() == k)?.id),
        Raise::Logins(a) => Win::Logins(m.logins.iter().find(|s| s.alias == a)?.id),
        Raise::SetHosts(k, n) => {
            Win::SetHosts(m.set_pages.iter().find(|p| p.kind == k && p.name == n)?.id)
        }
        Raise::Host => Win::Host,
        Raise::Keys => Win::Keys,
        Raise::HostSync => Win::HostSync,
    })
}

/// Layout changes go to the current workspace (none while `<none>` is
/// current) and are written at most once a second; the sidebar goes to
/// `telepad.db` at once.
fn autosave(m: &mut Model, d: &crate::Drafts, now: Instant, fx: &mut Vec<Effect>) {
    let layout = crate::workspace::layout(m);
    if layout != m.ws_saved.0 {
        m.ws_saved.0 = layout.clone();
        let current = m.wss.current.clone();
        if let Some(slot) = m.wss.layout_mut(&current)
            && *slot != layout
        {
            *slot = layout;
            m.prefs_dirty = true;
        }
    }
    if m.ws.sidebar_collapsed != m.ws_saved.1 {
        m.ws_saved.1 = m.ws.sidebar_collapsed;
        fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
    }
    let due = m
        .prefs_written
        .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
    if m.prefs_dirty && due {
        write_prefs(m, now, fx);
    }
}

/// View settings read from `telepad.db` (start, Config page apply #226).
fn set_ui_prefs(m: &mut Model, d: &mut crate::Drafts, p: &telepad_domain::store::UiPrefs) {
    d.compact_host_list = p.compact_host_list;
    d.group_by_status = p.group_by_status;
    d.overview_cards = p.overview_cards;
    d.theme = p.theme;
    d.editor_scheme = p.editor_scheme.clone();
    d.editor_keymap = p.editor_keymap.clone();
    m.ws.sidebar_collapsed = p.sidebar_collapsed;
    m.ws_saved.1 = p.sidebar_collapsed;
}

fn write_prefs(m: &mut Model, now: Instant, fx: &mut Vec<Effect>) {
    m.prefs_dirty = false;
    if m.prefs_ok {
        m.prefs_written = Some(now);
        fx.push(Effect::SavePrefs(m.wss.clone()));
    }
}

/// Open the windows of the current workspace (`<own>` never used yet: the
/// Hosts page, maximized; `<none>`: nothing).
fn restore_current(m: &mut Model) {
    use telepad_domain::prefs::Current;
    let layout = m.wss.layout(&m.wss.current).map(str::to_string);
    match (&m.wss.current, layout) {
        (Current::None, _) | (_, None) => m.ws.restore(""),
        (Current::Own, Some(l)) => m.ws.restore_or_default(&l),
        (Current::Custom(_), Some(l)) => m.ws.restore(&l),
    }
}

/// Pages of a restored layout that hold a session start it again.
fn start_page_sessions(m: &mut Model, d: &mut crate::Drafts) -> Vec<Effect> {
    let mut fx = Vec::new();
    if m.ws.is_open(crate::workspace::Win::Keys) {
        d.keys = Some(KeysDraft::default());
        if !m.hosts.is_empty() {
            fx.extend(load_keys(m, None));
        }
    }
    if m.ws.is_open(crate::workspace::Win::HostSync) && m.host_sync.is_none() {
        let db: Vec<_> = m.hosts.iter().map(|h| h.entry.clone()).collect();
        let (effects, _) = crate::hostsync::update(
            &mut m.host_sync,
            &mut d.host_sync,
            &db,
            crate::hostsync::HsMsg::Open,
        );
        fx.extend(effects.into_iter().map(Effect::HostSync));
    }
    fx
}

/// Log info pages (#126).
fn logins(
    m: &mut Model,
    d: &mut crate::Drafts,
    msg: crate::logins::LgMsg,
    now: Instant,
) -> Vec<Effect> {
    use crate::logins::{LgEffect, LgMsg, LoginSession};
    use crate::workspace::Win;
    let entry = |m: &Model, alias: &str| {
        m.hosts
            .iter()
            .find(|h| h.entry.alias == alias)
            .map(|h| h.entry.clone())
    };
    let mut fx = Vec::new();
    match msg {
        LgMsg::Open(alias) => {
            if let Some(s) = m.logins.iter().find(|s| s.alias == alias) {
                m.ws.open(Win::Logins(s.id));
                return fx;
            }
            let Some(host) = entry(m, &alias) else {
                return fx;
            };
            if host.access != Access::Ssh {
                say(m, now, format!("{alias}: Log info needs SSH"));
                return fx;
            }
            m.logins_next += 1;
            let id = m.logins_next;
            m.logins.push(LoginSession {
                id,
                alias,
                loading: true,
                log: None,
                read_at: None,
                events: None,
                events_loading: true,
                events_at: None,
            });
            d.logins.insert(id, Default::default());
            fx.push(Effect::Logins(LgEffect::Read {
                id,
                host: host.clone(),
            }));
            fx.push(Effect::Logins(LgEffect::ReadEvents { id, host, days: 7 }));
        }
        LgMsg::Refresh(id) => {
            let Some(alias) = m
                .logins
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.alias.to_string())
            else {
                return fx;
            };
            let host = entry(m, &alias);
            let Some(s) = m.logins.iter_mut().find(|s| s.id == id) else {
                return fx;
            };
            let days = d.logins.get(&id).map_or(7, |x| x.days);
            match host {
                Some(host) if !s.loading => {
                    s.loading = true;
                    fx.push(Effect::Logins(LgEffect::Read {
                        id,
                        host: host.clone(),
                    }));
                    if !s.events_loading {
                        s.events_loading = true;
                        fx.push(Effect::Logins(LgEffect::ReadEvents { id, host, days }));
                    }
                }
                Some(_) => {}
                None => s.log = Some(Err(format!("{alias} is no longer in the host list"))),
            }
        }
        LgMsg::ReadEvents(id) => {
            let days = d.logins.get(&id).map_or(7, |x| x.days);
            let host = m
                .logins
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| entry(m, &s.alias));
            if let (Some(host), Some(s)) = (host, m.logins.iter_mut().find(|s| s.id == id))
                && !s.events_loading
            {
                s.events_loading = true;
                fx.push(Effect::Logins(LgEffect::ReadEvents { id, host, days }));
            }
        }
        LgMsg::EventsLoaded { id, result } => {
            let Some(alias) = m
                .logins
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.alias.to_string())
            else {
                return fx;
            };
            let read = match *result {
                Ok(out) => match telepad_domain::security::parse::runs(&out)
                    .into_iter()
                    .next()
                {
                    Some(run) => {
                        let empty = Default::default();
                        Ok(telepad_domain::seclog::read(
                            &run,
                            &m.security.settings,
                            m.security.baselines.get(&alias).unwrap_or(&empty),
                        ))
                    }
                    None => Err("the host did not answer the log read".to_string()),
                },
                Err(e) => Err(e),
            };
            if let Ok(r) = &read {
                m.security
                    .hosts
                    .entry(alias.clone())
                    .or_default()
                    .log_findings
                    .clone_from(&r.findings);
                crate::security::refresh(m, &alias, now);
            }
            if let Some(s) = m.logins.iter_mut().find(|s| s.id == id) {
                s.events_loading = false;
                s.events_at = Some(now);
                s.events = Some(read);
            }
        }
        LgMsg::ApprovePages(id) => {
            let Some(s) = m.logins.iter().find(|s| s.id == id) else {
                return fx;
            };
            let alias = s.alias.clone();
            let Some(Ok(read)) = &s.events else {
                return fx;
            };
            let items = telepad_domain::seclog::page_items(read);
            let at = m.security.clock;
            let b = m.security.baselines.entry(alias.clone()).or_default();
            for it in &items {
                b.approve(it, at);
            }
            let fresh = telepad_domain::seclog::LogRead {
                findings: Vec::new(),
                ..read.clone()
            };
            fx.push(Effect::Security(crate::security::ScEffect::Approve {
                alias: alias.clone(),
                items: items.clone(),
            }));
            fx.push(Effect::Security(crate::security::ScEffect::Log(
                telepad_domain::history::Entry {
                    kind: telepad_domain::history::Kind::Security,
                    host: alias.clone(),
                    title: format!("Approved {} web pages", items.len().saturating_sub(1)),
                    detail: items
                        .iter()
                        .map(|i| i.key.clone())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    ..Default::default()
                },
            )));
            // The findings again, against the new known pages.
            let b = m
                .security
                .baselines
                .get(&alias)
                .cloned()
                .unwrap_or_default();
            let findings = telepad_domain::seclog::refind(&fresh, &m.security.settings, &b);
            m.security
                .hosts
                .entry(alias.clone())
                .or_default()
                .log_findings
                .clone_from(&findings);
            if let Some(s) = m.logins.iter_mut().find(|s| s.id == id)
                && let Some(Ok(r)) = s.events.as_mut()
            {
                r.findings = findings;
            }
            crate::security::refresh(m, &alias, now);
        }
        LgMsg::Loaded { id, result } => {
            let Some(s) = m.logins.iter_mut().find(|s| s.id == id) else {
                return fx;
            };
            s.loading = false;
            s.read_at = Some(now);
            if let Ok(log) = &*result
                && let Some(l) = log.this_session()
                && !l.fingerprint.is_empty()
            {
                m.telepad_key.insert(s.alias.clone(), l.fingerprint.clone());
            }
            s.log = Some(*result);
        }
        LgMsg::Close(id) => {
            m.logins.retain(|s| s.id != id);
            d.logins.remove(&id);
        }
        LgMsg::Access { id, register } => {
            let host = m
                .logins
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| entry(m, &s.alias));
            if let Some(host) = host {
                fx.push(Effect::Logins(LgEffect::Terminal { host, register }));
            }
        }
    }
    fx
}

/// Log info pages of a restored layout: read them again; a host that is
/// gone (or has no SSH) is left out.
fn start_pending_logins(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    let mut fx = Vec::new();
    if m.hosts.is_empty() {
        return fx;
    }
    for (key, alias, _) in m.ws.pending_of("logins:") {
        let ssh = m
            .hosts
            .iter()
            .any(|h| h.entry.alias == alias && h.entry.access == Access::Ssh);
        if !ssh {
            m.ws.drop_pending(&key);
            continue;
        }
        fx.extend(logins(m, d, crate::logins::LgMsg::Open(alias), now));
    }
    fx
}

/// "Hosts - [name]" pages of a restored layout (#144, #145), once the
/// groups / clusters are known; one that no longer exists is left out.
/// "Portainer - [name]" pages of a restored layout (#171), once the
/// Portainers are read.
fn start_pending_portainers(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    let mut fx = Vec::new();
    if !m.portainers_loaded {
        return fx;
    }
    for (key, name, _) in m.ws.pending_of("portainer:") {
        if m.pt(&name).is_none() {
            m.ws.drop_pending(&key);
            continue;
        }
        fx.extend(crate::portainer::update(
            m,
            &mut d.pt,
            crate::portainer::PtMsg::Open(name),
            now,
            &mut |m, t| say(m, now, t),
        ));
    }
    fx
}

fn start_pending_sets(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    use telepad_domain::config::SetKind;
    let mut fx = Vec::new();
    if !m.sets_loaded {
        return fx;
    }
    for kind in SetKind::ALL {
        for (key, name, _) in m.ws.pending_of(&format!("{}:", kind.as_str())) {
            let known = name.eq_ignore_ascii_case(kind.none_name())
                || crate::sets::list(m, kind).iter().any(|s| s.name == name);
            if !known {
                m.ws.drop_pending(&key);
                continue;
            }
            let shown = if name.eq_ignore_ascii_case(kind.none_name()) {
                String::new()
            } else {
                name.clone()
            };
            fx.extend(crate::sets::update(
                m,
                &mut d.sets,
                crate::sets::StMsg::OpenHosts { kind, name },
                now,
                &mut |m, t| say(m, now, t),
            ));
            // Restored with the workspace (#169): Back goes to Groups / Clusters.
            if let Some(p) = m
                .set_pages
                .iter_mut()
                .find(|p| p.kind == kind && p.name == shown)
            {
                p.parent = crate::workspace::Win::Sets(kind);
            }
        }
    }
    fx
}

/// Select the host of a restored layout (its window is put back by
/// `Workspace::sync`); a host that no longer exists is left out.
fn place_pending_host(m: &mut Model) {
    let Some(alias) = m.ws.pending_host() else {
        return;
    };
    match m.hosts.iter().position(|h| h.entry.alias == alias) {
        Some(i) => m.selected = Some(i),
        None => {
            m.ws.drop_pending(&format!("host:{}", crate::workspace::esc(&alias)))
        }
    }
}

/// File and editor windows of a restored layout (#99): connect them again
/// with their folders and files; a host that is gone is left out.
fn start_pending_files(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    use crate::files::{FmMsg, Side};
    let mut fx = Vec::new();
    if m.hosts.is_empty() {
        return fx;
    }
    let files = m.ws.pending_of("files:");
    let editors = m.ws.pending_of("editor:");
    let mut aliases: Vec<String> = files.iter().map(|(_, a, _)| a.clone()).collect();
    for (_, a, _) in &editors {
        if !aliases.contains(a) {
            aliases.push(a.clone());
        }
    }
    let mut gone = Vec::new();
    for alias in aliases {
        let file_key = format!("files:{}", crate::workspace::esc(&alias));
        let edit_key = format!("editor:{}", crate::workspace::esc(&alias));
        if host_of(&m.hosts, &alias).is_none() {
            m.ws.drop_pending(&file_key);
            m.ws.drop_pending(&edit_key);
            gone.push(alias);
            continue;
        }
        if m.files
            .iter()
            .any(|s| s.host.alias == alias && !s.background)
        {
            continue;
        }
        let folders = files
            .iter()
            .find(|(k, _, _)| *k == file_key)
            .and_then(|(_, _, data)| match data.as_slice() {
                [l, r, ..] if !l.is_empty() && !r.is_empty() => Some((l.clone(), r.clone())),
                _ => None,
            });
        // Tabs of the panes (#251), after the two folders.
        let tabs: Vec<crate::files::SavedTab> = files
            .iter()
            .find(|(k, _, _)| *k == file_key)
            .map(|(_, _, data)| {
                let saved = data.iter().skip(2);
                saved
                    .filter_map(|t| crate::files::SavedTab::parse(t))
                    .collect()
            })
            .unwrap_or_default();
        let edit: Vec<(Side, String)> = editors
            .iter()
            .find(|(k, _, _)| *k == edit_key)
            .map(|(_, _, data)| {
                data.iter()
                    .filter_map(|t| {
                        let side = match t.chars().next()? {
                            'L' => Side::Local,
                            'R' => Side::Remote,
                            _ => return None,
                        };
                        let path = &t[1..];
                        (!path.is_empty()).then(|| (side, path.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let hosts = &m.hosts;
        let entry = |a: &str| host_of(hosts, a);
        fx.extend(
            crate::files::update(
                &mut m.files,
                &mut d.files,
                &mut m.files_next,
                &mut m.file_places,
                &mut m.file_clip,
                &mut m.file_shelf,
                &entry,
                FmMsg::Restore {
                    alias,
                    folders,
                    tabs,
                    edit,
                },
                now,
            )
            .into_iter()
            .map(Effect::Files),
        );
    }
    if !gone.is_empty() {
        say(
            m,
            now,
            format!(
                "Not in the inventory any more, file window left out: {}",
                gone.join(", ")
            ),
        );
    }
    fx
}

/// Database windows of a restored layout (#99), once their host has been
/// checked: the target is looked up again (a container's address can
/// change); one that is gone is left out with a note. A host that could not
/// be checked gets the saved target (its window shows the connect error).
fn start_pending_dbs(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    use telepad_domain::db::{DbTarget, Engine};
    let mut fx = Vec::new();
    if m.hosts.is_empty() {
        return fx;
    }
    let mut notes = Vec::new();
    for (key, _, data) in m.ws.pending_of("db:") {
        let [engine, host, container, address, port, database, schema] = data.as_slice() else {
            m.ws.drop_pending(&key);
            continue;
        };
        let (Some(engine), Ok(port)) = (Engine::parse(engine), port.parse::<u16>()) else {
            m.ws.drop_pending(&key);
            continue;
        };
        let saved = DbTarget {
            engine,
            host: host.clone(),
            container: container.clone(),
            container_id: String::new(),
            address: address.clone(),
            port,
        };
        if m.db.iter().any(|s| s.target.key() == saved.key()) {
            continue;
        }
        // This computer's databases (#129) are opened as saved: the window
        // shows the connect error when the server is gone.
        let local = host == telepad_domain::config::LOCAL_ALIAS;
        let found = m.hosts.iter().find(|h| h.entry.alias == *host);
        let Some(h) = found.or(local.then_some(&m.local)) else {
            m.ws.drop_pending(&key);
            notes.push(saved.title());
            continue;
        };
        let target = match (&h.report, &h.error) {
            _ if local => saved,
            (Some(r), _) => {
                match crate::db::host_db_targets(host, r)
                    .into_iter()
                    .find(|t| t.key() == saved.key())
                {
                    Some(t) => t,
                    None => {
                        m.ws.drop_pending(&key);
                        notes.push(saved.title());
                        continue;
                    }
                }
            }
            (None, Some(_)) => saved,
            (None, None) => continue,
        };
        let hosts = &m.hosts;
        let entry = |a: &str| host_of(hosts, a);
        fx.extend(
            crate::db::update(
                &mut m.db,
                &mut d.db,
                &mut m.db_next,
                &entry,
                crate::db::DbMsg::Restore {
                    target,
                    database: database.clone(),
                    schema: schema.clone(),
                },
            )
            .into_iter()
            .map(Effect::Db),
        );
    }
    if !notes.is_empty() {
        say(
            m,
            now,
            format!("Database gone, window left out: {}", notes.join(", ")),
        );
    }
    fx
}

/// Background file windows (#99) whose transfers ended: close them.
fn close_finished_background(m: &mut Model, d: &mut crate::Drafts, now: Instant) -> Vec<Effect> {
    let done: Vec<(crate::files::FmId, String)> = m
        .files
        .iter()
        .filter(|s| s.background && s.running_transfers() == 0)
        .map(|s| (s.id, s.host.alias.to_string()))
        .collect();
    let mut fx = Vec::new();
    for (id, alias) in done {
        let hosts = &m.hosts;
        let entry = |a: &str| host_of(hosts, a);
        fx.extend(
            crate::files::update(
                &mut m.files,
                &mut d.files,
                &mut m.files_next,
                &mut m.file_places,
                &mut m.file_clip,
                &mut m.file_shelf,
                &entry,
                crate::files::FmMsg::Discard(id),
                now,
            )
            .into_iter()
            .map(Effect::Files),
        );
        say(m, now, format!("Background transfers to {alias} finished"));
    }
    fx
}

/// My keys tab (#101); Add to hosts fills the Add / revoke form.
fn my_keys(m: &mut Model, d: &mut crate::Drafts, msg: crate::mykeys::MkMsg) -> Vec<Effect> {
    let files: Vec<String> = m
        .hosts
        .iter()
        .filter_map(|h| h.entry.identity_file.clone())
        .filter(|f| !f.trim().is_empty())
        .collect();
    let k = d.keys.get_or_insert_with(KeysDraft::default);
    let (fx, add) = crate::mykeys::update(&mut m.my_keys, &mut k.mine, files, msg);
    if let Some(line) = add
        && k.confirm.is_none()
    {
        k.text = line;
        k.tab = crate::state::KeysTab::AddRevoke;
    }
    fx.into_iter().map(Effect::MyKeys).collect()
}

/// File transfers running in the background (#99), for the status bar.
pub fn background_transfers(m: &Model) -> usize {
    m.files
        .iter()
        .filter(|s| s.background)
        .map(|s| s.running_transfers())
        .sum()
}

/// What leaving the workspace would throw away (#99): (window, what) per
/// line, and how many transfers keep running. `quit`: Telepad closes, so
/// running transfers are lost too.
pub fn leave_losses(state: &State, quit: bool) -> (Vec<(String, String)>, usize) {
    let (m, d) = (&state.model, &state.drafts);
    let mut v: Vec<(String, String)> = Vec::new();
    let mut running = 0;
    for s in &m.files {
        let win = format!("Files – {}", s.host.alias);
        if let Some(fd) = d.files.get(&s.id) {
            for w in crate::files::unsaved(s, fd) {
                v.push((win.clone(), w));
            }
        }
        let n = s.running_transfers();
        if quit && n > 0 {
            v.push((win, format!("{n} running transfer(s), cancelled")));
        }
        running += n;
    }
    for s in &m.db {
        if let Some(dd) = d.db.get(&s.id) {
            for w in crate::db::unsaved(s, dd) {
                v.push((format!("Database – {}", s.target.title()), w));
            }
        }
    }
    if quit && m.config.applying.is_some() {
        v.push((
            "Config".into(),
            "Import still being applied; its workspaces and Update Strategy are lost".into(),
        ));
    }
    if let Some(hs) = &m.host_sync {
        let n = hs.pending_count();
        if n > 0 {
            v.push((
                "Host Management".into(),
                format!("{n} change(s) not applied, discarded"),
            ));
        }
        if d.host_sync.form.is_some() {
            v.push(("Host Management".into(), "Host form, not saved".into()));
        }
    }
    if let Some(k) = &d.keys {
        if !k.text.trim().is_empty() {
            v.push(("Authorized keys".into(), "Pasted key, not added".into()));
        }
        if !k.selected.is_empty() {
            v.push((
                "Authorized keys".into(),
                format!("{} server(s) chosen", k.selected.len()),
            ));
        }
        if k.confirm.is_some() {
            v.push((
                "Authorized keys".into(),
                "Add / revoke waiting for confirmation".into(),
            ));
        }
        if k.mine.generate.is_some() {
            v.push(("My keys".into(), "Generate key pair, not done".into()));
        }
        if k.mine.convert.as_ref().is_some_and(|c| c.done.is_none()) {
            v.push(("My keys".into(), "Convert / export, not done".into()));
        }
    }
    if d.editor.is_some() {
        v.push(("Host editor".into(), "Host changes, not saved".into()));
    }
    if d.paste.is_some() {
        v.push(("Import".into(), "Pasted hosts, not imported".into()));
    }
    if m.import.is_some() {
        v.push(("Import".into(), "Import preview, not imported".into()));
    }
    if m.update.window && m.update.config.as_ref() != Some(&d.update_form) {
        v.push((
            "Software update".into(),
            "Settings changed, not saved".into(),
        ));
    }
    (v, if quit { 0 } else { running })
}

/// The workspace list (#94). Switching closes every window first (their
/// sessions end); unsaved editor tabs stop it and ask instead.
/// Window sync and autosave after a message handled with the whole state.
fn after_whole_state(state: &mut State, mut fx: Vec<Effect>, now: Instant) -> Vec<Effect> {
    let State {
        model: m,
        drafts: d,
    } = state;
    let mut ws = std::mem::take(&mut m.ws);
    ws.sync(m);
    ws.sync_keys(d.keys.is_some());
    m.ws = ws;
    if m.db_path.is_some() {
        autosave(m, d, now, &mut fx);
    }
    fx
}

fn workspaces(state: &mut State, wk: crate::workspace::WkMsg, now: Instant) -> Vec<Effect> {
    use crate::workspace::WkMsg;
    use telepad_domain::prefs::Current;
    let mut fx = Vec::new();
    match wk {
        WkMsg::Switch(to) => {
            let m = &state.model;
            if to == m.wss.current {
                return fx;
            }
            if let Current::Custom(l) = &to
                && !m.wss.custom.iter().any(|(x, _)| x == l)
            {
                return fx;
            }
            if ask_leave(state, Some(to.clone()), None) {
                return fx;
            }
            switch_to(state, to, now, &mut fx);
        }
        WkMsg::AskQuit => {
            if !ask_leave(state, None, None) {
                state.model.quit = true;
            }
        }
        WkMsg::LeaveBack => {
            state.drafts.ws_leave = None;
            state.drafts.ws_picker = Default::default();
        }
        WkMsg::LeaveYes => {
            let Some(ask) = state.drafts.ws_leave.take() else {
                return fx;
            };
            match ask.to {
                None => state.model.quit = true,
                Some(to) => {
                    switch_to(state, to, now, &mut fx);
                    if let Some(label) = ask.delete {
                        delete_workspace(state, &label, now, &mut fx);
                    }
                }
            }
        }
        WkMsg::Save => {
            let m = &mut state.model;
            if m.wss.current != Current::None {
                let layout = crate::workspace::layout(m);
                let current = m.wss.current.clone();
                if let Some(slot) = m.wss.layout_mut(&current) {
                    *slot = layout;
                }
                m.ws_saved.0 = crate::workspace::layout(m);
                write_prefs(m, now, &mut fx);
                say(m, now, format!("Workspace {} saved", current.label()));
            }
        }
        WkMsg::AskAdd => state.drafts.ws_add = Some(Default::default()),
        WkMsg::CancelAdd => state.drafts.ws_add = None,
        WkMsg::Add(label) => {
            let m = &mut state.model;
            match m.wss.check_label(&label) {
                Err(e) => {
                    let d = state.drafts.ws_add.get_or_insert_with(Default::default);
                    d.label = label;
                    d.error = Some(e);
                }
                Ok(l) => {
                    let layout = crate::workspace::layout(m);
                    m.wss.custom.push((l.clone(), layout.clone()));
                    m.wss.sort();
                    m.wss.current = Current::Custom(l.clone());
                    m.ws_saved.0 = layout;
                    state.drafts.ws_add = None;
                    write_prefs(m, now, &mut fx);
                    say(m, now, format!("Workspace {l} added"));
                }
            }
        }
        WkMsg::AskDelete(label) => state.drafts.ws_delete = Some(label),
        WkMsg::CancelDelete => state.drafts.ws_delete = None,
        WkMsg::Delete(label) => {
            state.drafts.ws_delete = None;
            if state.model.wss.current == Current::Custom(label.clone()) {
                if ask_leave(state, Some(Current::Own), Some(label.clone())) {
                    return fx;
                }
                switch_to(state, Current::Own, now, &mut fx);
            }
            delete_workspace(state, &label, now, &mut fx);
        }
    }
    fx
}

fn delete_workspace(state: &mut State, label: &str, now: Instant, fx: &mut Vec<Effect>) {
    let m = &mut state.model;
    let before = m.wss.custom.len();
    m.wss.custom.retain(|(l, _)| l != label);
    if m.wss.custom.len() != before {
        write_prefs(m, now, fx);
        say(m, now, format!("Workspace {label} deleted"));
    }
}

/// Something would be lost by leaving: show the list (#99) and wait for
/// Yes / Back. `to`: `None` = Telepad closes.
fn ask_leave(
    state: &mut State,
    to: Option<telepad_domain::prefs::Current>,
    delete: Option<String>,
) -> bool {
    let (items, background) = leave_losses(state, to.is_none());
    if items.is_empty() {
        return false;
    }
    state.drafts.ws_leave = Some(crate::state::LeaveAsk {
        to,
        delete,
        items,
        background,
    });
    true
}

/// Close every window and open the windows of `to`. Unsaved, uncommitted
/// and unapplied work is dropped (the user said Yes, or there was none);
/// file windows with running transfers stay in the background (#99).
fn switch_to(
    state: &mut State,
    to: telepad_domain::prefs::Current,
    now: Instant,
    fx: &mut Vec<Effect>,
) {
    use crate::files::FmMsg;
    // The current layout is already in its workspace (autosave). Closing
    // the windows below must not change it: nothing is current meanwhile.
    state.model.wss.current = telepad_domain::prefs::Current::None;
    let files: Vec<_> = state
        .model
        .files
        .iter()
        .filter(|s| !s.background)
        .map(|s| s.id)
        .collect();
    for id in files {
        fx.extend(update(state, Msg::Files(FmMsg::Background(id)), now));
    }
    let dbs: Vec<_> = state.model.db.iter().map(|s| s.id).collect();
    for id in dbs {
        fx.extend(update(state, Msg::Db(crate::db::DbMsg::Close(id)), now));
    }
    let pages: Vec<_> = state.model.set_pages.iter().map(|p| p.id).collect();
    for id in pages {
        fx.extend(update(
            state,
            Msg::Sets(crate::sets::StMsg::ClosePage(id)),
            now,
        ));
    }
    let logs: Vec<_> = state.model.logins.iter().map(|s| s.id).collect();
    for id in logs {
        fx.extend(update(
            state,
            Msg::Logins(crate::logins::LgMsg::Close(id)),
            now,
        ));
    }
    if state.model.host_sync.is_some() {
        fx.extend(update(
            state,
            Msg::HostSync(crate::hostsync::HsMsg::Close),
            now,
        ));
    }
    state.drafts.host_sync = Default::default();
    if state.drafts.keys.is_some() {
        fx.extend(update(state, Msg::KeysClose, now));
    }
    let State {
        model: m,
        drafts: d,
    } = state;
    // Dialogs with settings not applied go too (#99): the same config may be
    // edited from the next workspace.
    d.editor = None;
    d.paste = None;
    m.import = None;
    if let Some(c) = &m.update.config {
        d.update_form = c.clone();
    }
    d.update_form_error = None;
    m.selected = None;
    m.wss.current = to;
    restore_current(m);
    place_pending_host(m);
    fx.extend(start_page_sessions(m, d));
    fx.extend(start_pending_files(m, d, now));
    fx.extend(start_pending_dbs(m, d, now));
    fx.extend(start_pending_logins(m, d, now));
    let mut ws = std::mem::take(&mut m.ws);
    ws.sync(m);
    ws.sync_keys(d.keys.is_some());
    m.ws = ws;
    m.ws_saved.0 = crate::workspace::layout(m);
    write_prefs(m, now, fx);
    let running = background_transfers(m);
    if running > 0 {
        say(
            m,
            now,
            format!("{running} file transfer(s) keep running in the background"),
        );
    }
}

/// The table menu (#153): JSON to the clipboard, files through the save
/// dialog; a PDF above [`crate::grid::PDF_ASK_ABOVE`] rows asks first.
fn table_msg(m: &mut Model, now: Instant, tm: crate::grid::TableMsg) -> Vec<Effect> {
    use crate::grid::{Format, PDF_ASK_ABOVE, TableMsg};
    let export = |data: crate::grid::TableData, format: Format| match format {
        Format::Json => {
            let n = data.rows.len();
            Effect::CopyJson {
                data,
                notice: format!("Copied {n} row{} as JSON", if n == 1 { "" } else { "s" }),
            }
        }
        _ => Effect::ExportTable { data, format },
    };
    match tm {
        TableMsg::Export { data, format } => {
            if format == Format::Pdf && data.rows.len() > PDF_ASK_ABOVE {
                m.table_ask = Some((data, format));
                return vec![];
            }
            vec![export(data, format)]
        }
        TableMsg::Answer(yes) => match m.table_ask.take() {
            Some((data, format)) if yes => vec![export(data, format)],
            _ => vec![],
        },
        TableMsg::Exported(r) => {
            let text = match r {
                Ok((n, path)) => format!(
                    "Exported {n} row{} to {}",
                    if n == 1 { "" } else { "s" },
                    path.display()
                ),
                Err(e) => e,
            };
            say(m, now, text);
            vec![]
        }
    }
}

fn say(m: &mut Model, now: Instant, text: impl Into<String>) {
    m.message = Some((text.into(), now));
}

fn elapsed(since: Option<Instant>, now: Instant) -> Option<Duration> {
    since.map(|t| now.saturating_duration_since(t))
}

fn selected_id(m: &Model) -> Option<i64> {
    m.selected
        .and_then(|i| m.hosts.get(i))
        .and_then(|h| h.entry.id)
}

/// Collect every monitored host: everything when the user asked (`manual`),
/// otherwise only the tiers that are due (live metrics always).
/// RDP-only hosts follow the ping check when it is on (their collection is
/// a ping + port probe). Hosts paused one by one are left out, also from
/// Refresh all: only their own Refresh reads them.
fn refresh_all(m: &mut Model, now: Instant, manual: bool, fx: &mut Vec<Effect>) {
    let st = m.strategy;
    fx.push(Effect::Collect(
        m.hosts
            .iter()
            .filter(|h| !h.entry.unmonitored && !m.host_paused(h))
            .filter(|h| manual || !(st.ping.on && h.entry.access == Access::Rdp))
            .map(|h| Job {
                host: h.entry.clone(),
                scope: if manual {
                    Scope::FULL
                } else {
                    h.scope_at(now, &st)
                },
            })
            .collect(),
    ));
    m.last_refresh = Some(now);
}

/// What runs by itself on a tick (#122), unless paused: the live round when
/// it is due (with the tiers that are due), else hosts whose static / slow
/// tier came due on its own (live off or between rounds); and the ping round.
fn automatic(m: &mut Model, busy: usize, now: Instant, fx: &mut Vec<Effect>) {
    let st = m.strategy;
    if busy == 0 {
        if st.live.on && elapsed(m.last_refresh, now).is_none_or(|e| e >= st.live.every()) {
            refresh_all(m, now, false, fx);
        } else {
            let retry = st.ssh_retry_every();
            let jobs: Vec<Job> = m
                .hosts
                .iter()
                .filter(|h| {
                    !h.entry.unmonitored
                        && h.entry.access == Access::Ssh
                        && !h.loading
                        && !m.host_paused(h)
                })
                // Waiting for its first collection: the live round reads it.
                .filter(|h| h.updated.is_some() || !st.live.on)
                // A failing host is tried again only after the SSH retry time.
                .filter(|h| h.error.is_none() || elapsed(h.updated, now).is_none_or(|e| e >= retry))
                .filter_map(|h| {
                    let scope = h.scope_at(now, &st);
                    (scope.static_info || scope.slow).then(|| Job {
                        host: h.entry.clone(),
                        scope,
                    })
                })
                .collect();
            if !jobs.is_empty() {
                fx.push(Effect::Collect(jobs));
            }
        }
    }
    if st.ping.on && !m.pinging && elapsed(m.last_ping, now).is_none_or(|e| e >= st.ping.every()) {
        m.last_ping = Some(now);
        let mut ping = Vec::new();
        let mut rdp = Vec::new();
        for h in m
            .hosts
            .iter()
            .filter(|h| !h.entry.unmonitored && !m.paused_hosts.contains(h.entry.alias.as_str()))
        {
            match h.entry.access {
                Access::Ssh => ping.push(PingJob {
                    host: h.entry.clone(),
                    port: h.no_ping,
                }),
                Access::Rdp => rdp.push(full(&h.entry)),
            }
        }
        if !rdp.is_empty() {
            fx.push(Effect::Collect(rdp));
        }
        if !ping.is_empty() {
            m.pinging = true;
            fx.push(Effect::Ping(ping));
        }
    }
}

/// What a ping / SSH port check found, for the host page (#125).
fn note_reach(h: &mut HostState, reach: collector::Reach, now: Instant) {
    use collector::Reach;
    let ms = match reach {
        Reach::Ping(ms) => Some(ms),
        Reach::Port | Reach::Silent => None,
        Reach::Unchecked | Reach::Indirect => return,
    };
    h.ping = Some(ms);
    h.ping_at = Some(now);
    h.port_open = reach == Reach::Port;
    if ms.is_some() {
        h.ping_replied = true;
    }
}

/// A ping round came back. A host that answered ping checks before and now
/// misses two in a row is marked down at once (no SSH timeout); a host that
/// was down and answers again (ping, or its SSH port for hosts that drop
/// ping, #125) is collected now. Hosts behind a proxy are not checked.
fn pinged(
    m: &mut Model,
    results: Vec<(String, collector::Reach)>,
    now: Instant,
    fx: &mut Vec<Effect>,
) {
    use collector::Reach;
    m.pinging = false;
    let st = m.strategy;
    let mut jobs = Vec::new();
    for (alias, reach) in results {
        // Paused while the round ran: leave it as it is.
        if m.paused_hosts.contains(&alias) {
            continue;
        }
        let Some(h) = m.hosts.iter_mut().find(|h| h.entry.alias == alias) else {
            continue;
        };
        if matches!(reach, Reach::Indirect | Reach::Unchecked) {
            continue;
        }
        note_reach(h, reach, now);
        if reach.up() {
            if matches!(reach, Reach::Ping(_)) {
                h.ping_misses = 0;
            }
            if h.no_ping {
                h.no_ping = false;
                if !st.paused && !h.loading && !h.entry.unmonitored {
                    jobs.push(Job {
                        host: h.entry.clone(),
                        scope: h.scope_at(now, &st),
                    });
                }
            }
        } else {
            h.ping_misses = h.ping_misses.saturating_add(1);
            if h.ping_replied && h.ping_misses >= 2 && !h.no_ping && !h.loading {
                h.no_ping = true;
                if h.error.is_none() {
                    h.error = Some(collector::ReadError::new(
                        collector::ReadErrorKind::Unreachable,
                        PING_DOWN,
                    ));
                    h.updated = Some(now);
                }
            }
        }
    }
    if !jobs.is_empty() {
        fx.push(Effect::Collect(jobs));
    }
}

/// Shown for a host the ping check found down.
pub const PING_DOWN: &str =
    "no ping reply — the host looks down (ping check); it is collected again when it answers";

fn save_strategy(m: &Model, fx: &mut Vec<Effect>) {
    if m.strategy_ok {
        fx.push(Effect::SaveStrategy(m.strategy));
    }
}

fn full(entry: &HostEntry) -> Job {
    Job {
        host: entry.clone(),
        scope: Scope::FULL,
    }
}

fn start_check(m: &mut Model, now: Instant, manual: bool, fx: &mut Vec<Effect>) {
    if m.update.phase != UpdatePhase::Idle {
        return;
    }
    let Some(c) = m.update.config.clone() else {
        return;
    };
    m.update.manual = manual;
    m.update.phase = UpdatePhase::Checking;
    m.update.last_check = Some(now);
    fx.push(Effect::CheckUpdate(c));
}

/// New host list from the database: keep results for unchanged hosts, keep
/// the selection, and collect anything new or changed.
fn reconcile(m: &mut Model, entries: Vec<HostEntry>, now: Instant, fx: &mut Vec<Effect>) {
    let selected = m.select_after_load.take().or_else(|| selected_id(m));
    let mut old = std::mem::take(&mut m.hosts);
    let mut to_poll = Vec::new();
    for entry in entries {
        let prev = old
            .iter()
            .position(|h| h.entry.id == entry.id)
            .map(|i| old.swap_remove(i));
        // Renamed: its security state follows the host (#237).
        if let Some(p) = &prev
            && p.entry.alias != entry.alias
        {
            crate::security::renamed(m, &p.entry.alias, &entry.alias, fx);
        }
        // Renamed: its favorites and open file window follow (#249).
        if let Some(p) = &prev
            && p.entry.alias != entry.alias
        {
            if let Some(f) = m.file_places.remove(p.entry.alias.as_str()) {
                m.file_places.insert(entry.alias.to_string(), f);
            }
            for s in m.files.iter_mut().filter(|s| s.host.id == entry.id) {
                s.host = entry.clone();
            }
        }
        // Renamed: the pause follows the host.
        if let Some(p) = &prev
            && p.entry.alias != entry.alias
            && m.paused_hosts.remove(p.entry.alias.as_str())
        {
            m.paused_hosts.insert(entry.alias.to_string());
            if m.strategy_ok {
                fx.push(Effect::SaveHostPaused {
                    alias: entry.alias.to_string(),
                    paused: true,
                });
            }
        }
        let state = match prev {
            Some(h) if h.entry == entry => h,
            // Only its group / cluster changed (#144, #145): nothing to read again.
            Some(mut h)
                if HostEntry {
                    group: entry.group.clone(),
                    cluster: entry.cluster.clone(),
                    ..h.entry.clone()
                } == entry =>
            {
                h.entry = entry;
                h
            }
            _ => {
                let mut h = HostState::new(entry);
                if let Some(f) = m.restored.remove(h.entry.alias.as_str()) {
                    restore(&mut h, f, now);
                }
                if !h.entry.unmonitored
                    && !m.strategy.paused
                    && !m.paused_hosts.contains(h.entry.alias.as_str())
                {
                    to_poll.push(Job {
                        host: h.entry.clone(),
                        scope: h.scope_at(now, &m.strategy),
                    });
                }
                h
            }
        };
        m.hosts.push(state);
    }
    m.restored.clear();
    let aliases: std::collections::BTreeSet<&str> =
        m.hosts.iter().map(|h| h.entry.alias.as_str()).collect();
    m.paused_hosts.retain(|a| aliases.contains(a.as_str()));
    if m.strategy_ok {
        fx.push(Effect::PruneFacts(
            m.hosts.iter().map(|h| h.entry.alias.to_string()).collect(),
        ));
    }
    m.selected = selected.and_then(|id| m.hosts.iter().position(|h| h.entry.id == Some(id)));
    if !to_poll.is_empty() {
        fx.push(Effect::Collect(to_poll));
    }
    if m.last_refresh.is_none() {
        m.last_refresh = Some(now);
    }
}

/// Last known facts from `update.db` for a host loaded for the first time:
/// shown at once, and their tier is not read again before it is due.
fn restore(h: &mut HostState, f: telepad_domain::strategy::SavedFacts, now: Instant) {
    if h.entry.access == Access::Rdp {
        return;
    }
    let mut r = telepad_domain::model::HostReport::default();
    if let Some((s, age)) = f.static_info {
        s.apply(&mut r);
        h.static_at = Some(Seen::ago(age, now));
    }
    if let Some((s, age)) = f.slow {
        s.apply(&mut r);
        h.slow_at = Some(Seen::ago(age, now));
    }
    h.known = Some(r);
}

fn collected(m: &mut Model, u: collector::Update, now: Instant, fx: &mut Vec<Effect>) {
    match u {
        collector::Update::Started(alias) => {
            if let Some(h) = m.hosts.iter_mut().find(|h| h.entry.alias == alias) {
                h.loading = true;
            }
        }
        collector::Update::Done {
            alias,
            result,
            scope,
            reach,
            elapsed,
        } => {
            if let Some(h) = m.hosts.iter_mut().find(|h| h.entry.alias == alias) {
                h.loading = false;
                h.updated = Some(now);
                h.elapsed = Some(elapsed);
                if !scope.ping_first {
                    h.ssh_at = Some(now);
                    h.ssh_fails = if result.is_ok() {
                        0
                    } else {
                        h.ssh_fails.saturating_add(1)
                    };
                }
                note_reach(h, reach, now);
                // #125: only a host that is really silent (or, behind a proxy,
                // failed SSH twice in a row) waits for the check before SSH; one
                // that drops ping but has its SSH port open is tried next round.
                h.no_ping = match reach {
                    collector::Reach::Silent => true,
                    collector::Reach::Indirect => scope.ping_first || h.ssh_fails >= 2,
                    _ => false,
                };
                match result {
                    Ok(mut r) => {
                        let prev = h.report.take().or_else(|| h.known.take());
                        h.known = None;
                        if let Some(prev) = &prev {
                            scope.carry_over(&mut r, prev);
                        }
                        if scope.static_info {
                            h.static_at = Some(Seen::at(now));
                        }
                        if scope.slow {
                            h.slow_at = Some(Seen::at(now));
                        }
                        if m.strategy_ok && !r.rdp_only && (scope.static_info || scope.slow) {
                            use telepad_domain::strategy::{Facts, SlowFacts, StaticFacts};
                            fx.push(Effect::SaveFacts(Facts {
                                alias: alias.clone(),
                                static_info: scope.static_info.then(|| StaticFacts::of(&r)),
                                slow: scope.slow.then(|| SlowFacts::of(&r)),
                            }));
                        }
                        // Rebooted since the last look: kernel, updates and the
                        // reboot flag have likely changed, so read everything next time.
                        let rebooted = prev
                            .and_then(|p| p.uptime_secs)
                            .zip(r.uptime_secs)
                            .is_some_and(|(before, after)| after < before);
                        if rebooted {
                            h.static_at = None;
                            h.slow_at = None;
                        }
                        h.report = Some(*r);
                        h.error = None;
                        crate::security::on_collected(
                            m,
                            &alias,
                            scope.static_info,
                            scope.slow,
                            now,
                            fx,
                        );
                    }
                    Err(e) => h.error = Some(e),
                }
            }
        }
    }
}

/// The host's Swarm, only on managers (workers cannot change the cluster).
fn swarm(m: &Model, host: usize) -> Option<(HostEntry, &telepad_domain::cluster::Swarm)> {
    let h = m.hosts.get(host)?;
    let sw = h.report.as_ref()?.cluster.swarm.as_ref()?;
    sw.manager.then(|| (h.entry.clone(), sw))
}

fn gone(what: &str) -> String {
    format!("That {what} is gone; refresh the host")
}

fn open_plan(
    m: &mut Model,
    now: Instant,
    fx: &mut Vec<Effect>,
    plan: Option<(HostEntry, Result<Plan, String>)>,
) {
    match plan {
        Some((entry, Ok(plan))) => fx.push(Effect::OpenDockerAction(entry, plan)),
        Some((_, Err(e))) => say(m, now, e),
        None => say(m, now, "Refresh the host first"),
    }
}

/// Hosts whose `authorized_keys` the page reads: saved, SSH, among `aliases`
/// (`None` = all). Marks them loading and returns the effect.
fn load_keys(m: &mut Model, aliases: Option<Vec<String>>) -> Option<Effect> {
    let hosts: Vec<HostEntry> = m
        .hosts
        .iter()
        .map(|h| &h.entry)
        .filter(|e| key_selectable(e))
        .filter(|e| {
            aliases
                .as_ref()
                .is_none_or(|a| a.iter().any(|a| *a == e.alias))
        })
        .cloned()
        .collect();
    if hosts.is_empty() {
        return None;
    }
    for h in &hosts {
        m.auth_keys
            .insert(h.alias.to_string(), crate::state::AkHost::Loading);
    }
    Some(Effect::ListKeys(hosts))
}

/// The inventory entry of `alias`, or this computer (#129) for
/// [`telepad_domain::config::LOCAL_ALIAS`]: file and database windows of My
/// Computer find their "host" the same way.
fn host_of(hosts: &[HostState], alias: &str) -> Option<HostEntry> {
    if alias == telepad_domain::config::LOCAL_ALIAS {
        return Some(HostEntry::local());
    }
    hosts
        .iter()
        .find(|h| h.entry.alias == alias)
        .map(|h| h.entry.clone())
}

/// Read this computer (#129) unless a read is running; `slow` also reads
/// the slow facts (#211).
fn collect_local(m: &mut Model, slow: bool, fx: &mut Vec<Effect>) {
    if m.local.loading {
        return;
    }
    m.local.entry = HostEntry::local();
    m.local.loading = true;
    fx.push(Effect::CollectLocal { slow });
}

/// My Computer is read while its page is open: once when it opens, then at
/// the Update Strategy's live interval (not while everything is paused).
fn local_due(m: &mut Model, now: Instant, fx: &mut Vec<Effect>) {
    if !m.ws.is_open(crate::workspace::Win::MyComputer) || m.local.loading {
        return;
    }
    let st = m.strategy;
    let due = match elapsed(m.local.updated, now) {
        None => true,
        Some(e) => !st.paused && st.live.on && e >= st.live.every(),
    };
    if due {
        // Slow facts on the first read and then at the slow interval.
        let slow = match elapsed(m.local_slow, now) {
            None => true,
            Some(e) => st.slow.on && e >= st.slow.every(),
        };
        collect_local(m, slow, fx);
    }
}

// ---------------------------------------------------------------- Config page (#226)

fn config_load(m: &Model) -> Effect {
    Effect::Config(crate::config::CfgEffect::Load {
        workspaces: m.wss.clone(),
        strategy: m.strategy,
        paused: m.paused_hosts.iter().cloned().collect(),
    })
}

/// The loaded configuration with the workspaces and the strategy as the app
/// holds them now (windows moved, hosts paused since the page loaded).
fn config_now(m: &Model) -> Option<telepad_domain::config_bundle::TelepadConfig> {
    let mut c = m.config.current.clone()?;
    c.workspaces = (&m.wss).into();
    let paused: Vec<String> = m.paused_hosts.iter().cloned().collect();
    c.strategy = telepad_domain::config_bundle::StrategyConf::of(&m.strategy, &paused);
    Some(c)
}

/// What applying `new` does. Replace also deletes the hosts whose name is no
/// alias: they are in the database, not in the document (#318).
fn config_areas(
    m: &Model,
    new: &telepad_domain::config_bundle::TelepadConfig,
    mode: telepad_domain::store::ImportMode,
) -> Vec<telepad_domain::config_bundle::AreaChange> {
    let Some(cur) = config_now(m) else {
        return Vec::new();
    };
    let mut areas = telepad_domain::config_bundle::preview(&cur, new, mode);
    if mode == telepad_domain::store::ImportMode::Replace
        && let Some(h) = areas.iter_mut().find(|a| a.area == "Hosts")
    {
        h.removed += m.config.unnamed.len();
    }
    areas
}

fn config_pending(
    m: &mut Model,
    source: crate::config::Source,
    config: telepad_domain::config_bundle::TelepadConfig,
    manifest: Option<telepad_domain::config_bundle::Manifest>,
    history: Vec<telepad_domain::history::Entry>,
    mode: telepad_domain::store::ImportMode,
) {
    let areas = config_areas(m, &config, mode);
    m.config.error = None;
    m.config.pending = Some(crate::config::Pending {
        source,
        config,
        manifest,
        history,
        mode,
        areas,
    });
}

/// The Config page: read, preview a form / JSON save or a zip import, apply
/// it and reload what the app holds of it (#226).
fn config_msg(state: &mut State, msg: crate::config::CfgMsg, now: Instant) -> Vec<Effect> {
    use crate::config::{CfgEffect, CfgMsg, Form, Source};
    use crate::workspace::Win;
    use telepad_domain::config_bundle::{self as cb, StrategyConf};
    use telepad_domain::store::ImportMode;
    let mut fx = Vec::new();
    let mut switch = None;
    {
        let State {
            model: m,
            drafts: d,
        } = &mut *state;
        match msg {
            CfgMsg::Open => {
                m.ws.open(Win::Config);
                if m.config.current.is_none() && !m.config.loading {
                    m.config.loading = true;
                    fx.push(config_load(m));
                }
            }
            CfgMsg::Refresh => {
                m.config.loading = true;
                m.config.error = None;
                fx.push(config_load(m));
            }
            CfgMsg::Loaded(Ok(b)) => {
                let crate::config::Read {
                    files,
                    config: c,
                    json,
                    unnamed,
                } = *b;
                m.config.unnamed = unnamed;
                m.config.loading = false;
                m.config.files = files;
                d.config.json = json;
                d.config.json_base = d.config.json.clone();
                d.config.form = Form::of(&c);
                d.config.form_base = d.config.form.clone();
                m.config.problems.clear();
                m.config.current = Some(c);
            }
            CfgMsg::Loaded(Err(e)) => {
                m.config.loading = false;
                m.config.error = Some(e);
            }
            CfgMsg::Tab(t) => d.config.tab = t,
            CfgMsg::SaveForm => {
                if let Some(base) = m.config.current.clone() {
                    match d.config.form.apply(&base) {
                        Err(ps) => m.config.error = Some(ps.join("; ")),
                        Ok(mut c) => {
                            // The workspaces and strategy as they are now
                            // (they may have changed since the page loaded).
                            c.workspaces = (&m.wss).into();
                            let paused: Vec<String> = m.paused_hosts.iter().cloned().collect();
                            c.strategy = StrategyConf::of(&m.strategy, &paused);
                            config_pending(m, Source::Form, c, None, vec![], ImportMode::Merge);
                        }
                    }
                }
            }
            CfgMsg::RevertForm => d.config.form = d.config.form_base.clone(),
            CfgMsg::SaveJson => fx.push(Effect::Config(CfgEffect::ReadJson {
                json: d.config.json.clone(),
                base: d.config.json_base.clone(),
            })),
            CfgMsg::JsonRead(r) => match r {
                Err(ps) => {
                    m.config.problems = ps;
                    m.config.pending = None;
                }
                Ok(read) => {
                    let (mut c, base) = *read;
                    m.config.problems.clear();
                    // Parts the user did not edit follow what the app holds
                    // now (windows moved, a host paused since loading).
                    if let Some(base) = base {
                        if c.workspaces == base.workspaces {
                            c.workspaces = (&m.wss).into();
                        }
                        if c.strategy == base.strategy {
                            let paused: Vec<String> = m.paused_hosts.iter().cloned().collect();
                            c.strategy = StrategyConf::of(&m.strategy, &paused);
                        }
                    }
                    config_pending(m, Source::Json, c, None, vec![], ImportMode::Replace);
                }
            },
            CfgMsg::RevertJson => {
                d.config.json = d.config.json_base.clone();
                m.config.problems.clear();
            }
            CfgMsg::Export => {
                if m.config.busy.is_none() {
                    m.config.busy = Some("Exporting…");
                    fx.push(Effect::Config(CfgEffect::Export {
                        workspaces: m.wss.clone(),
                        strategy: m.strategy,
                        paused: m.paused_hosts.iter().cloned().collect(),
                        history: d.config.with_history,
                    }));
                }
            }
            CfgMsg::Exported(r) => {
                m.config.busy = None;
                match r {
                    Ok(Some(p)) => {
                        say(m, now, format!("Configuration exported to {}", p.display()))
                    }
                    Ok(None) => {}
                    Err(e) => m.config.error = Some(format!("Export failed: {e}")),
                }
            }
            CfgMsg::PickImport => {
                if m.config.busy.is_none() {
                    m.config.busy = Some("Reading the zip…");
                    fx.push(Effect::Config(CfgEffect::PickImport));
                }
            }
            CfgMsg::ImportRead(Ok(Some((path, b)))) => {
                m.config.busy = None;
                let b = *b;
                config_pending(
                    m,
                    Source::Zip(path),
                    b.config,
                    Some(b.manifest),
                    b.history,
                    ImportMode::Merge,
                );
            }
            CfgMsg::ImportRead(Ok(None)) => m.config.busy = None,
            CfgMsg::ImportRead(Err(e)) => {
                m.config.busy = None;
                m.config.error = Some(e);
            }
            CfgMsg::Mode(mode) => {
                if let Some(mut p) = m.config.pending.take() {
                    p.mode = mode;
                    p.areas = config_areas(m, &p.config, mode);
                    m.config.pending = Some(p);
                }
            }
            CfgMsg::CancelPending => m.config.pending = None,
            CfgMsg::Apply => {
                if m.config.busy.is_none()
                    && let Some(p) = m.config.pending.take()
                {
                    m.config.busy = Some("Applying…");
                    m.config.notes.clear();
                    m.config.backups.clear();
                    fx.push(Effect::Config(CfgEffect::Apply {
                        config: Box::new(p.config.clone()),
                        mode: p.mode,
                        history: p.history.clone(),
                    }));
                    m.config.applying = Some(p);
                }
            }
            CfgMsg::Applied(Err(e)) => {
                m.config.busy = None;
                // Back to the preview; the backups are next to the files.
                m.config.pending = m.config.applying.take();
                m.config.error = Some(format!("Not applied: {e}"));
            }
            CfgMsg::Applied(Ok(a)) => {
                m.config.busy = None;
                m.config.backups = a.backups.clone();
                set_ui_prefs(m, d, &a.ui_prefs);
                d.update_form = a.update_config.clone();
                m.update.config = Some(a.update_config.clone());
                if let Some(p) = m.config.applying.take() {
                    let c = &p.config;
                    let s = c.strategy.strategy();
                    if s != m.strategy {
                        m.strategy = s;
                        m.paused_at = s.paused.then_some(now);
                        d.strategy.form = s;
                        fx.push(Effect::SaveStrategy(s));
                    }
                    let before: Vec<String> = m.paused_hosts.iter().cloned().collect();
                    let after = cb::merge_paused(&before, &c.strategy.paused_hosts, p.mode);
                    for a in before.iter().filter(|a| !after.contains(a)) {
                        fx.push(Effect::SaveHostPaused {
                            alias: a.clone(),
                            paused: false,
                        });
                    }
                    for a in after.iter().filter(|a| !before.contains(a)) {
                        fx.push(Effect::SaveHostPaused {
                            alias: a.clone(),
                            paused: true,
                        });
                    }
                    m.paused_hosts = after.into_iter().collect();
                    // Favorites of open file windows (#249).
                    if p.mode == telepad_domain::store::ImportMode::Replace {
                        m.file_places.clear();
                    }
                    m.file_places.extend(a.places.clone());
                    let merged = cb::merge_workspaces(&m.wss, &c.workspaces, p.mode);
                    if merged != m.wss {
                        let was = m.wss.current.clone();
                        let live = crate::workspace::layout(m);
                        let to = merged.current.clone();
                        let differs = to != was || merged.layout(&to) != Some(live.as_str());
                        m.wss = merged;
                        if differs {
                            // Shown like a workspace switch (#99): the leave
                            // question first if something would go.
                            m.wss.current = was;
                            switch = Some(to);
                        }
                        write_prefs(m, now, &mut fx);
                    }
                    if matches!(p.source, Source::Zip(_)) {
                        m.config.notes = a.notes.clone();
                    }
                    if a.history_added > 0 {
                        m.config
                            .notes
                            .push(format!("{} history entries added", a.history_added));
                    }
                }
                let n = m.config.backups.len();
                say(
                    m,
                    now,
                    format!(
                        "Configuration applied ({n} backup file(s) written next to the databases)"
                    ),
                );
                fx.push(Effect::LoadHosts);
                m.config.loading = true;
                fx.push(config_load(m));
            }
            CfgMsg::DismissNotes => {
                m.config.notes.clear();
                m.config.backups.clear();
            }
        }
    }
    if let Some(to) = switch {
        let config_open = state.model.ws.is_open(Win::Config);
        if !ask_leave(state, Some(to.clone()), None) {
            switch_to(state, to, now, &mut fx);
            if config_open {
                state.model.ws.open(Win::Config);
            }
        }
    }
    fx
}
