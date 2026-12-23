//! Behaviour tests for the Config page (#226).

use std::time::Instant;

use telepad_domain::config::HostEntry;
use telepad_domain::config_bundle::{self as cb, Bundle, Manifest, NamedLayout, TelepadConfig};
use telepad_domain::prefs::{Current, WorkspacePrefs};
use telepad_domain::store::{ImportMode, ThemePref, UiPrefs};
use telepad_domain::update::UpdateConfig;

use crate::config::{Applied, CfgEffect, CfgMsg, CfgTab, Read, Source};
use crate::workspace::Win;
use crate::{Effect, Msg, State, update};

fn started() -> State {
    let mut s = State::default();
    let t = Instant::now();
    update(
        &mut s,
        Msg::Started {
            db_path: "telepad.db".into(),
            ssh_config_path: "telepad.ssh_config".into(),
            imported_from: None,
            update_config: Ok(UpdateConfig::default()),
            ui_prefs: UiPrefs::default(),
            strategy: Ok(Default::default()),
            prefs: Ok(WorkspacePrefs {
                own: String::new(),
                ..Default::default()
            }),
        },
        t,
    );
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![HostEntry {
                id: Some(1),
                hostname: "192.0.2.10".into(),
                ..HostEntry::new("web-01".parse().unwrap())
            }]),
            ssh_config_error: None,
        },
        t,
    );
    s
}

fn cfg(m: &crate::Model) -> TelepadConfig {
    let mut c = TelepadConfig::default();
    c.inventory.hosts = vec![HostEntry {
        hostname: "192.0.2.10".into(),
        ..HostEntry::new("web-01".parse().unwrap())
    }];
    c.settings.insert("ui_theme".into(), "system".into());
    c.workspaces = (&m.wss).into();
    c
}

