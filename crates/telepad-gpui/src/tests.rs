//! The page in a headless GPUI window, with made-up hosts.

use std::time::{Duration, Instant};

use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext, px, size};
use telepad_app::workspace::Win;
use telepad_app::{Effect, HostState, Msg, SortKey, State};
use telepad_core::config::HostEntry;
use telepad_core::model::{HostReport, Memory};
use telepad_core::store::ThemePref;

use crate::core::Core;
use crate::shell::Shell;

fn host(id: i64, alias: &str, cpu: f32) -> HostState {
    let mut h = HostState::new(HostEntry {
        id: Some(id),
        hostname: format!("192.0.2.{id}"),
        ..HostEntry::new(alias)
    });
    h.report = Some(HostReport {
        os_pretty: "Ubuntu 24.04 LTS".into(),
        os_type: "Linux".into(),
        cpu_usage_pct: Some(cpu),
        memory: Some(Memory {
            total_kb: 8_000_000,
            available_kb: 2_000_000,
            swap_total_kb: 0,
            swap_free_kb: 0,
        }),
        ..Default::default()
    });
    h
}

fn window(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>, Entity<Shell>) {
    cx.update(gpui_kit::init);
    let mut state = State::default();
    state.drafts.theme = ThemePref::Dark;
    state.model.hosts = vec![
        host(1, "web-01", 12.0),
        host(2, "db-01", 91.0),
        host(3, "files-01", 40.0),
    ];
    let core = cx.new(|_| Core::test(state));
    let mut shell = None;
    let c = core.clone();
    let w = cx.open_window(size(px(1900.), px(800.)), |w, cx| {
        let view = cx.new(|cx| Shell::new(c, w, cx));
        shell = Some(view.clone());
        Root::new(view, w, cx)
    });
    cx.run_until_parked();
    (w.into(), core, shell.expect("the window ran its builder"))
}

fn rows(shell: &Entity<Shell>, cx: &TestAppContext) -> Vec<usize> {
    cx.read(|cx| shell.read(cx).table.read(cx).delegate().rows.clone())
}

fn press(w: AnyWindowHandle, label: &str, button: MouseButton, cx: &mut TestAppContext) {
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        let at = w.find_by_label(label).bounds().center();
        w.pointer_move(at, None, cx);
        w.pointer_down(at, button, cx);
        w.pointer_up(at, button, cx);
    })
    .expect("the window is open");
    cx.run_until_parked();
}

fn click(w: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    press(w, label, MouseButton::Left, cx);
}

#[gpui_kit::test]
fn a_header_click_sorts_the_hosts(cx: &mut TestAppContext) {
    let (w, core, shell) = window(cx);
    assert_eq!(rows(&shell, cx), [0, 1, 2]);
    click(w, "Sort by CPU", cx);
    assert_eq!(rows(&shell, cx), [1, 2, 0], "busiest first");
    let key = cx.read(|cx| core.read(cx).state.drafts.sort.key);
    assert_eq!(key, Some(SortKey::Cpu));
    click(w, "Sort by CPU", cx);
    assert_eq!(rows(&shell, cx), [0, 2, 1]);
}

#[gpui_kit::test]
fn the_sidebar_opens_pages_and_folds(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    let shown = |cx: &TestAppContext| cx.read(|cx| core.read(cx).state.model.ws.focused);
    click(w, "Groups", cx);
    assert!(matches!(shown(cx), Some(Win::Sets(_))));
    click(w, "Hosts", cx);
    assert_eq!(shown(cx), Some(Win::Overview));
    click(w, "Fold the sidebar", cx);
    assert!(cx.read(|cx| core.read(cx).state.model.ws.sidebar_collapsed));
}

#[gpui_kit::test]
fn deleting_a_host_asks_first(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    let deletes = |cx: &TestAppContext| {
        cx.read(|cx| {
            let fx = &core.read(cx).effects;
            fx.iter()
                .filter(|e| matches!(e, Effect::DeleteHost { .. }))
                .count()
        })
    };
    core.update(cx, |c, cx| c.send(Msg::Delete(1), cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(deletes(cx), 0, "only asked");
    click(w, "Delete", cx);
    assert_eq!(deletes(cx), 1);
    assert!(cx.read(|cx| core.read(cx).state.model.pending_delete.is_none()));
}

#[gpui_kit::test]
fn the_theme_follows_the_setting(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let (_, core, _) = window(cx);
    assert!(cx.read(|cx| cx.theme().is_dark()));
    core.update(cx, |c, cx| c.send(Msg::SetTheme(ThemePref::Light), cx));
    cx.run_until_parked();
    assert!(!cx.read(|cx| cx.theme().is_dark()));
}

#[test]
fn cells_say_what_the_model_knows() {
    let m = telepad_app::Model::default();
    let mut h = host(1, "web-01", 12.4);
    h.updated = Some(Instant::now());
    let t = |k| crate::hosts::cell_text(&m, &h, k);
    assert_eq!(t(SortKey::Cpu), "12%");
    assert_eq!(t(SortKey::Os), "Ubuntu 24.04 LTS");
    assert_eq!(t(SortKey::Updated), "0s ago");
    let mut down = HostState::new(HostEntry::new("db-01"));
    down.error = Some("timed out".into());
    assert_eq!(crate::hosts::cell_text(&m, &down, SortKey::Os), "timed out");
}

#[test]
fn frame_times_are_summed_up() {
    let g = vec![Duration::from_millis(20); 50];
    let s = crate::speed::summary(&g);
    assert!(s.starts_with("50 frames in 1.0 s (50 a second)"), "{s}");
    assert_eq!(crate::speed::summary(&[]), "No frames");
}

/// The host under the mouse gets the menu, whatever the order of the rows.
#[gpui_kit::test]
fn a_right_click_opens_the_hosts_menu(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Sort by CPU", cx);
    press(w, "db-01", MouseButton::Right, cx);
    click(w, "Pause updates", cx);
    let paused = cx.read(|cx| core.read(cx).state.model.paused_hosts.clone());
    assert_eq!(paused.into_iter().collect::<Vec<_>>(), ["db-01"]);
}
