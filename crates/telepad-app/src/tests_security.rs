//! Behaviour tests for the Security page (#235-#240).

use std::time::{Duration, Instant};

use telepad_domain::collector::{Reach, Scope, Update};
use telepad_domain::config::{Access, HostEntry};
use telepad_domain::model::HostReport;
use telepad_domain::security::ioc::IocKind;
use telepad_domain::security::{Settings, Severity, Stored};

use crate::security::{Job, ScEffect, ScMsg, SecTab};
use crate::*;

fn host(id: i64, alias: &str) -> HostEntry {
    HostEntry {
        id: Some(id),
        hostname: format!("192.0.2.{id}"),
        ..HostEntry::new(alias.parse().unwrap())
    }
}

fn state(hosts: Vec<HostEntry>, now: Instant) -> State {
    let mut s = State::default();
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(hosts),
            ssh_config_error: None,
        },
        now,
    );
    loaded(&mut s, Stored::default(), now);
    s
}

fn loaded(s: &mut State, stored: Stored, now: Instant) -> Vec<Effect> {
    sec(
        s,
        ScMsg::Loaded {
            stored: Ok(stored),
            rules: vec![],
            rules_error: None,
            now: 1_797_200_000,
        },
        now,
    )
}

fn sec(s: &mut State, m: ScMsg, now: Instant) -> Vec<Effect> {
    update(s, Msg::Security(m), now)
}

fn effects(fx: &[Effect]) -> Vec<&ScEffect> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Security(x) => Some(x),
            _ => None,
        })
        .collect()
}

const LIVE: &str = "===SECMETA===\nversion=1\nmode=live\nuid=0\nuser=root\nnow=1797200000\nvia=inline\n\
===SECPROC===\nP|812|www-data|0.0|deleted|/tmp/gone (deleted)|/tmp/gone 301\n\
===SECCONN===\nC|out|10.0.0.5:51234|198.51.100.7:443|users:((\"curl\",pid=4321,fd=3))\n\
===MAILQ===\ntool=postfix\ncount=COUNT\nsender=COUNT|user1@example.com\n===SECEND===\n";

const SLOW: &str = "===SECMETA===\nversion=1\nmode=slow\nuid=0\nuser=root\nnow=1797200000\nvia=inline\n\
===SECSTARTUP===\nF|cron|/etc/cron.d/backup|0|-rw-r--r--|1796000000|abc\nL|cron|/etc/cron.d/backup|0 2 * * * root /usr/local/bin/backup.sh\n\
===SECKEYS===\nK|root|/bin/bash|/root/.ssh/authorized_keys|ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGiXyb4x8JCnB+OGVLYD43BTdMIY+RmZKJm1GyFErzaC admin@example.com\n\
===SECHARD===\nM|/tmp|rw,nosuid,nodev,noexec\nM|/var/tmp|rw,nosuid,nodev,noexec\nM|/dev/shm|rw,nosuid,nodev,noexec\n===SECEND===\n";

fn report(queue: u32, with_slow: bool) -> HostReport {
    let text = format!(
        "===TELEPAD===\n{}{}",
        LIVE.replace("COUNT", &queue.to_string()),
        if with_slow { SLOW } else { "" }
    );
    telepad_domain::parse::parse_report(&text, |_| None)
}

fn collect(s: &mut State, alias: &str, r: HostReport, scope: Scope, now: Instant) -> Vec<Effect> {
    update(
        s,
        Msg::Collected(Update::Done {
            alias: alias.into(),
            result: Ok(Box::new(r)),
            scope,
            reach: Reach::Unchecked,
            elapsed: Duration::from_millis(100),
        }),
        now,
    )
}

fn findings(s: &State, alias: &str) -> Vec<(String, Severity)> {
    s.model.security.hosts[alias]
        .findings
        .iter()
        .map(|f| (f.check.clone(), f.severity))
        .collect()
}