fn cfg_fx(fx: &[Effect]) -> Vec<CfgEffect> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Config(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn opened() -> State {
    let mut s = started();
    let t = Instant::now();
    let fx = update(&mut s, Msg::Config(CfgMsg::Open), t);
    assert!(s.model.ws.is_open(Win::Config));
    assert!(matches!(cfg_fx(&fx).as_slice(), [CfgEffect::Load { .. }]));
    assert!(s.model.config.loading);
    let c = cfg(&s.model);
    update(
        &mut s,
        Msg::Config(CfgMsg::Loaded(Ok(Box::new(Read {
            files: vec![],
            config: c,
            json: "{ }".into(),
            unnamed: vec!["bad name".into()],
        })))),
        t,
    );
    s
}

/// The JSON tab saved with `c` in it, as the runtime answers.
fn save_json(s: &mut State, c: TelepadConfig) {
    let base = s.model.config.current.clone();
    s.drafts.config.json = "{ edited }".into();
    let fx = update(s, Msg::Config(CfgMsg::SaveJson), Instant::now());
    assert!(matches!(
        cfg_fx(&fx).as_slice(),
        [CfgEffect::ReadJson { .. }]
    ));
    let read = CfgMsg::JsonRead(Ok(Box::new((c, base))));
    update(s, Msg::Config(read), Instant::now());
}

fn applied(s: &mut State, ui: UiPrefs) -> Vec<Effect> {
    update(
        s,
        Msg::Config(CfgMsg::Applied(Ok(Box::new(Applied {
            backups: vec!["telepad.db.telepad-x.bak".into()],
            ui_prefs: ui,
            update_config: UpdateConfig::default(),
            history_added: 0,
            places: vec![],
            notes: vec!["Key file ~/.ssh/no-such-key-226 is not on this computer".into()],
        })))),
        Instant::now(),
    )
}

#[test]
fn opening_reads_the_files_once_and_fills_form_and_json() {
    let mut s = opened();
    assert!(!s.model.config.loading);
    assert_eq!(s.drafts.config.json, "{ }");
    assert!(!s.drafts.config.json_dirty() && !s.drafts.config.form_dirty());
    // Open again: raised, not read again.
    let fx = update(&mut s, Msg::Config(CfgMsg::Open), Instant::now());
    assert!(cfg_fx(&fx).is_empty());
    assert_eq!(Win::from_key("config"), Some(Win::Config));
    assert_eq!(Win::Config.key(), Some("config"));
}

#[test]
fn a_form_save_is_previewed_then_applied_and_the_view_settings_follow() {
    let mut s = opened();
    let t = Instant::now();
    s.drafts.config.tab = CfgTab::Settings;
    s.drafts.config.form.theme = ThemePref::Dark;
    s.drafts.config.form.identity_file = "~/.ssh/id_lab".into();
    let fx = update(&mut s, Msg::Config(CfgMsg::SaveForm), t);
    assert!(cfg_fx(&fx).is_empty(), "nothing written before Apply");
    let p = s.model.config.pending.clone().expect("preview");
    assert_eq!(p.source, Source::Form);
    assert_eq!(p.mode, ImportMode::Merge);
    let settings = p.areas.iter().find(|a| a.area == "Settings").unwrap();
    assert_eq!(
        (settings.added, settings.changed),
        (0, 1),
        "only the theme is written"
    );
    let touched: Vec<_> = p.areas.iter().filter(|a| a.any()).map(|a| a.area).collect();
    assert_eq!(
        touched,
        ["Settings", "Fallback key (.env)"],
        "nothing else moves"
    );
    assert!(
        p.areas
            .iter()
            .find(|a| a.area == "Fallback key (.env)")
            .unwrap()
            .any()
    );

    let fx = update(&mut s, Msg::Config(CfgMsg::Apply), t);
    match cfg_fx(&fx).as_slice() {
        [CfgEffect::Apply { config, mode, .. }] => {
            assert_eq!(config.settings["ui_theme"], "dark");
            assert_eq!(*mode, ImportMode::Merge);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(s.model.config.busy, Some("Applying…"));
    // A second click while it runs does nothing.
    assert!(cfg_fx(&update(&mut s, Msg::Config(CfgMsg::Apply), t)).is_empty());

    let fx = applied(
        &mut s,
        UiPrefs {
            theme: ThemePref::Dark,
            ..Default::default()
        },
    );
    assert_eq!(s.drafts.theme, ThemePref::Dark, "theme switches at once");
    assert!(s.model.config.busy.is_none());
    assert!(fx.iter().any(|e| matches!(e, Effect::LoadHosts)));
    assert!(matches!(cfg_fx(&fx).as_slice(), [CfgEffect::Load { .. }]));
    assert!(
        s.model.config.notes.is_empty(),
        "no import notes for a form save"
    );
}

#[test]
fn bad_json_is_refused_with_its_line_and_nothing_is_written() {
    let mut s = opened();
    s.drafts.config.json = "{ oops".into();
    let fx = update(&mut s, Msg::Config(CfgMsg::SaveJson), Instant::now());
    assert!(matches!(
        cfg_fx(&fx).as_slice(),
        [CfgEffect::ReadJson { json, base }] if json == "{ oops" && base == "{ }"
    ));
    let wrong = cb::Problem {
        line: Some(3),
        text: "expected a name".into(),
    };
    let fx = update(
        &mut s,
        Msg::Config(CfgMsg::JsonRead(Err(vec![wrong]))),
        Instant::now(),
    );
    assert!(cfg_fx(&fx).is_empty());
    assert_eq!(s.model.config.problems[0].line, Some(3));
    assert!(s.model.config.pending.is_none());

    // A valid edit is a Replace preview: a removed host shows as removed.
    let mut c = cfg(&s.model);
    c.inventory.hosts.clear();
    save_json(&mut s, c);
    assert!(s.model.config.problems.is_empty());
    let p = s.model.config.pending.clone().unwrap();
    assert_eq!(p.mode, ImportMode::Replace);
    assert_eq!(
        p.areas.iter().find(|a| a.area == "Hosts").unwrap().removed,
        2,
        "the host and the row whose name is no alias (#318)"
    );
    update(&mut s, Msg::Config(CfgMsg::RevertJson), Instant::now());
    assert!(!s.drafts.config.json_dirty());
}

#[test]
fn an_imported_zip_switches_mode_and_lists_what_to_do_by_hand() {
    let mut s = opened();
    let t = Instant::now();
    let mut c = cfg(&s.model);
    c.inventory.hosts.push(HostEntry {
        hostname: "198.51.100.5".into(),
        identity_file: Some("~/.ssh/no-such-key-226".into()),
        ..HostEntry::new("app-01".parse().unwrap())
    });
    c.workspaces.custom.push(NamedLayout {
        label: "Night".into(),
        layout: "|0|0|keys|keys".into(),
    });
    update(
        &mut s,
        Msg::Config(CfgMsg::ImportRead(Ok(Some((
            "x.zip".into(),
            Box::new(Bundle {
                manifest: Manifest::default(),
                config: c,
                history: vec![],
            }),
        ))))),
        t,
    );
    let p = s.model.config.pending.clone().unwrap();
    assert_eq!(p.mode, ImportMode::Merge);
    assert_eq!(p.areas.iter().find(|a| a.area == "Hosts").unwrap().added, 1);
    update(&mut s, Msg::Config(CfgMsg::Mode(ImportMode::Replace)), t);
    assert_eq!(
        s.model.config.pending.as_ref().unwrap().mode,
        ImportMode::Replace
    );
    update(&mut s, Msg::Config(CfgMsg::Mode(ImportMode::Merge)), t);
    update(&mut s, Msg::Config(CfgMsg::Apply), t);
    let fx = applied(&mut s, UiPrefs::default());
    assert!(
        s.model.wss.custom.iter().any(|(l, _)| l == "Night"),
        "imported workspace kept: {:?}",
        s.model.wss
    );
    assert_eq!(
        s.model.wss.current,
        Current::Own,
        "Merge keeps the current one"
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::SavePrefs(_))));
    assert!(
        s.model
            .config
            .notes
            .iter()
            .any(|n| n.contains("no-such-key-226")),
        "{:?}",
        s.model.config.notes
    );
}

/// #313: the zip is read and the import written while the window goes on.
#[test]
fn reading_and_applying_are_shown_and_run_once() {
    let mut s = opened();
    let t = Instant::now();
    let pick = |s: &mut State| cfg_fx(&update(s, Msg::Config(CfgMsg::PickImport), t)).len();
    assert_eq!(pick(&mut s), 1);
    assert_eq!(s.model.config.busy, Some("Reading the zip…"));
    assert_eq!(pick(&mut s), 0, "one at a time");
    update(&mut s, Msg::Config(CfgMsg::ImportRead(Ok(None))), t);
    assert!(s.model.config.busy.is_none(), "dialog cancelled");
    pick(&mut s);
    let bad = CfgMsg::ImportRead(Err("not a zip".into()));
    update(&mut s, Msg::Config(bad), t);
    assert!(s.model.config.busy.is_none());
    assert_eq!(s.model.config.error.as_deref(), Some("not a zip"));

    s.drafts.config.form.overview_cards = true;
    update(&mut s, Msg::Config(CfgMsg::SaveForm), t);
    update(&mut s, Msg::Config(CfgMsg::Apply), t);
    let config = |quit| {
        let (items, _) = crate::leave_losses(&s, quit);
        items.iter().any(|(w, _)| w == "Config")
    };
    assert!(config(true), "closing now is asked about");
    assert!(!config(false), "a workspace switch does not stop it");
}

#[test]
fn a_failed_apply_returns_to_the_preview() {
    let mut s = opened();
    let t = Instant::now();
    s.drafts.config.form.overview_cards = true;
    update(&mut s, Msg::Config(CfgMsg::SaveForm), t);
    update(&mut s, Msg::Config(CfgMsg::Apply), t);
    update(
        &mut s,
        Msg::Config(CfgMsg::Applied(Err("disk full".into()))),
        t,
    );
    assert!(s.model.config.pending.is_some());
    assert!(s.model.config.busy.is_none());
    assert!(
        s.model
            .config
            .error
            .as_deref()
            .unwrap()
            .contains("disk full")
    );
}

#[test]
fn an_imported_strategy_and_paused_hosts_are_saved_through_update_db() {
    let mut s = opened();
    let t = Instant::now();
    let mut c = cfg(&s.model);
    c.strategy.live_secs = 300;
    c.strategy.paused_hosts = vec!["web-01".into()];
    save_json(&mut s, c);
    update(&mut s, Msg::Config(CfgMsg::Apply), t);
    let fx = applied(&mut s, UiPrefs::default());
    assert_eq!(s.model.strategy.live.secs, 300);
    assert!(s.model.paused_hosts.contains("web-01"));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::SaveStrategy(x) if x.live.secs == 300))
    );
    assert!(
        fx.iter().any(
            |e| matches!(e, Effect::SaveHostPaused { alias, paused: true } if alias == "web-01")
        )
    );
}

