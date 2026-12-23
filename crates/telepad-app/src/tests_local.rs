//! Behaviour tests for My Computer (#129).

use std::time::{Duration, Instant};

use telepad_domain::config::{HostEntry, LOCAL_ALIAS};
use telepad_domain::db::{DbTarget, Engine};
use telepad_domain::files::{Entry, Kind, local_join};
use telepad_domain::model::HostReport;

use crate::files::{FmEffect, FmMsg, Mode, Side};
use crate::workspace::{Win, WsMsg};
use crate::{Effect, Msg, State, update};

fn state() -> State {
    let mut s = State::default();
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![HostEntry {
                id: Some(1),
                hostname: "192.0.2.10".into(),
                ..HostEntry::new("web1".parse().unwrap())
            }]),
            ssh_config_error: None,
        },
        Instant::now(),
    );
    s
}

fn tick(s: &mut State, now: Instant) -> Vec<Effect> {
    update(s, Msg::Tick { busy: 1 }, now)
}

fn reads(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::CollectLocal { .. }))
        .count()
}

fn report() -> Box<HostReport> {
    Box::new(HostReport {
        hostname: "desk-01".into(),
        os_pretty: "Windows 11 Pro".into(),
        ..Default::default()
    })
}

#[test]
fn my_computer_is_read_while_its_page_is_open() {
    let mut s = state();
    let t0 = Instant::now();
    // Closed: never read.
    assert_eq!(reads(&tick(&mut s, t0)), 0);
    update(&mut s, Msg::Ws(WsMsg::Open(Win::MyComputer)), t0);
    assert_eq!(reads(&tick(&mut s, t0)), 1, "read once when it opens");
    assert!(s.model.local.loading);
    assert!(s.model.local.entry.is_local());
    assert_eq!(reads(&tick(&mut s, t0)), 0, "never two reads at once");
    update(
        &mut s,
        Msg::LocalCollected {
            result: Ok(report()),
            elapsed: Duration::from_millis(1800),
            slow: true,
        },
        t0,
    );
    let l = &s.model.local;
    assert!(!l.loading && l.error.is_none());
    assert_eq!(l.report.as_ref().unwrap().hostname, "desk-01");
    // Next read at the live interval; Refresh at once.
    let live = s.model.strategy.live.every();
    assert_eq!(reads(&tick(&mut s, t0 + live / 2)), 0);
    assert_eq!(reads(&tick(&mut s, t0 + live)), 1);
    update(
        &mut s,
        Msg::LocalCollected {
            result: Err("netstat failed".into()),
            elapsed: Duration::from_secs(1),
            slow: false,
        },
        t0 + live,
    );
    let l = &s.model.local;
    let e = l.error.as_ref().map(|e| e.text.as_str());
    assert_eq!(e, Some("netstat failed"));
    assert!(l.report.is_some(), "the last good report stays shown");
    assert_eq!(reads(&update(&mut s, Msg::LocalRefresh, t0 + live)), 1);
}

#[test]
fn pausing_everything_stops_the_periodic_read_but_not_refresh() {
    let mut s = state();
    let t0 = Instant::now();
    update(&mut s, Msg::SetPaused(true), t0);
    update(&mut s, Msg::Ws(WsMsg::Open(Win::MyComputer)), t0);
    assert_eq!(reads(&tick(&mut s, t0)), 1, "the first read still happens");
    update(
        &mut s,
        Msg::LocalCollected {
            result: Ok(report()),
            elapsed: Duration::from_secs(1),
            slow: false,
        },
        t0,
    );
    let later = t0 + s.model.strategy.live.every() * 3;
    assert_eq!(reads(&tick(&mut s, later)), 0);
    assert_eq!(reads(&update(&mut s, Msg::LocalRefresh, later)), 1);
}

#[test]
fn my_computer_page_is_kept_in_the_workspace_layout() {
    assert_eq!(Win::MyComputer.key(), Some("local"));
    assert_eq!(Win::from_key("local"), Some(Win::MyComputer));
}

#[test]
fn terminal_opens_a_local_shell() {
    let mut s = state();
    let fx = update(&mut s, Msg::LocalTerminal, Instant::now());
    assert!(matches!(fx.as_slice(), [Effect::OpenLocalTerminal]));
}

fn files(fx: Vec<Effect>) -> Vec<FmEffect> {
    fx.into_iter()
        .filter_map(|e| match e {
            Effect::Files(FmEffect::Log(_) | FmEffect::LoadHistory { .. }) => None,
            Effect::Files(f) => Some(f),
            _ => None,
        })
        .collect()
}