#[test]
fn a_read_produces_findings_and_a_flag_that_accepting_removes() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    collect(&mut s, "web-01", report(3, true), Scope::LIVE, now);
    let f = findings(&s, "web-01");
    assert!(
        f.contains(&("proc_deleted".into(), Severity::Fail)),
        "{f:?}"
    );
    let h = &s.model.hosts[0];
    let flags = crate::security::state_flags(h);
    assert_eq!(flags[0].kind, FlagKind::Security);
    assert_eq!(flags[0].severity, crate::Severity::Danger);

    let key = s.model.security.hosts["web-01"]
        .findings
        .iter()
        .find(|f| f.check == "proc_deleted")
        .unwrap()
        .key
        .clone();
    let fx = sec(
        &mut s,
        ScMsg::Accept {
            alias: "web-01".into(),
            check: "proc_deleted".into(),
            key: key.clone(),
            note: "known build tool".into(),
        },
        now,
    );
    let e = effects(&fx);
    assert!(
        e.iter()
            .any(|x| matches!(x, ScEffect::SaveAccept(a) if a.note == "known build tool"))
    );
    assert!(e.iter().any(
        |x| matches!(x, ScEffect::Log(l) if l.kind == telepad_domain::history::Kind::Security)
    ));
    assert!(
        crate::security::flag(&s.model, "web-01").is_none(),
        "accepted Fail no longer flags"
    );
    assert!(s.model.hosts[0].security_flag.is_none());
    assert_eq!(s.model.security.summary("web-01").accepted, 1);

    let fx = sec(
        &mut s,
        ScMsg::Unaccept {
            alias: "web-01".into(),
            check: "proc_deleted".into(),
            key,
        },
        now,
    );
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::DeleteAccept { .. }))
    );
    assert!(s.model.hosts[0].security_flag.is_some());
}

#[test]
fn approve_all_then_new_items_fail_until_approved() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    collect(&mut s, "web-01", report(3, true), Scope::FULL, now);
    assert!(findings(&s, "web-01").contains(&("startup_new".into(), Severity::Info)));
    let fx = sec(&mut s, ScMsg::ApproveAll("web-01".into()), now);
    let items = effects(&fx)
        .into_iter()
        .find_map(|x| match x {
            ScEffect::Approve { items, .. } => Some(items.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        items
            .iter()
            .any(|i| i.key.starts_with("line|/etc/cron.d/backup|"))
    );
    assert!(items.iter().any(|i| i.key.starts_with("key|root|SHA256:")));
    assert!(items.iter().any(|i| i.key == "dest|curl|443"));
    assert!(items.iter().any(|i| i.key.starts_with("init|")));
    assert!(!findings(&s, "web-01").iter().any(|f| f.0 == "startup_new"));

    // A new crontab line arrives with the next slow read.
    let mut r = report(3, true);
    r.sec_slow.as_mut().unwrap().startup.push(
        telepad_domain::security::baseline::Entry::parse(
            "L|cron|/etc/cron.d/backup|*/5 * * * * root /usr/local/bin/sync",
        )
        .unwrap(),
    );
    collect(&mut s, "web-01", r, Scope::FULL, now);
    let new = s.model.security.hosts["web-01"]
        .findings
        .iter()
        .find(|f| f.check == "startup_new")
        .cloned()
        .unwrap();
    assert_eq!(new.severity, Severity::Fail);
    let item = new.approve.clone().unwrap();
    sec(
        &mut s,
        ScMsg::Approve {
            alias: "web-01".into(),
            item,
        },
        now,
    );
    assert!(!findings(&s, "web-01").iter().any(|f| f.0 == "startup_new"));
}

#[test]
fn the_daily_tier_starts_integrity_and_application_jobs_once() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    let fx = collect(&mut s, "web-01", report(3, true), Scope::FULL, now);
    let jobs: Vec<Job> = effects(&fx)
        .into_iter()
        .filter_map(|x| match x {
            ScEffect::Job { job, .. } => Some(*job),
            _ => None,
        })
        .collect();
    // A full read has the slow tier too: the certificate read starts with it (#233).
    assert_eq!(jobs, vec![Job::Certs, Job::Integrity, Job::AppScan]);
    // Live rounds start no jobs; a second daily read while they run neither.
    assert!(
        effects(&collect(
            &mut s,
            "web-01",
            report(3, true),
            Scope::LIVE,
            now
        ))
        .iter()
        .all(|x| !matches!(x, ScEffect::Job { .. }))
    );
    assert!(
        effects(&collect(
            &mut s,
            "web-01",
            report(3, true),
            Scope::FULL,
            now
        ))
        .iter()
        .all(|x| !matches!(x, ScEffect::Job { .. }))
    );

    let out = "===SECMETA===\nmode=integrity\nuid=0\n===SECINTEGRITY===\ntool=rpm\nX|S.5....T.    /usr/bin/ls\n===SECEND===\n";
    let fx = sec(
        &mut s,
        ScMsg::JobDone {
            alias: "web-01".into(),
            job: Job::Integrity,
            hunt: None,
            result: Ok(out.into()),
            at: 1_797_200_100,
        },
        now,
    );
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::SaveJob { read, .. } if read.kind() == "integrity"))
    );
    assert!(findings(&s, "web-01").contains(&("integrity".into(), Severity::Fail)));
    assert!(
        !s.model.security.hosts["web-01"]
            .running
            .contains(&Job::Integrity)
    );

    // A job that failed says so on the host.
    sec(
        &mut s,
        ScMsg::JobDone {
            alias: "web-01".into(),
            job: Job::AppScan,
            hunt: None,
            result: Err("timed out after 240s".into()),
            at: 1_797_200_200,
        },
        now,
    );
    assert!(
        s.model.security.hosts["web-01"]
            .findings
            .iter()
            .any(|f| f.detail.contains("timed out"))
    );
}

