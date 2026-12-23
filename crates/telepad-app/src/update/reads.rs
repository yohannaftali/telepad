//! Refresh, pause, Update Strategy, what the reads bring.

use super::*;
use crate::state::Drafts;

/// Reads of the hosts and of this computer.
pub(super) fn reads(m: &mut Model, d: &mut Drafts, fx: &mut Vec<Effect>, now: Instant, msg: Msg) {
    match msg {
        Msg::Tick { busy } => {
            m.busy = busy;
            let every = if m.update.error.is_some() {
                RETRY_AFTER_FAILURE
            } else {
                CHECK_EVERY
            };
            if m.update.enabled() && elapsed(m.update.last_check, now) >= Some(every) {
                start_check(m, now, false, fx);
            }
            if !m.strategy.paused {
                automatic(m, busy, now, fx);
            }
            local_due(m, now, fx);
            fx.extend(m.local_work.tick(now).map(Effect::Local));
        }
        Msg::LocalRefresh => collect_local(m, true, fx),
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
                    // The programs were read again while this read ran.
                    let began = now.checked_sub(elapsed);
                    if m.local_work.apps_read > began
                        && let Some(prev) = &l.report
                    {
                        r.apps.clone_from(&prev.apps);
                    }
                    if m.local_work.features.read > began
                        && let Some(prev) = &l.report
                    {
                        r.features.clone_from(&prev.features);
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
                save_strategy(m, fx);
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
                        save_strategy(m, fx);
                        say(m, now, "Update strategy saved");
                    }
                }
            }
        }
        Msg::Pinged(results) => pinged(m, results, now, fx),
        // Asked for by the user: everything, not only what is due.
        Msg::RefreshAll => refresh_all(m, now, true, fx),
        Msg::Refresh(i) => {
            if let Some(h) = m.hosts.get(i).filter(|h| !h.entry.unmonitored) {
                fx.push(Effect::Collect(vec![full(&h.entry)]));
            }
        }
        Msg::Collected(u) => collected(m, u, now, fx),
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