#[test]
fn files_of_my_computer_show_this_computer_on_both_sides() {
    let mut s = state();
    let now = Instant::now();
    let fx = files(update(
        &mut s,
        Msg::Files(FmMsg::Open(LOCAL_ALIAS.into())),
        now,
    ));
    let host = match fx.as_slice() {
        [FmEffect::Connect { host, .. }] => host.clone(),
        other => panic!("{other:?}"),
    };
    assert!(host.is_local(), "not an inventory host, no SSH");
    let id = s.model.files[0].id;
    let home = std::env::temp_dir().display().to_string();
    let fx = files(update(
        &mut s,
        Msg::Files(FmMsg::Connected {
            id,
            result: Ok((Mode::Local, home.clone(), None)),
            local_home: home.clone(),
        }),
        now,
    ));
    assert_eq!(fx.len(), 2, "both panes list this computer's home: {fx:?}");
    let f = &s.model.files[0];
    assert_eq!(f.mode, Mode::Local);
    assert!(f.local_side(Side::Remote));
    // The right pane joins paths the way this computer does.
    update(
        &mut s,
        Msg::Files(FmMsg::Listed {
            id,
            side: Side::Remote,
            result: Ok((
                home.clone(),
                vec![Entry {
                    name: "site".into(),
                    kind: Kind::Dir,
                    ..Default::default()
                }],
            )),
        }),
        now,
    );
    let fx = files(update(
        &mut s,
        Msg::Files(FmMsg::Enter {
            id,
            side: Side::Remote,
            name: "site".into(),
        }),
        now,
    ));
    match fx.as_slice() {
        [FmEffect::List { side, path, .. }] => {
            assert_eq!(*side, Side::Remote);
            assert_eq!(*path, local_join(&home, "site"));
        }
        other => panic!("{other:?}"),
    }
    // Permissions are a host-only dialog; both sides are this computer.
    assert_eq!(
        crate::files::op_blocked(
            &s.model.files[0],
            1,
            Side::Remote,
            crate::files::OpKind::Permissions
        ),
        Some("Host side only")
    );
}

#[test]
fn databases_of_my_computer_open_without_an_inventory_host() {
    let mut s = state();
    let target = DbTarget {
        engine: Engine::MySql,
        host: LOCAL_ALIAS.into(),
        address: "127.0.0.1".into(),
        port: 3306,
        ..Default::default()
    };
    let fx = update(
        &mut s,
        Msg::Db(crate::db::DbMsg::Open(target.clone())),
        Instant::now(),
    );
    assert_eq!(s.model.db.len(), 1);
    assert!(fx.iter().any(|e| matches!(
        e,
        Effect::Db(crate::db::DbEffect::LoadProfile { host, .. }) if host.is_local()
    )));
    assert_eq!(
        s.model.db[0].target.title(),
        "MariaDB / MySQL :3306 on This computer"
    );
}

fn slow_of(fx: &[Effect]) -> Option<bool> {
    fx.iter().find_map(|e| match e {
        Effect::CollectLocal { slow } => Some(*slow),
        _ => None,
    })
}

#[test]
fn slow_facts_are_read_at_the_slow_interval_and_kept_between() {
    // #211: Windows Update and installed programs only on slow reads.
    use telepad_domain::model::App;
    let mut s = state();
    let t0 = Instant::now();
    update(&mut s, Msg::Ws(WsMsg::Open(Win::MyComputer)), t0);
    assert_eq!(slow_of(&tick(&mut s, t0)), Some(true), "first read is slow");
    let mut first = report();
    first.os_id = "windows".into();
    first.maintenance.updates = Some(2);
    first.maintenance.last_update = Some("2026-11-20".into());
    first.apps = Some(vec![App {
        name: "Example Editor".into(),
        ..Default::default()
    }]);
    update(
        &mut s,
        Msg::LocalCollected {
            result: Ok(first),
            elapsed: Duration::from_secs(2),
            slow: true,
        },
        t0,
    );
    let live = s.model.strategy.live.every();
    assert_eq!(slow_of(&tick(&mut s, t0 + live)), Some(false));
    let mut quick = report();
    quick.os_id = "windows".into();
    update(
        &mut s,
        Msg::LocalCollected {
            result: Ok(quick),
            elapsed: Duration::from_secs(1),
            slow: false,
        },
        t0 + live,
    );
    let r = s.model.local.report.as_ref().unwrap();
    assert_eq!(r.maintenance.updates, Some(2), "kept from the slow read");
    assert_eq!(r.maintenance.last_update.as_deref(), Some("2026-11-20"));
    assert_eq!(r.apps.as_ref().map(Vec::len), Some(1));
    // Due again after the slow interval; Refresh is always a slow read.
    let slow = s.model.strategy.slow.every();
    assert_eq!(slow_of(&tick(&mut s, t0 + slow)), Some(true));
    update(
        &mut s,
        Msg::LocalCollected {
            result: Err("busy".into()),
            elapsed: Duration::from_secs(1),
            slow: true,
        },
        t0 + slow,
    );
    assert_eq!(
        slow_of(&update(&mut s, Msg::LocalRefresh, t0 + slow)),
        Some(true)
    );
}