#[test]
fn export_waits_for_the_previous_one() {
    let mut s = opened();
    let t = Instant::now();
    s.drafts.config.with_history = true;
    let fx = update(&mut s, Msg::Config(CfgMsg::Export), t);
    assert!(matches!(
        cfg_fx(&fx).as_slice(),
        [CfgEffect::Export { history: true, .. }]
    ));
    assert!(cfg_fx(&update(&mut s, Msg::Config(CfgMsg::Export), t)).is_empty());
    update(&mut s, Msg::Config(CfgMsg::Exported(Ok(None))), t);
    assert!(s.model.config.busy.is_none());
}

#[test]
fn an_imported_layout_of_the_current_workspace_opens_its_windows() {
    let mut s = opened();
    let t = Instant::now();
    let mut c = cfg(&s.model);
    c.workspaces.own = "|0|0|docker|docker".into();
    c.workspaces.current = "<own>".into();
    save_json(&mut s, c);
    update(&mut s, Msg::Config(CfgMsg::Apply), t);
    applied(&mut s, UiPrefs::default());
    assert!(
        s.model.ws.is_open(Win::Docker),
        "imported <own> layout shown"
    );
    assert!(
        s.model.ws.is_open(Win::Config),
        "the page stays for its result"
    );
    assert_eq!(s.model.wss.current, Current::Own);
}