#[test]
fn rdp_hosts_get_no_security_jobs() {
    let now = Instant::now();
    let mut s = state(
        vec![HostEntry {
            access: Access::Rdp,
            ..host(2, "win-01")
        }],
        now,
    );
    let fx = collect(&mut s, "win-01", HostReport::default(), Scope::FULL, now);
    assert!(
        effects(&fx)
            .iter()
            .all(|x| !matches!(x, ScEffect::Job { .. }))
    );
}

#[test]
fn mail_queue_growth_is_seen_across_rounds() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "mx-01")], now);
    for q in [10, 20, 30] {
        collect(&mut s, "mx-01", report(q, false), Scope::LIVE, now);
        assert!(!findings(&s, "mx-01").iter().any(|f| f.0 == "mail_queue"));
    }
    collect(&mut s, "mx-01", report(40, false), Scope::LIVE, now);
    assert!(findings(&s, "mx-01").contains(&("mail_queue".into(), Severity::Warn)));
    collect(&mut s, "mx-01", report(1500, false), Scope::LIVE, now);
    assert!(findings(&s, "mx-01").contains(&("mail_queue".into(), Severity::Fail)));
}

#[test]
fn settings_form_is_checked_and_applies_to_every_host() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "mx-01")], now);
    collect(&mut s, "mx-01", report(150, false), Scope::LIVE, now);
    assert!(!findings(&s, "mx-01").iter().any(|f| f.0 == "mail_queue"));
    sec(&mut s, ScMsg::Tab(SecTab::Settings), now);
    let form = s.drafts.security.form.as_mut().unwrap();
    form.mailq_warn = "lots".into();
    assert!(effects(&sec(&mut s, ScMsg::SettingsSave, now)).is_empty());
    assert!(
        s.drafts
            .security
            .form_error
            .as_deref()
            .unwrap()
            .contains("Mail queue Warn")
    );
    s.drafts.security.form.as_mut().unwrap().mailq_warn = "100".into();
    let fx = sec(&mut s, ScMsg::SettingsSave, now);
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::SaveSettings(st) if st.mailq_warn == 100))
    );
    assert!(findings(&s, "mx-01").contains(&("mail_queue".into(), Severity::Warn)));
    sec(&mut s, ScMsg::SettingsDefaults, now);
    assert_eq!(
        s.drafts.security.form.as_ref().unwrap().mailq_warn,
        Settings::default().mailq_warn.to_string()
    );
}

#[test]
fn iocs_are_validated_imported_and_matched_against_connections() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    collect(&mut s, "web-01", report(3, false), Scope::LIVE, now);
    s.drafts.security.ioc_kind = IocKind::Ip;
    s.drafts.security.ioc_value = "198.51.100.300".into();
    assert!(effects(&sec(&mut s, ScMsg::IocAdd, now)).is_empty());
    assert!(s.drafts.security.ioc_error.is_some());
    s.drafts.security.ioc_value = "198.51.100.7".into();
    let fx = sec(&mut s, ScMsg::IocAdd, now);
    let saved = effects(&fx)
        .into_iter()
        .find_map(|x| match x {
            ScEffect::SaveIocs(v) => Some(v.clone()),
            _ => None,
        })
        .unwrap();
    sec(&mut s, ScMsg::IocSaved(Ok(saved)), now);
    assert!(findings(&s, "web-01").contains(&("ioc_match".into(), Severity::Fail)));

    let fx = sec(
        &mut s,
        ScMsg::IocPicked(Ok((
            telepad_domain::security::ioc::Imported {
                iocs: ["192.0.2.66", "192.0.2.67"]
                    .iter()
                    .map(|v| telepad_domain::security::ioc::Ioc {
                        kind: IocKind::Ip,
                        value: v.to_string(),
                        source: "feed.txt".into(),
                        ..Default::default()
                    })
                    .collect(),
                skipped: vec!["line 3: ???".into()],
            },
            "feed.txt".into(),
        ))),
        now,
    );
    assert!(
        effects(&fx).iter().any(
            |x| matches!(x, ScEffect::SaveIocs(v) if v.len() == 2 && v[0].source == "feed.txt")
        )
    );
    assert!(
        s.drafts
            .security
            .import_note
            .as_deref()
            .unwrap()
            .contains("1 skipped")
    );
}