#[test]
fn windows_security_problems_become_a_flag() {
    // #211
    use crate::table::{FlagKind, Severity};
    use telepad_domain::model::{Antivirus, FirewallProfile, Security};
    let mut r = *report();
    r.security = Some(Security {
        antivirus: vec![Antivirus {
            name: "Microsoft Defender".into(),
            on: true,
            age_days: Some(1),
            ..Default::default()
        }],
        firewall_profiles: vec![FirewallProfile {
            name: "Public".into(),
            on: true,
        }],
        app_control: Some(true),
        ..Default::default()
    });
    assert!(crate::host_flags(&r).is_empty());
    if let Some(sec) = r.security.as_mut() {
        sec.antivirus[0].age_days = Some(10);
    }
    let f = crate::host_flags(&r);
    assert_eq!(f[0].kind, FlagKind::Security);
    assert_eq!(f[0].severity, Severity::Warn, "old definitions only");
    if let Some(sec) = r.security.as_mut() {
        sec.firewall_profiles[0].on = false;
    }
    let f = crate::host_flags(&r);
    assert_eq!(f[0].severity, Severity::Danger);
    assert!(f[0].detail.contains("Firewall off for: Public"));
}

/// My Computer with one program that can be removed and one that cannot.
fn with_apps() -> (State, Vec<telepad_domain::model::App>, Instant) {
    use telepad_domain::model::App;
    use telepad_domain::programs::NoUninstall;
    let app = |name: &str, blocked| App {
        name: name.into(),
        version: "1.0".into(),
        key: format!("key {name}"),
        blocked,
        ..Default::default()
    };
    let apps = vec![
        app("Example Editor", None),
        app("Fixed", Some(NoUninstall::NotRemovable)),
    ];
    let (mut s, t) = (state(), Instant::now());
    local_read(&mut s, apps.clone(), Duration::ZERO, t);
    (s, apps, t)
}

fn local_read(s: &mut State, apps: Vec<telepad_domain::model::App>, took: Duration, t: Instant) {
    let mut r = report();
    r.apps = Some(apps);
    let msg = Msg::LocalCollected {
        result: Ok(r),
        elapsed: took,
        slow: true,
    };
    update(s, msg, t);
}

/// The history entry, and whether the list is read again.
fn logged(fx: &[Effect]) -> (Vec<(telepad_domain::history::Outcome, String)>, bool) {
    use crate::local::LcEffect;
    let log = fx.iter().filter_map(|e| match e {
        Effect::Local(LcEffect::Log(l)) => Some((l.outcome, l.title.clone())),
        _ => None,
    });
    let again = fx
        .iter()
        .any(|e| matches!(e, Effect::Local(LcEffect::ReadApps)));
    (log.collect(), again)
}

