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
    click(w, "Hosts", cx);
    click(w, "Maximize", cx);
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
    click(w, "Icons only", cx);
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
    click(w, "Hosts", cx);
    click(w, "Maximize", cx);
    click(w, "Sort by CPU", cx);
    press(w, "db-01", MouseButton::Right, cx);
    click(w, "Pause updates", cx);
    let paused = cx.read(|cx| core.read(cx).state.model.paused_hosts.clone());
    assert_eq!(paused.into_iter().collect::<Vec<_>>(), ["db-01"]);
}

fn drag(w: AnyWindowHandle, label: &str, by: (f32, f32), cx: &mut TestAppContext) {
    let step = |cx: &mut TestAppContext, f: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        cx.update_window(w, |_, w, cx| {
            f(w, cx);
            w.render_frame(cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
    };
    let from = std::cell::Cell::new(gpui_kit::Point::default());
    step(cx, &|w, cx| {
        w.render_frame(cx);
        // Left of the first button of the title bar: bare bar.
        let b = w.find_by_label(label).bounds();
        from.set(gpui_kit::point(b.left() - px(60.), b.center().y));
        w.pointer_move(from.get(), None, cx);
        w.pointer_down(from.get(), MouseButton::Left, cx);
    });
    let to = from.get() + gpui_kit::point(px(by.0), px(by.1));
    step(cx, &|w, cx| {
        w.pointer_move(
            from.get() + gpui_kit::point(px(9.), px(9.)),
            Some(MouseButton::Left),
            cx,
        );
    });
    step(cx, &|w, cx| w.pointer_move(to, Some(MouseButton::Left), cx));
    step(cx, &|w, cx| w.pointer_up(to, MouseButton::Left, cx));
}

fn group(core: &Entity<Core>, cx: &TestAppContext) -> telepad_app::workspace::Group {
    cx.read(|cx| core.read(cx).state.model.ws.groups[0].clone())
}

/// Dragged by its title a window moves; at the left edge it snaps into the
/// left half and keeps its size for later (#77, #168).
#[gpui_kit::test]
fn a_window_is_moved_and_snapped_by_its_title(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    drag(w, "Minimize", (150.0, 200.0), cx);
    let moved = group(&core, cx).rect.expect("placed by hand");
    assert_eq!(moved[..2], [162.0, 212.0]);
    drag(w, "Minimize", (-5000.0, 100.0), cx);
    let g = group(&core, cx);
    let area = cx.read(|cx| core.read(cx).state.drafts.ws_area);
    let r = g.rect.expect("snapped");
    assert!(r[0] < 10.0 && (r[2] - area[0] / 2.0).abs() < 10.0, "{r:?}");
    assert_eq!(g.unsnap.map(|u| u[2]), Some(moved[2]));
}

#[gpui_kit::test]
fn windows_minimize_to_the_strip_and_close(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    click(w, "Maximize", cx);
    assert!(group(&core, cx).maximized);
    click(w, "Restore", cx);
    assert!(!group(&core, cx).maximized);
    click(w, "Minimize", cx);
    assert!(group(&core, cx).minimized);
    cx.update_window(w, |_, w, cx| w.render_frame(cx))
        .expect("open");
    // The strip's button carries the page's name, like the sidebar row.
    let strip = cx
        .update_window(w, |_, w, _| {
            let all = w.find_all_by_label("Hosts");
            all.last().map(|e| e.bounds().center())
        })
        .expect("open")
        .expect("in the strip");
    cx.update_window(w, |_, w, cx| {
        w.pointer_move(strip, None, cx);
        w.pointer_down(strip, MouseButton::Left, cx);
        w.pointer_up(strip, MouseButton::Left, cx);
    })
    .expect("open");
    cx.run_until_parked();
    assert!(!group(&core, cx).minimized);
    click(w, "Close", cx);
    assert!(cx.read(|cx| core.read(cx).state.model.ws.groups.is_empty()));
}

fn type_text(w: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        w.input(text, cx);
    })
    .expect("the window is open");
    cx.run_until_parked();
}

/// The workspace dialog: its field has the keyboard, writes the draft, and
/// Enter adds; Escape would close it.
#[gpui_kit::test]
fn a_workspace_is_added_from_the_keyboard(cx: &mut TestAppContext) {
    use telepad_app::workspace::WkMsg;
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| {
        c.state.model.prefs_ok = true;
        c.send(Msg::Wk(WkMsg::AskAdd), cx);
    });
    cx.run_until_parked();
    type_text(w, "Backups", cx);
    let typed = cx.read(|cx| core.read(cx).state.drafts.ws_add.clone());
    assert_eq!(typed.map(|a| a.label), Some("Backups".to_string()));
    cx.update_window(w, |_, w, cx| w.press("enter", cx))
        .expect("open");
    cx.run_until_parked();
    let names = cx.read(|cx| core.read(cx).state.model.wss.custom.clone());
    assert_eq!(names.first().map(|n| n.0.as_str()), Some("Backups"));
    core.update(cx, |c, cx| c.send(Msg::Wk(WkMsg::AskAdd), cx));
    cx.run_until_parked();
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        w.press("escape", cx);
    })
    .expect("open");
    cx.run_until_parked();
    assert!(cx.read(|cx| core.read(cx).state.drafts.ws_add.is_none()));
}

/// The search field writes the filter, and a filter cleared elsewhere shows
/// in the field: typing goes on from the empty text.
#[gpui_kit::test]
fn a_field_and_its_draft_stay_the_same(cx: &mut TestAppContext) {
    let (w, core, shell) = window(cx);
    click(w, "Hosts", cx);
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        w.click("filter", cx);
    })
    .expect("open");
    type_text(w, "db", cx);
    assert_eq!(rows(&shell, cx), [1]);
    core.update(cx, |c, cx| {
        c.state.drafts.filter.clear();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(rows(&shell, cx), [0, 1, 2]);
    type_text(w, "web", cx);
    assert_eq!(
        cx.read(|cx| core.read(cx).state.drafts.filter.clone()),
        "web"
    );
}