#[test]
fn a_hunt_searches_ssh_hosts_collects_hits_and_can_be_cancelled() {
    let now = Instant::now();
    let mut s = state(
        vec![
            host(1, "web-01"),
            host(2, "db-01"),
            HostEntry {
                access: Access::Rdp,
                ..host(3, "win-01")
            },
        ],
        now,
    );
    assert!(
        effects(&sec(&mut s, ScMsg::HuntStart(vec!["web-01".into()]), now)).is_empty(),
        "no IOCs yet"
    );
    s.model.security.iocs =
        vec![telepad_domain::security::ioc::Ioc::new(IocKind::Name, "zz.jsp").unwrap()];
    let all = crate::security::hunt_hosts(&s.model, &s.drafts.security);
    assert_eq!(all, vec!["web-01".to_string(), "db-01".to_string()]);
    let fx = sec(&mut s, ScMsg::HuntStart(all), now);
    let jobs: Vec<(String, Vec<String>)> = effects(&fx)
        .into_iter()
        .filter_map(|x| match x {
            ScEffect::Job {
                host,
                job: Job::Hunt,
                data,
                ..
            } => Some((host.alias.to_string(), data.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].1, vec!["name|zz.jsp".to_string()]);
    let id = s.model.security.hunt.as_ref().unwrap().id;
    let hit = "===SECMETA===\nmode=hunt\nuid=0\n===HUNT===\nH|name|zz.jsp|found|/var/www/html/zz.jsp\n===SECEND===\n";
    sec(
        &mut s,
        ScMsg::JobDone {
            alias: "web-01".into(),
            job: Job::Hunt,
            hunt: Some(id),
            result: Ok(hit.into()),
            at: 5,
        },
        now,
    );
    assert!(findings(&s, "web-01").contains(&("ioc_match".into(), Severity::Fail)));
    let fx = sec(&mut s, ScMsg::HuntCancel, now);
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::CancelHunt(i) if *i == id))
    );
    let h = s.model.security.hunt.as_ref().unwrap();
    assert!(h.finished() && h.hits.len() == 1);
    assert!(!s.model.security.hosts["db-01"].running.contains(&Job::Hunt));
}

#[test]
fn helper_setup_opens_a_terminal_and_renames_carry_security_state() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    let fx = sec(
        &mut s,
        ScMsg::Helper {
            alias: "web-01".into(),
            install: true,
        },
        now,
    );
    assert!(effects(&fx).iter().any(
        |x| matches!(x, ScEffect::Terminal { install: true, host } if host.alias == "web-01")
    ));
    collect(&mut s, "web-01", report(3, true), Scope::FULL, now);
    sec(&mut s, ScMsg::ApproveAll("web-01".into()), now);
    let fx = update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![host(1, "web-02")]),
            ssh_config_error: None,
        },
        now,
    );
    assert!(effects(&fx).iter().any(
        |x| matches!(x, ScEffect::RenameBaseline { old, new } if old == "web-01" && new == "web-02")
    ));
    assert!(s.model.security.baselines.contains_key("web-02"));
}

#[test]
fn rules_are_kept_and_what_is_wrong_with_the_local_file_is_shown() {
    let now = Instant::now();
    let mut s = state(vec![], now);
    sec(
        &mut s,
        ScMsg::Loaded {
            stored: Ok(Stored::default()),
            rules: vec![telepad_domain::security::profiles::Rule {
                id: "monitor".into(),
                profile: "mailsuite".into(),
                title: "Monitor".into(),
                severity: "warn".into(),
                file: "/opt/*/monitor.conf".into(),
                template: None,
                running: None,
                unsafe_text: "eval".into(),
                safe: None,
                regex: false,
                min_version: None,
                max_version: None,
                reference: "https://example.com".into(),
                source: "shipped".into(),
            }],
            rules_error: Some("security_rules.toml: rule bad id".into()),
            now: 1,
        },
        now,
    );
    assert!(s.model.security.rules_error.is_some());
    assert_eq!(s.model.security.rules[0].id, "monitor");
}