/// #332: read anew, asked, started once, checked and logged.
#[test]
fn a_program_is_uninstalled_after_asking() {
    use crate::local::{LcEffect, LcMsg};
    use telepad_domain::history::Outcome;
    use telepad_domain::programs::{RunError, UninstallEntry, uninstall_command};
    let command = uninstall_command(&UninstallEntry {
        command: Some(r"C:\Example\un.exe"),
        ..Default::default()
    });
    let (mut s, apps, t) = with_apps();
    let key = apps[0].key.clone();
    let go = |s: &mut State, m| update(s, Msg::Local(m), t);
    let start = |s: &mut State, go: &dyn Fn(&mut State, LcMsg) -> Vec<Effect>| {
        let fx = go(s, LcMsg::Uninstall(key.clone()));
        assert!(matches!(&fx[..], [Effect::Local(LcEffect::Look(k))] if *k == key));
        let result = command.clone();
        let fx = go(
            s,
            LcMsg::Found {
                key: key.clone(),
                result,
            },
        );
        assert!(fx.is_empty(), "nothing starts before the answer");
        assert!(s.model.local_work.ask.is_some());
    };
    let ended = |result| LcMsg::Ended {
        key: key.clone(),
        result,
    };

    start(&mut s, &go);
    assert!(go(&mut s, LcMsg::Answer(false)).is_empty());
    assert!(!s.model.local_work.removing(&key));

    // Administrator rights refused.
    start(&mut s, &go);
    let fx = go(&mut s, LcMsg::Answer(true));
    assert!(matches!(
        &fx[..],
        [Effect::Local(LcEffect::Uninstall { .. })]
    ));
    assert!(go(&mut s, LcMsg::Uninstall(key.clone())).is_empty(), "once");
    let fx = go(&mut s, ended(Err(RunError::Refused)));
    let title = "Uninstall Example Editor 1.0".to_string();
    assert_eq!(
        logged(&fx),
        (vec![(Outcome::Cancelled, title.clone())], false)
    );

    // Ended at once, still there: it is looked for until it is gone.
    let run = |s: &mut State| {
        start(s, &go);
        go(s, LcMsg::Answer(true));
        assert_eq!(logged(&go(s, ended(Ok(Some(0))))), (vec![], true));
        assert!(s.model.local_work.removing(&key), "until the list is read");
        assert_eq!(
            logged(&go(s, LcMsg::Apps(Ok(apps.clone())))),
            (vec![], false)
        );
        assert!(!s.model.local_work.removing(&key), "it can be tried again");
    };
    run(&mut s);
    let secs = |n| t + Duration::from_secs(n);
    assert!(!logged(&tick(&mut s, secs(2))).1, "not yet");
    assert!(logged(&tick(&mut s, secs(5))).1);
    assert!(!logged(&tick(&mut s, secs(11))).1, "one read at a time");
    let fx = go(&mut s, LcMsg::Apps(Ok(apps[1..].to_vec())));
    assert_eq!(logged(&fx), (vec![(Outcome::Done, title.clone())], false));
    let said = s.model.message.clone().unwrap().0;
    assert_eq!(said, "Example Editor was removed");
    assert!(!logged(&tick(&mut s, secs(60))).1);

    // Cancelled in the uninstaller: given up after a while.
    local_read(&mut s, apps.clone(), Duration::ZERO, t);
    run(&mut s);
    let fx = update(&mut s, Msg::Local(LcMsg::Apps(Ok(apps.clone()))), secs(300));
    assert_eq!(logged(&fx), (vec![(Outcome::Failed, title)], false));
    assert!(!logged(&tick(&mut s, secs(400))).1);
    go(&mut s, LcMsg::Apps(Ok(apps[1..].to_vec())));

    // A read of the whole computer that began before does not bring it back.
    let shown = |s: &State| s.model.local.report.as_ref().unwrap().apps.clone();
    let later = t + Duration::from_secs(3);
    local_read(&mut s, apps.clone(), Duration::from_secs(5), later);
    assert_eq!(shown(&s).unwrap().len(), 1);
    local_read(&mut s, apps, Duration::from_secs(1), later);
    assert_eq!(shown(&s).unwrap().len(), 2);
}

#[test]
fn what_cannot_be_uninstalled_says_why() {
    use crate::local::LcMsg;
    use telepad_domain::programs::NoUninstall;
    let (mut s, apps, t) = with_apps();
    let go = |s: &mut State, m| update(s, Msg::Local(m), t);
    assert!(go(&mut s, LcMsg::Uninstall(apps[1].key.clone())).is_empty());
    let said = |s: &State| s.model.message.clone().unwrap().0;
    assert!(said(&s).ends_with("it is marked as not removable"));
    assert!(go(&mut s, LcMsg::Uninstall("nothing".into())).is_empty());
    // Removed meanwhile, elsewhere.
    go(&mut s, LcMsg::Uninstall(apps[0].key.clone()));
    let found = LcMsg::Found {
        key: apps[0].key.clone(),
        result: Err(NoUninstall::Gone),
    };
    assert_eq!(logged(&go(&mut s, found)), (vec![], true));
    assert!(said(&s).ends_with("it is no longer installed"));
    assert!(s.model.local_work.ask.is_none());
}

