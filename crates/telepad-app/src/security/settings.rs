//! Settings, IOCs, Hunts, options per host.

use super::*;

/// Settings, IOCs, options per host.
pub(super) fn settings(
    m: &mut Model,
    d: &mut SecDraft,
    fx: &mut Vec<ScEffect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: ScMsg,
) {
    match msg {
        ScMsg::SettingsSave => {
            let form = d
                .form
                .get_or_insert_with(|| SettingsForm::of(&m.security.settings));
            match form.settings() {
                Ok(s) => {
                    d.form_error = None;
                    m.security.settings = s.clone();
                    fx.push(ScEffect::SaveSettings(s));
                    refresh_all(m, now);
                    say(m, "Security settings saved".into());
                }
                Err(e) => d.form_error = Some(e),
            }
        }
        ScMsg::SettingsDefaults => {
            d.form = Some(SettingsForm::of(&Settings::default()));
            d.form_error = None;
        }
        ScMsg::IocAdd => match Ioc::new(d.ioc_kind, &d.ioc_value) {
            Ok(mut i) => {
                i.note = d
                    .ioc_note
                    .trim()
                    .replace(['|', '\n', '\r', '\\', '\t'], " ");
                i.source = "added by hand".into();
                i.added = m.security.clock;
                i.expires = match d.ioc_expires.trim() {
                    "" => None,
                    t => match sec::parse::parse_datetime(t) {
                        Some(x) => Some(x),
                        None => {
                            d.ioc_error = Some("Expires: YYYY-MM-DD".into());
                            return;
                        }
                    },
                };
                d.ioc_error = None;
                d.ioc_value.clear();
                d.ioc_note.clear();
                fx.push(ScEffect::SaveIocs(vec![i]));
            }
            Err(e) => d.ioc_error = Some(e),
        },
        ScMsg::IocDelete(ids) => {
            if !ids.is_empty() {
                m.security.iocs.retain(|i| !ids.contains(&i.id));
                d.ioc_selected.clear();
                fx.push(ScEffect::DeleteIocs(ids));
                refresh_all(m, now);
            }
        }
        ScMsg::IocImport => fx.push(ScEffect::PickIocFile),
        ScMsg::IocPicked(r) => match r {
            Ok((Imported { iocs, skipped }, source)) => {
                let n = iocs.len();
                let at = m.security.clock;
                let iocs: Vec<Ioc> = iocs
                    .into_iter()
                    .map(|mut i| {
                        i.added = at;
                        i
                    })
                    .collect();
                d.ioc_error = None;
                d.import_note = Some(if skipped.is_empty() {
                    format!("{n} IOCs imported from {source}")
                } else {
                    format!(
                        "{n} IOCs imported from {source}; {} skipped:\n{}",
                        skipped.len(),
                        skipped
                            .iter()
                            .take(20)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                });
                if n > 0 {
                    fx.push(ScEffect::SaveIocs(iocs));
                }
            }
            Err(e) => d.import_note = Some(e),
        },
        ScMsg::IocExport(f) => {
            let list = &m.security.iocs;
            let left = list.iter().filter(|i| i.stix_pattern().is_none()).count();
            fx.push(ScEffect::ExportIocs {
                format: f,
                iocs: list.clone(),
                now: m.security.clock,
            });
            if f == IocFormat::Stix && left > 0 {
                say(
                    m,
                    format!(
                        "{left} IOCs left out: STIX patterns cannot express paths, process names or text"
                    ),
                );
            }
        }
        ScMsg::IocSaved(r) => match r {
            Ok(list) => {
                m.security.iocs = list;
                refresh_all(m, now);
            }
            Err(e) => say(m, format!("IOCs not saved: {e}")),
        },
        ScMsg::Helper { alias, install } => match entry_of(m, &alias) {
            Some(host) => fx.push(ScEffect::Terminal { host, install }),
            None => say(m, format!("{alias} is gone")),
        },
        ScMsg::SetMailSender { alias, on } => {
            let mut o = m.security.opts(&alias);
            o.mail_sender = on;
            m.security.opts.insert(alias.clone(), o.clone());
            fx.push(ScEffect::SaveHostOpts {
                alias: alias.clone(),
                opts: o,
            });
            refresh(m, &alias, now);
        }
        ScMsg::SetProfile { alias, profile, on } => {
            let mut o = m.security.opts(&alias);
            o.profiles_off.retain(|p| *p != profile);
            if !on {
                o.profiles_off.push(profile);
                o.profiles_off.sort();
            }
            m.security.opts.insert(alias.clone(), o.clone());
            fx.push(ScEffect::SaveHostOpts {
                alias: alias.clone(),
                opts: o,
            });
            refresh(m, &alias, now);
        }
        ScMsg::Saved(r) => {
            if let Err(e) = r {
                say(m, format!("Security: not saved: {e}"));
            }
        }
        ScMsg::CertOpen => {
            m.ws.open(crate::workspace::Win::Certificates);
            if !m.security.loaded {
                fx.push(ScEffect::Load);
            }
        }
        ScMsg::CertSettingsSave => {
            let cs = m.security.cert_settings;
            let f = d.cert_form.get_or_insert_with(|| {
                [
                    cs.le_warn_days.to_string(),
                    cs.warn_days.to_string(),
                    cs.fail_days.to_string(),
                ]
            });
            let n = |t: &str, what: &str| -> Result<i64, String> {
                t.trim()
                    .parse()
                    .map_err(|_| format!("{what}: a whole number"))
            };
            let parsed = (|| {
                let s = telepad_domain::certs::CertSettings {
                    le_warn_days: n(&f[0], "Let's Encrypt warn days")?,
                    warn_days: n(&f[1], "Warn days")?,
                    fail_days: n(&f[2], "Fail days")?,
                };
                s.validate().map(|()| s)
            })();
            match parsed {
                Ok(s) => {
                    d.cert_error = None;
                    m.security.cert_settings = s;
                    fx.push(ScEffect::SaveCertSettings(s));
                    let aliases: Vec<String> = m.security.certs.keys().cloned().collect();
                    for a in aliases {
                        refresh_certs(m, &a);
                    }
                    say(m, "Certificate thresholds saved".into());
                }
                Err(e) => d.cert_error = Some(e),
            }
        }
        ScMsg::CertHostSave(alias) => {
            let f = d.cert_host.get(&alias).cloned().unwrap_or_default();
            match telepad_domain::certs::HostCertOpts::parse(&f[0], &f[1], &f[2]) {
                Ok(o) => {
                    d.cert_host_error = None;
                    m.security.cert_opts.insert(alias.clone(), o.clone());
                    fx.push(ScEffect::SaveCertHost {
                        alias: alias.clone(),
                        opts: o,
                    });
                    match entry_of(m, &alias).and_then(|e| start_job(m, &e, Job::Certs, now)) {
                        Some(e) => {
                            fx.push(e);
                            say(m, format!("{alias}: saved, reading its certificates"));
                        }
                        None => say(m, format!("{alias}: saved")),
                    }
                }
                Err(e) => d.cert_host_error = Some((alias, e)),
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}

/// Start and cancel a Hunt.
pub(super) fn hunts(
    m: &mut Model,
    d: &mut SecDraft,
    fx: &mut Vec<ScEffect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: ScMsg,
) {
    match msg {
        ScMsg::HuntStart(aliases) => {
            let data = sec::ioc::hunt_data(&m.security.iocs, m.security.clock);
            if data.is_empty() {
                say(
                    m,
                    "Add IOCs first: the list has nothing a Hunt can search for".into(),
                );
                return;
            }
            if aliases.is_empty() {
                say(m, "No hosts to search".into());
                return;
            }
            if let Some(old) = m.security.hunt.as_ref().filter(|h| !h.finished()) {
                fx.push(ScEffect::CancelHunt(old.id));
            }
            m.security.hunt_next += 1;
            let id = m.security.hunt_next;
            let mut hosts = Vec::new();
            for a in &aliases {
                let Some(e) = entry_of(m, a) else { continue };
                if e.access == telepad_domain::config::Access::Rdp {
                    continue;
                }
                hosts.push(a.clone());
                let h = m.security.hosts.entry(a.clone()).or_default();
                h.hunt_hits.clear();
                h.running.insert(Job::Hunt);
                fx.push(ScEffect::Job {
                    host: e,
                    job: Job::Hunt,
                    data: data.clone(),
                    hunt: Some(id),
                });
            }
            m.security.hunt = Some(Hunt {
                id,
                hosts,
                started: Some(now),
                searched: data.len(),
                ..Default::default()
            });
            d.tab = SecTab::Hunt;
        }
        ScMsg::HuntCancel => {
            if let Some(h) = m.security.hunt.as_mut()
                && !h.finished()
            {
                h.cancelled = true;
                let id = h.id;
                let pending: Vec<String> = h
                    .hosts
                    .iter()
                    .filter(|a| !h.done.contains(*a) && !h.failed.contains_key(*a))
                    .cloned()
                    .collect();
                for a in pending {
                    if let Some(x) = m.security.hosts.get_mut(&a) {
                        x.running.remove(&Job::Hunt);
                    }
                }
                fx.push(ScEffect::CancelHunt(id));
                say(
                    m,
                    "Hunt cancelled: hosts already searching finish, the rest do not start".into(),
                );
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