#[test]
fn mail_senders_and_profile_switches_are_saved() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "web-01")], now);
    let fx = sec(
        &mut s,
        ScMsg::SetMailSender {
            alias: "web-01".into(),
            on: true,
        },
        now,
    );
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::SaveHostOpts { opts, .. } if opts.mail_sender))
    );
    let fx = sec(
        &mut s,
        ScMsg::SetProfile {
            alias: "web-01".into(),
            profile: "php".into(),
            on: false,
        },
        now,
    );
    assert!(effects(&fx).iter().any(|x| matches!(x, ScEffect::SaveHostOpts { opts, .. } if opts.profiles_off == vec!["php".to_string()])));
}

#[test]
fn log_info_reads_security_events_and_approves_pages() {
    use crate::logins::{LgEffect, LgMsg};
    let now = Instant::now();
    let mut s = state(vec![host(1, "mx-01")], now);
    let fx = update(&mut s, Msg::Logins(LgMsg::Open("mx-01".into())), now);
    let read_events = fx
        .iter()
        .any(|e| matches!(e, Effect::Logins(LgEffect::ReadEvents { days: 7, .. })));
    assert!(read_events, "events are read on open with the logins");
    let id = s.model.logins[0].id;
    let out = std::fs::read_to_string(format!(
        "{}/../telepad-domain/tests/fixtures/security/logs.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    update(
        &mut s,
        Msg::Logins(LgMsg::EventsLoaded {
            id,
            result: Box::new(Ok(out)),
        }),
        now,
    );
    assert!(!s.model.logins[0].events_loading);
    let f = findings(&s, "mx-01");
    assert!(
        f.contains(&("log_success_after_fail".into(), Severity::Fail)),
        "{f:?}"
    );
    assert!(f.contains(&("log_injection".into(), Severity::Fail)));
    assert!(f.contains(&("log_webshell".into(), Severity::Info)));

    let fx = update(&mut s, Msg::Logins(LgMsg::ApprovePages(id)), now);
    assert!(effects(&fx).iter().any(|x| matches!(x, ScEffect::Approve { items, .. } if items.iter().any(|i| i.key == "page|/uploads/zz.jsp"))));
    assert!(!findings(&s, "mx-01").iter().any(|f| f.0 == "log_webshell"));

    // A failed read says why and keeps the findings out.
    let fx = update(&mut s, Msg::Logins(LgMsg::ReadEvents(id)), now);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Logins(LgEffect::ReadEvents { .. })))
    );
    update(
        &mut s,
        Msg::Logins(LgMsg::EventsLoaded {
            id,
            result: Box::new(Err("timed out after 180s".into())),
        }),
        now,
    );
    assert!(matches!(&s.model.logins[0].events, Some(Err(e)) if e.contains("timed out")));
}