/// My Computer with two features off and one unknown.
fn with_features() -> (
    State,
    impl Fn(u32, u32) -> Vec<telepad_domain::features::Feature>,
) {
    use telepad_domain::features::Feature;
    let all = |telnet, needed| {
        vec![
            Feature::new("TelnetClient", "Telnet Client", telnet).unwrap(),
            Feature::new("Needed", "", needed).unwrap(),
            Feature::new("Odd", "", 4).unwrap(),
        ]
    };
    let mut s = state();
    let mut r = report();
    r.features = Some(all(2, 2));
    s.model.local.report = Some(*r);
    (s, all)
}

/// #333: asked, one at a time, read again, what else changed is told.
#[test]
fn a_feature_is_changed_after_asking() {
    use crate::local::features::{FtEffect, FtMsg};
    use crate::local::{LcEffect, LcMsg};
    use telepad_domain::features::{ChangeError, Changed};
    use telepad_domain::history::Outcome;
    use telepad_domain::programs::RunError;
    let (mut s, all) = with_features();
    let t = Instant::now();
    let go = |s: &mut State, m| update(s, Msg::Local(LcMsg::Feature(m)), t);
    let toggle = |s: &mut State, name: &str| go(s, FtMsg::Toggle(name.into()));
    let commands = |fx: &[Effect]| -> Vec<String> {
        let of = |e: &Effect| match e {
            Effect::Local(LcEffect::Feature(FtEffect::Change(c))) => Some(c.to_string()),
            _ => None,
        };
        fx.iter().filter_map(of).collect()
    };
    for no in ["Odd", "NotListed", "TelnetClient /Remove"] {
        assert!(toggle(&mut s, no).is_empty());
        assert!(s.model.local_work.features.ask.is_none(), "{no}");
    }
    let run = |s: &mut State| {
        assert!(toggle(s, "TelnetClient").is_empty(), "asked first");
        go(s, FtMsg::Answer(true))
    };
    assert!(toggle(&mut s, "TelnetClient").is_empty());
    assert!(go(&mut s, FtMsg::Answer(false)).is_empty());

    let fx = run(&mut s);
    assert!(commands(&fx)[0].contains("/Enable-Feature /FeatureName:TelnetClient /All"));
    toggle(&mut s, "Needed");
    assert!(s.model.local_work.features.ask.is_none(), "one at a time");
    assert!(go(&mut s, FtMsg::DialogClosed(Ok(()))).is_empty());
    let fx = go(&mut s, FtMsg::Ended(Ok(Changed::Done)));
    assert!(matches!(
        &fx[..],
        [Effect::Local(LcEffect::Feature(FtEffect::Read))]
    ));
    let fx = go(&mut s, FtMsg::Read(Ok(all(1, 1))));
    assert_eq!(
        logged(&fx).0,
        [(Outcome::Done, "Turn on Telnet Client".to_string())]
    );
    let note = |s: &State| s.model.local_work.features.note.clone().unwrap();
    assert_eq!(
        note(&s).text,
        "Telnet Client is on. Also changed: Needed (On)"
    );
    assert!(note(&s).ok && !s.model.local_work.features.restart);

    // Off, finished by a restart.
    let fx = run(&mut s);
    assert!(commands(&fx)[0].contains("/Disable-Feature"));
    go(&mut s, FtMsg::Ended(Ok(Changed::Restart)));
    go(&mut s, FtMsg::Read(Ok(all(1, 1))));
    assert!(note(&s).ok && s.model.local_work.features.restart);

    // Refused, failed, and done without an effect.
    let refused = ChangeError::Run(RunError::Refused);
    for (end, outcome, text) in [
        (Err(refused), Outcome::Cancelled, "administrator rights"),
        (Err(ChangeError::Failed(87)), Outcome::Failed, "error 87"),
        (
            Ok(Changed::Done),
            Outcome::Failed,
            "but Telnet Client is: On",
        ),
    ] {
        run(&mut s);
        go(&mut s, FtMsg::Ended(end));
        let fx = go(&mut s, FtMsg::Read(Ok(all(1, 1))));
        assert_eq!(logged(&fx).0[0].0, outcome);
        assert!(
            !note(&s).ok && note(&s).text.contains(text),
            "{:?}",
            note(&s)
        );
    }
    // Not readable afterwards: said, and the old list stays.
    run(&mut s);
    go(&mut s, FtMsg::Ended(Ok(Changed::Done)));
    go(&mut s, FtMsg::Read(Err("no answer".into())));
    assert!(note(&s).text.contains("not checked: no answer"));
    assert!(s.model.local.report.as_ref().unwrap().features.is_some());
    assert!(s.model.local_work.features.running.is_none());
}
