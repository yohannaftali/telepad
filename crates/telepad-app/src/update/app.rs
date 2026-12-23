//! Start, view settings, software update.

use super::*;
use crate::state::Drafts;

/// Start, view settings, software update.
pub(super) fn app(m: &mut Model, d: &mut Drafts, fx: &mut Vec<Effect>, now: Instant, msg: Msg) {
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
                start_check(m, now, false, fx);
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
                start_check(m, now, true, fx);
            }
        }
        Msg::OpenFolder(p) => fx.push(Effect::OpenFolder(p)),
        Msg::CopyText { text, notice } => fx.push(Effect::CopyText { text, notice }),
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
        Msg::UiPrefsSaved(Err(e)) => say(m, now, format!("Cannot save view settings: {e}")),
        Msg::UpdateWindow(open) => m.update.window = open,
        Msg::UpdateCheck => start_check(m, now, true, fx),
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
                start_check(m, now, true, fx);
            }
        }
        Msg::UpdateSettingsSaved(Err(e)) => d.update_form_error = Some(e),
        Msg::Restart => fx.push(Effect::Relaunch),
        Msg::OpenUrl(url) => fx.push(Effect::OpenUrl(url)),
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