fn certs_output() -> String {
    std::fs::read_to_string(format!(
        "{}/../telepad-domain/tests/fixtures/security/certs.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn certificates_are_read_with_the_slow_tier_and_flag_the_host() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "mx-01")], now);
    // Live rounds start no certificate read; the slow tier does, once.
    let jobs = |fx: &[Effect]| -> Vec<Job> {
        effects(fx)
            .into_iter()
            .filter_map(|x| match x {
                ScEffect::Job { job, .. } => Some(*job),
                _ => None,
            })
            .collect()
    };
    assert!(
        !jobs(&collect(
            &mut s,
            "mx-01",
            report(3, false),
            Scope::LIVE,
            now
        ))
        .contains(&Job::Certs)
    );
    let slow = Scope {
        static_info: false,
        slow: true,
        ping_first: false,
    };
    assert!(jobs(&collect(&mut s, "mx-01", report(3, true), slow, now)).contains(&Job::Certs));
    assert!(
        !jobs(&collect(&mut s, "mx-01", report(3, true), slow, now)).contains(&Job::Certs),
        "already running"
    );

    let fx = sec(
        &mut s,
        ScMsg::JobDone {
            alias: "mx-01".into(),
            job: Job::Certs,
            hunt: None,
            result: Ok(certs_output()),
            at: 1_797_200_000,
        },
        now,
    );
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::SaveJob { read, .. } if read.kind() == "certs"))
    );
    let rows = &s.model.security.cert_rows["mx-01"];
    assert_eq!(rows.len(), 10);
    let flag = s.model.hosts[0].cert_flag.clone().unwrap();
    assert_eq!(flag.kind, FlagKind::Certificate);
    assert_eq!(
        flag.severity,
        crate::Severity::Danger,
        "port 25 expires in 5 days"
    );
    assert!(
        crate::state_flags(&s.model.hosts[0])
            .iter()
            .any(|f| f.kind == FlagKind::Certificate)
    );

    // Marking the failing row expected takes it out of the flag.
    let read = &s.model.security.certs["mx-01"].0;
    let key = read
        .certs
        .iter()
        .find(|c| c.port == Some(25))
        .unwrap()
        .key();
    sec(
        &mut s,
        ScMsg::Accept {
            alias: "mx-01".into(),
            check: crate::security::CERT_EXPECTED.into(),
            key,
            note: "old relay".into(),
        },
        now,
    );
    let flag = s.model.hosts[0].cert_flag.clone().unwrap();
    assert_eq!(flag.severity, crate::Severity::Warn, "{flag:?}");
}

#[test]
fn certificate_thresholds_and_host_options_are_checked_and_saved() {
    let now = Instant::now();
    let mut s = state(vec![host(1, "mx-01")], now);
    sec(
        &mut s,
        ScMsg::JobDone {
            alias: "mx-01".into(),
            job: Job::Certs,
            hunt: None,
            result: Ok(certs_output()),
            at: 1_797_200_000,
        },
        now,
    );
    s.drafts.security.cert_form = Some(["21".into(), "30".into(), "40".into()]);
    assert!(effects(&sec(&mut s, ScMsg::CertSettingsSave, now)).is_empty());
    assert!(s.drafts.security.cert_error.is_some());
    s.drafts.security.cert_form = Some(["21".into(), "30".into(), "3".into()]);
    let fx = sec(&mut s, ScMsg::CertSettingsSave, now);
    assert!(
        effects(&fx)
            .iter()
            .any(|x| matches!(x, ScEffect::SaveCertSettings(c) if c.fail_days == 3))
    );
    // Port 25 has 5 days left: with Fail at 3 it is a Warn now.
    assert_eq!(
        s.model.hosts[0].cert_flag.as_ref().unwrap().severity,
        crate::Severity::Warn
    );

    s.drafts.security.cert_host.insert(
        "mx-01".into(),
        ["99999".into(), String::new(), String::new()],
    );
    assert!(effects(&sec(&mut s, ScMsg::CertHostSave("mx-01".into()), now)).is_empty());
    assert!(s.drafts.security.cert_host_error.is_some());
    s.drafts.security.cert_host.insert(
        "mx-01".into(),
        [
            "8443".into(),
            "portal.example.com".into(),
            "/srv/certs/*.pem".into(),
        ],
    );
    let fx = sec(&mut s, ScMsg::CertHostSave("mx-01".into()), now);
    let e = effects(&fx);
    assert!(
        e.iter()
            .any(|x| matches!(x, ScEffect::SaveCertHost { opts, .. } if opts.ports == vec![8443]))
    );
    assert!(e.iter().any(|x| matches!(x, ScEffect::Job { job: Job::Certs, data, .. } if data.contains(&"name|portal.example.com".to_string()))));
}

#[test]
fn certificate_reads_come_back_from_update_db() {
    let now = Instant::now();
    let mut s = State::default();
    let read = telepad_domain::certs::parse(
        &telepad_domain::security::parse::runs(&certs_output()).remove(0),
    );
    let loaded = telepad_domain::strategy::SecurityLoaded {
        jobs: vec![(
            "mx-01".into(),
            telepad_domain::security::JobRead::Certs(read),
            1_797_200_000,
        )],
        ..Default::default()
    };
    crate::security::restore(&mut s.model, &loaded);
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![host(1, "mx-01")]),
            ssh_config_error: None,
        },
        now,
    );
    loaded_again(&mut s, now);
    assert!(s.model.hosts[0].cert_flag.is_some());
}

fn loaded_again(s: &mut State, now: Instant) {
    loaded(s, Stored::default(), now);
}
