//! Findings: reads, jobs, accept marks, approvals.

use super::*;

/// Findings, jobs, marks, approvals.
pub(super) fn findings(
    m: &mut Model,
    d: &mut SecDraft,
    fx: &mut Vec<ScEffect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: ScMsg,
) {
    match msg {
        ScMsg::Open => {
            m.ws.open(crate::workspace::Win::Security);
            if !m.security.loaded {
                fx.push(ScEffect::Load);
            }
        }
        ScMsg::OpenHost(alias) => {
            d.host = Some(alias);
            d.tab = SecTab::Findings;
            m.ws.open(crate::workspace::Win::Security);
        }
        ScMsg::Tab(t) => {
            if t == SecTab::Settings && d.form.is_none() {
                d.form = Some(SettingsForm::of(&m.security.settings));
            }
            d.tab = t;
        }
        ScMsg::Loaded {
            stored,
            rules,
            rules_error,
            now: t,
        } => {
            m.security.clock = m.security.clock.max(t);
            match stored {
                Ok(s) => {
                    m.security.settings = s.settings;
                    m.security.accepts = s.accepts;
                    m.security.iocs = s.iocs;
                    m.security.opts = s.hosts;
                    m.security.cert_settings = s.cert_settings;
                    m.security.cert_opts = s.cert_hosts;
                    m.security.loaded = true;
                }
                Err(e) => say(m, format!("Security settings could not be read: {e}")),
            }
            m.security.rules = rules;
            m.security.rules_error = rules_error;
            refresh_all(m, now);
        }
        ScMsg::RunJob { alias, job } => match entry_of(m, &alias) {
            Some(e) => match start_job(m, &e, job, now) {
                Some(eff) => {
                    say(m, format!("{} started on {alias}", job.title()));
                    fx.push(eff);
                }
                None => say(m, format!("{} is already running on {alias}", job.title())),
            },
            None => say(m, format!("{alias} is gone")),
        },
        ScMsg::JobDone {
            alias,
            job,
            hunt,
            result,
            at,
        } => {
            m.security.clock = m.security.clock.max(at);
            let h = m.security.hosts.entry(alias.clone()).or_default();
            h.running.remove(&job);
            let run = result
                .as_ref()
                .ok()
                .and_then(|out| sec::parse::runs(out).into_iter().next());
            match (&result, run) {
                (Err(e), _) => {
                    h.errors.insert(job, e.clone());
                }
                (Ok(_), None) => {
                    h.errors
                        .insert(job, "the host did not answer the security read".into());
                }
                (Ok(_), Some(run)) => {
                    h.errors.remove(&job);
                    match job {
                        Job::Integrity => {
                            let x = sec::parse::integrity(&run);
                            fx.push(ScEffect::SaveJob {
                                alias: alias.clone(),
                                read: sec::JobRead::Integrity(x.clone()),
                            });
                            h.integrity = Some((x, at));
                        }
                        Job::AppScan => {
                            let x = sec::parse::appscan(&run);
                            fx.push(ScEffect::SaveJob {
                                alias: alias.clone(),
                                read: sec::JobRead::AppScan(x.clone()),
                            });
                            h.appscan = Some((x, at));
                        }
                        Job::Certs => {
                            let x = telepad_domain::certs::parse(&run);
                            fx.push(ScEffect::SaveJob {
                                alias: alias.clone(),
                                read: sec::JobRead::Certs(x.clone()),
                            });
                            m.security.certs.insert(alias.clone(), (x, at));
                        }
                        Job::Hunt => {
                            let hits = sec::ioc::parse_hunt(&run);
                            h.hunt_hits = hits.clone();
                            if let Some(hu) = m.security.hunt.as_mut()
                                && Some(hu.id) == hunt
                            {
                                hu.hits.extend(hits.into_iter().map(|x| (alias.clone(), x)));
                            }
                        }
                    }
                }
            }
            if job == Job::Hunt
                && let Some(hu) = m.security.hunt.as_mut()
                && Some(hu.id) == hunt
            {
                match &result {
                    Ok(_) => {
                        hu.done.insert(alias.clone());
                    }
                    Err(e) => {
                        hu.failed.insert(alias.clone(), e.clone());
                    }
                }
                if hu.finished() {
                    let (n, hosts, hits) = (hu.searched, hu.hosts.len(), hu.hits.len());
                    fx.push(log(
                        format!("Hunt: {n} IOCs on {hosts} hosts, {hits} hits"),
                        "",
                        hu.hits
                            .iter()
                            .map(|(a, x)| format!("{a}: {} {} {}", x.kind, x.value, x.place))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ));
                }
            }
            refresh(m, &alias, now);
        }
        ScMsg::Accept {
            alias,
            check,
            key,
            note,
        } => {
            let a = Accept {
                alias: alias.clone(),
                check: check.clone(),
                key: key.clone(),
                note: note.trim().replace(['\n', '\r'], " "),
                who: String::new(),
                at: m.security.clock,
            };
            m.security
                .accepts
                .retain(|x| !(x.alias == alias && x.check == check && x.key == key));
            m.security.accepts.push(a.clone());
            fx.push(ScEffect::SaveAccept(a));
            refresh(m, &alias, now);
            fx.push(log(
                format!("Accepted {}", sec::check_title(&check)),
                &alias,
                format!("{key}\n{}", note.trim()),
            ));
            d.note.clear();
        }
        ScMsg::Unaccept { alias, check, key } => {
            m.security
                .accepts
                .retain(|x| !(x.alias == alias && x.check == check && x.key == key));
            fx.push(log(
                format!("Accept mark removed: {}", sec::check_title(&check)),
                &alias,
                key.clone(),
            ));
            fx.push(ScEffect::DeleteAccept {
                alias: alias.clone(),
                check,
                key,
            });
            refresh(m, &alias, now);
        }
        ScMsg::Approve { alias, item } => {
            let at = m.security.clock;
            m.security
                .baselines
                .entry(alias.clone())
                .or_default()
                .approve(&item, at);
            fx.push(log(
                format!("Approved {}", item.kind()),
                &alias,
                item.key.clone(),
            ));
            fx.push(ScEffect::Approve {
                alias: alias.clone(),
                items: vec![item],
            });
            refresh(m, &alias, now);
        }
        ScMsg::ApproveAll(alias) => {
            let report = m
                .hosts
                .iter()
                .find(|h| h.entry.alias == alias)
                .and_then(|h| h.shown().cloned());
            let scan = m
                .security
                .hosts
                .get(&alias)
                .and_then(|h| h.appscan.as_ref().map(|x| x.0.clone()));
            let all = sec::baseline::items(
                report.as_ref().and_then(|r| r.sec_slow.as_ref()),
                report.as_ref().and_then(|r| r.sec_live.as_ref()),
                scan.as_ref(),
            );
            if all.is_empty() {
                say(
                    m,
                    format!("Nothing to approve on {alias} yet: wait for its next read"),
                );
            } else {
                let items = sec::eval::approve_all_items(&all);
                let at = m.security.clock;
                let b = m.security.baselines.entry(alias.clone()).or_default();
                for it in &items {
                    b.approve(it, at);
                }
                fx.push(log(
                    format!("Approved all ({} items)", all.len()),
                    &alias,
                    all.iter()
                        .map(|i| i.key.clone())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
                fx.push(ScEffect::Approve {
                    alias: alias.clone(),
                    items,
                });
                say(m, format!("{alias}: {} items approved", all.len()));
                refresh(m, &alias, now);
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
