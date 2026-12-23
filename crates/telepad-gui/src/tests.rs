//! The page in a headless GPUI window, with made-up hosts.

use std::time::{Duration, Instant};

use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, InputEvent, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point, TestAppContext, px, size,
};
use telepad_app::workspace::Win;
use telepad_app::{Effect, HostState, Msg, SortKey, State};
use telepad_core::collector::{ReadError, ReadErrorKind};
use telepad_core::config::HostEntry;
use telepad_core::model::{HostReport, Memory};
use telepad_core::store::ThemePref;

use crate::core::Core;
use crate::shell::Shell;

fn host(id: i64, alias: &str, cpu: f32) -> HostState {
    let mut h = HostState::new(HostEntry {
        id: Some(id),
        hostname: format!("192.0.2.{id}"),
        ..HostEntry::new(alias.parse().unwrap())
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
    window_of(cx, size(px(1900.), px(800.)))
}

fn window_of(
    cx: &mut TestAppContext,
    size: gpui_kit::Size<gpui_kit::Pixels>,
) -> (AnyWindowHandle, Entity<Core>, Entity<Shell>) {
    cx.update(gpui_kit::init);
    let mut state = State::default();
    state.drafts.theme = ThemePref::Dark;
    state.model.hosts = vec![
        host(1, "web-01", 12.0),
        host(2, "db-01", 91.0),
        host(3, "files-01", 40.0),
    ];
    let core = cx.new(|_| Core::without_runtime(state));
    let mut shell = None;
    let c = core.clone();
    let w = cx.open_window(size, |w, cx| {
        let view = cx.new(|cx| Shell::new(c, w, cx));
        shell = Some(view.clone());
        Root::new(view, w, cx)
    });
    cx.run_until_parked();
    (w.into(), core, shell.expect("the window ran its builder"))
}

/// Hosts as the page lists them, read from the cells on screen.
fn rows(w: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        let mut at: Vec<_> = ["web-01", "db-01", "files-01"]
            .into_iter()
            .filter_map(|n| Some((w.try_find_by_label(n)?.bounds().top(), n.to_string())))
            .collect();
        at.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
        at.into_iter().map(|(_, n)| n).collect()
    })
    .expect("the window is open")
}

pub(crate) fn press(w: AnyWindowHandle, label: &str, button: MouseButton, cx: &mut TestAppContext) {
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

pub(crate) fn click(w: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    press(w, label, MouseButton::Left, cx);
}

#[gpui_kit::test]
fn a_header_click_sorts_the_hosts(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    assert_eq!(rows(w, cx), ["web-01", "db-01", "files-01"]);
    click(w, "Sort by CPU", cx);
    assert_eq!(
        rows(w, cx),
        ["db-01", "files-01", "web-01"],
        "busiest first"
    );
    let key = cx.read(|cx| core.read(cx).state.drafts.sort.key);
    assert_eq!(key, Some(SortKey::Cpu));
    click(w, "Sort by CPU", cx);
    assert_eq!(rows(w, cx), ["web-01", "files-01", "db-01"]);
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
    let mut down = HostState::new(HostEntry::new("db-01".parse().unwrap()));
    down.error = Some(ReadError::new(
        ReadErrorKind::KeyRefused,
        "authentication failed",
    ));
    assert_eq!(
        crate::hosts::cell_text(&m, &down, SortKey::Os),
        "key refused: authentication failed"
    );
    // Down after it was read: the reason, then the OS it had.
    h.error = down.error.clone();
    assert_eq!(
        crate::hosts::cell_text(&m, &h, SortKey::Os),
        "key refused: authentication failed · last known: Ubuntu 24.04 LTS"
    );
}

/// #303: the longest kind of failure fits the OS column of a 900 px window,
/// and the filter box finds a host by it and by the whole message.
#[gpui_kit::test]
fn a_down_host_says_why_in_a_narrow_window(cx: &mut TestAppContext) {
    let (w, core, _) = window_of(cx, size(px(900.), px(700.)));
    core.update(cx, |c, cx| {
        let h = &mut c.state.model.hosts[1];
        h.error = Some(ReadError::new(
            ReadErrorKind::HostKeyChanged,
            "host key mismatch — check known_hosts",
        ));
        cx.notify();
    });
    click(w, "Hosts", cx);
    let cell =
        "host key changed: host key mismatch — check known_hosts · last known: Ubuntu 24.04 LTS";
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        let (kind, cell) = (
            w.find_by_label("host key changed").bounds(),
            w.find_by_label(cell).bounds(),
        );
        assert!(
            kind.left() >= cell.left() && kind.right() <= cell.right(),
            "{kind:?} in {cell:?}"
        );
    })
    .expect("open");
    for text in ["key changed", "known_hosts"] {
        core.update(cx, |c, cx| {
            let t = c.state.drafts.tables.entry("hosts:0".into()).or_default();
            *t.filter_mut(4) = text.into();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(rows(w, cx), ["db-01"], "{text}");
    }
}

/// The host under the mouse gets the menu, whatever the order of the rows.
#[gpui_kit::test]
fn a_right_click_opens_the_hosts_menu(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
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
    click(w, "Restore", cx);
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

/// A new page fills the workspace, also when that changes; dragged by its
/// title it gets its normal size back under the mouse (#326).
#[gpui_kit::test]
fn a_new_page_is_maximized_until_dragged(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    let right_gap = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let area = cx.read(|cx| core.read(cx).state.drafts.ws_area);
        let (close, wide) = cx
            .update_window(w, |_, w, cx| {
                w.render_frame(cx);
                w.render_frame(cx);
                let close = w.find_by_label("Close").bounds().right();
                (f32::from(close), f32::from(w.viewport_size().width))
            })
            .expect("open");
        assert!(area[0] > 300.0 && area[0] < wide, "{area:?}");
        wide - close
    };
    assert!(right_gap(cx) < 40.0, "up to the right edge");
    core.update(cx, |c, cx| {
        let fold = telepad_app::workspace::WsMsg::SetSidebarCollapsed(true);
        c.send(Msg::Ws(fold), cx);
    });
    assert!(right_gap(cx) < 40.0, "after the sidebar changed");
    let area = cx.read(|cx| core.read(cx).state.drafts.ws_area);
    drag(w, "Minimize", (-60.0, 150.0), cx);
    let g = group(&core, cx);
    let r = g.rect.expect("placed by hand");
    assert!(!g.maximized && g.unsnap.is_none(), "{g:?}");
    assert!(r[2] < area[0] - 10.0 && r[1] > 100.0, "{r:?} in {area:?}");
    assert!(r[0] >= 0.0 && r[1] + 40.0 < area[1], "title bar in reach");
}

#[gpui_kit::test]
fn windows_minimize_to_the_strip_and_close(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    assert!(group(&core, cx).maximized, "a new page (#326)");
    click(w, "Restore", cx);
    assert!(!group(&core, cx).maximized);
    click(w, "Maximize", cx);
    assert!(group(&core, cx).maximized);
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
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        w.click("filter", cx);
    })
    .expect("open");
    type_text(w, "db", cx);
    assert_eq!(rows(w, cx), ["db-01"]);
    core.update(cx, |c, cx| {
        c.state.drafts.filter.clear();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(rows(w, cx), ["web-01", "db-01", "files-01"]);
    type_text(w, "web", cx);
    assert_eq!(
        cx.read(|cx| core.read(cx).state.drafts.filter.clone()),
        "web"
    );
}

fn hosts_page(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>) {
    let (w, core, _) = window(cx);
    click(w, "Hosts", cx);
    (w, core)
}

/// The filter row (#153), its value list (#170) and the menu's items.
#[gpui_kit::test]
fn a_table_filters_by_box_value_list_and_menu(cx: &mut TestAppContext) {
    let (w, core) = hosts_page(cx);
    let boxes = |cx: &TestAppContext| {
        cx.read(|cx| core.read(cx).state.drafts.tables["hosts:0"].filters.clone())
    };
    // The list: the values of the column; a click filters exactly.
    click(w, "Values of Host", cx);
    type_text(w, "files", cx);
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        w.press("down", cx);
        w.press("enter", cx);
    })
    .expect("open");
    cx.run_until_parked();
    assert_eq!(rows(w, cx), ["files-01"]);
    assert_eq!(boxes(cx)[1], "=files-01");
    press(w, "files-01", MouseButton::Right, cx);
    click(w, "Clear All Filters", cx);
    assert_eq!(rows(w, cx).len(), 3);
    press(w, "192.0.2.2", MouseButton::Right, cx);
    click(w, "Filter by Address: 192.0.2.2", cx);
    assert_eq!(rows(w, cx), ["db-01"]);
}

/// Copy as JSON takes the filtered list in the order on screen.
#[gpui_kit::test]
fn a_table_is_copied_as_json(cx: &mut TestAppContext) {
    let (w, core) = hosts_page(cx);
    click(w, "Sort by CPU", cx);
    press(w, "db-01", MouseButton::Right, cx);
    click(w, "Copy as JSON", cx);
    let text = cx.read(|cx| {
        let fx = &core.read(cx).effects;
        fx.iter().find_map(|e| match e {
            Effect::CopyJson { data, .. } => Some(telepad_core::table_export::to_json(data)),
            _ => None,
        })
    });
    let text = text.expect("copied");
    let at = |n: &str| text.find(n).expect("in the list");
    assert!(at("db-01") < at("files-01") && at("files-01") < at("web-01"));
    assert!(text.contains("\"Status\""), "icon columns have a name");
}

/// Cards: the same hosts; a click opens the host (#157).
#[gpui_kit::test]
fn hosts_are_shown_as_cards(cx: &mut TestAppContext) {
    let (w, core) = hosts_page(cx);
    click(w, "Cards", cx);
    click(w, "Host db-01", cx);
    assert_eq!(cx.read(|cx| core.read(cx).state.model.selected), Some(1));
}

/// A table in memory with a pager: 100 rows a page (#138), and typed sizes.
#[gpui_kit::test]
fn a_paged_table_turns_its_pages(cx: &mut TestAppContext) {
    use crate::table::{Col, Table};
    use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div};
    struct Page(Entity<Core>);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = crate::ui::P::new(&self.0, cx);
            let cells = (0..250).map(|i| vec![format!("row {i}")]).collect();
            div()
                .size_full()
                .child(Table::new(&p, "t", "Rows", vec![Col::new("Name")], cells).paged(&p))
        }
    }
    cx.update(gpui_kit::init);
    let core = cx.new(|_| Core::without_runtime(State::default()));
    let c = core.clone();
    let w: AnyWindowHandle = cx
        .open_window(size(px(900.), px(600.)), |w, cx| {
            let view = cx.new(|cx| {
                cx.observe(&c, |_, _, cx| cx.notify()).detach();
                Page(c)
            });
            Root::new(view, w, cx)
        })
        .into();
    cx.run_until_parked();
    let sees = |text: &str, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.try_find_by_label(text).is_some()
        })
        .expect("open")
    };
    assert!(sees("row 0", cx) && !sees("row 100", cx));
    click(w, "Next page", cx);
    assert!(sees("row 100", cx) && !sees("row 0", cx));
    click(w, "Last page", cx);
    assert!(sees("row 200", cx));
    click(w, "Sort by Name", cx);
    click(w, "Sort by Name", cx);
    click(w, "First page", cx);
    assert!(sees("row 249", cx), "Z to A, by number");
}

/// Every page that has moved draws, empty and with hosts.
#[gpui_kit::test]
fn every_page_draws(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    for page in [
        "My Computer",
        "Groups",
        "Clusters",
        "Hosts",
        "Security",
        "Certificates",
        "Docker / Podman",
        "Kubernetes",
        "Docker Swarm",
        "Authorized keys",
        "Host Management",
        "Config",
    ] {
        click(w, page, cx);
        cx.update_window(w, |_, w, cx| w.render_frame(cx))
            .expect(page);
    }
    core.update(cx, |c, cx| c.send(Msg::Select(Some(1)), cx));
    cx.run_until_parked();
    core.update(cx, |c, cx| {
        let r = c.state.model.hosts[1].report.as_mut().expect("reported");
        r.disks = vec![telepad_core::model::Disk {
            filesystem: "/dev/sda1".into(),
            mount: "/srv".into(),
            total_kb: 100,
            used_kb: 40,
            available_kb: 60,
        }];
        cx.notify();
    });
    cx.run_until_parked();
    let (page, disk) = cx
        .update_window(w, |_, w, cx| {
            w.render_frame(cx);
            (
                w.try_find_by_label("Copy ssh command").is_some(),
                w.try_find_by_label("/srv").map(|e| e.bounds()),
            )
        })
        .expect("open");
    assert!(page, "the host page");
    // The table keeps its height inside the scrolling page: the row stands
    // below the header.
    let disk = disk.expect("the disk's row");
    assert!(disk.size.height > px(20.), "{disk:?}");
    let n = cx.read(|cx| core.read(cx).state.model.ws.groups.len());
    assert_eq!(n, 13);
    core.update(cx, |c, cx| c.send(Msg::StrategyOpen, cx));
    let logins = telepad_app::logins::LgMsg::Open("web-01".into());
    core.update(cx, |c, cx| c.send(Msg::Logins(logins), cx));
    cx.run_until_parked();
    cx.update_window(w, |_, w, cx| w.render_frame(cx))
        .expect("Log info");
}

#[gpui_kit::test]
fn a_host_is_edited_in_its_dialog(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| c.send(Msg::Edit(0), cx));
    cx.run_until_parked();
    // The alias has the keyboard: typing goes on after it.
    type_text(w, "9", cx);
    click(w, "Save", cx);
    let saved = cx.read(|cx| {
        let fx = &core.read(cx).effects;
        fx.iter().find_map(|e| match e {
            Effect::SaveHost(h) => Some(h.alias.clone()),
            _ => None,
        })
    });
    let saved = saved.expect("saved");
    assert!(saved.contains('9') && saved.contains("web-01"), "{saved}");
}

/// The question before closing lies over a dialog that is open.
#[gpui_kit::test]
fn closing_is_asked_over_an_open_dialog(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| {
        c.send(Msg::UpdateWindow(true), cx);
        c.state.drafts.ws_leave = Some(telepad_app::LeaveAsk {
            to: None,
            delete: None,
            items: vec![("Authorized keys".into(), "Unsaved form".into())],
            background: 0,
        });
        cx.notify();
    });
    press(w, "Back", MouseButton::Left, cx);
    assert!(cx.read(|cx| core.read(cx).state.drafts.ws_leave.is_none()));
}

#[gpui_kit::test]
fn a_group_is_added_and_deleted_after_asking(cx: &mut TestAppContext) {
    use telepad_app::sets::StMsg;
    use telepad_core::config::SetKind;
    let (w, core, _) = window(cx);
    click(w, "Groups", cx);
    click(w, "Add group…", cx);
    type_text(w, "Shop", cx);
    let name = cx.read(|cx| {
        let form = &core.read(cx).state.drafts.sets.form;
        form.as_ref().map(|f| f.name.clone())
    });
    assert_eq!(name.as_deref(), Some("Shop"));
    click(w, "Cancel", cx);
    let delete = StMsg::Delete {
        kind: SetKind::Group,
        name: "Shop".into(),
    };
    core.update(cx, |c, cx| c.send(Msg::Sets(delete), cx));
    cx.run_until_parked();
    click(w, "Cancel", cx);
    assert!(cx.read(|cx| core.read(cx).state.drafts.sets.delete.is_none()));
}

/// A key is revoked only after its word is typed (#49).
#[gpui_kit::test]
fn a_key_run_needs_the_typed_word(cx: &mut TestAppContext) {
    use telepad_core::authorized_keys::KeyAction;
    const KEY: &str = "ssh-ed25519 \
        AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f alice@example.com";
    let (w, core, _) = window(cx);
    click(w, "Authorized keys", cx);
    click(w, "Add / revoke", cx);
    core.update(cx, |c, cx| {
        let k = c.state.drafts.keys.as_mut().expect("open");
        k.text = KEY.into();
        k.selected.insert(2);
        c.send(Msg::KeysAsk(KeyAction::Add), cx);
    });
    cx.run_until_parked();
    let runs = |cx: &TestAppContext| {
        cx.read(|cx| {
            let fx = &core.read(cx).effects;
            fx.iter()
                .filter(|e| format!("{e:?}").contains("Key") && format!("{e:?}").contains("db-01"))
                .count()
        })
    };
    let before = runs(cx);
    let enter = |cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.press("enter", cx);
        })
        .expect("open");
        cx.run_until_parked();
    };
    type_text(w, "ad", cx);
    enter(cx);
    assert_eq!(runs(cx), before, "half a word runs nothing");
    type_text(w, "d", cx);
    enter(cx);
    assert!(runs(cx) > before);
}

/// A number field counts on Enter; nonsense leaves the old number.
#[gpui_kit::test]
fn an_interval_is_typed_and_applied_on_enter(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| c.send(Msg::StrategyOpen, cx));
    cx.run_until_parked();
    let secs =
        |cx: &TestAppContext| cx.read(|cx| core.read(cx).state.drafts.strategy.form.ping.secs);
    assert_eq!(secs(cx), 30);
    for (typed, want) in [("90", 90), ("x", 90)] {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.click(("every", 0usize), cx);
            w.press("secondary-a", cx);
            w.input(typed, cx);
            w.press("enter", cx);
        })
        .expect("open");
        cx.run_until_parked();
        assert_eq!(secs(cx), want, "{typed}");
    }
}

/// Portainer - [name]: its stacks; Delete runs only after the stack's name
/// is typed (#173), and a double-click opens the Stack page (#176).
#[gpui_kit::test]
fn a_portainer_stack_is_deleted_only_by_name(cx: &mut TestAppContext) {
    use telepad_app::portainer::{PtEffect, PtMsg};
    use telepad_core::portainer::{Environment, Portainer, Snapshot, Stack};
    let (w, core, _) = window(cx);
    let send = |m: PtMsg, cx: &mut TestAppContext| {
        core.update(cx, |c, cx| c.send(Msg::Portainer(m), cx));
        cx.run_until_parked();
    };
    let main = Portainer {
        name: "Main".into(),
        alias: "web-01".into(),
        port: 9443,
        https: true,
        fingerprint: String::new(),
    };
    send(PtMsg::Loaded(Ok(vec![main])), cx);
    send(PtMsg::Open("Main".into()), cx);
    let env = Environment {
        id: 1,
        name: "local".into(),
        kind: 1,
        up: Some(true),
        ..Default::default()
    };
    let shop = Stack {
        id: 7,
        name: "shop".into(),
        kind: 2,
        env: 1,
        active: Some(true),
        ..Default::default()
    };
    let snapshot = Snapshot {
        version: "2.21.4".into(),
        environments: vec![env],
        stacks: vec![shop],
    };
    let read = PtMsg::Read {
        name: "Main".into(),
        result: Box::new(Ok((snapshot, None))),
    };
    send(read, cx);
    click(w, "Delete", cx);
    let runs = |cx: &TestAppContext| {
        cx.read(|cx| {
            let fx = &core.read(cx).effects;
            fx.iter()
                .filter(|e| matches!(e, Effect::Portainer(PtEffect::Act { .. })))
                .count()
        })
    };
    for (text, want) in [("sho", 0), ("p", 1)] {
        type_text(w, text, cx);
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.press("enter", cx);
        })
        .expect("open");
        cx.run_until_parked();
        assert_eq!(runs(cx), want, "after {text}");
    }
}

/// The editor window with files `(name, text)` of a host, and what sends
/// messages to it.
fn editor(files: &[(&str, &str)], cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>, u64) {
    use telepad_app::editor::{EdMsg, Load};
    use telepad_app::files::{FmMsg, Mode, Side};
    use telepad_core::files::edit::Stamp;
    use telepad_core::files::text::Doc;
    let (w, core, _) = window(cx);
    let send = |m: FmMsg, cx: &mut TestAppContext| {
        core.update(cx, |c, cx| c.send(Msg::Files(m), cx));
        cx.run_until_parked();
    };
    send(FmMsg::Open("web-01".into()), cx);
    let id = cx.read(|cx| core.read(cx).state.model.files[0].id);
    let result = Ok((Mode::Sftp, "/srv".into(), None));
    let local_home = "/home/me".into();
    send(
        FmMsg::Connected {
            id,
            result,
            local_home,
        },
        cx,
    );
    for (name, text) in files {
        let msg = EdMsg::OpenPath {
            side: Side::Remote,
            path: format!("/srv/{name}"),
        };
        send(FmMsg::Editor { id, msg }, cx);
        let tab = cx.read(|cx| core.read(cx).state.model.files[0].editor.active);
        let msg = EdMsg::Loaded {
            tab: tab.expect("a tab"),
            load: Load::Open,
            result: Ok((
                Doc {
                    text: text.to_string(),
                    ..Default::default()
                },
                Stamp::default(),
            )),
        };
        send(FmMsg::Editor { id, msg }, cx);
    }
    (w, core, id)
}

/// To the end of a text: a Mac has no Ctrl+End.
const TEXT_END: &str = if cfg!(target_os = "macos") {
    "cmd-down"
} else {
    "ctrl-end"
};

fn keys(w: AnyWindowHandle, keys: &[&str], cx: &mut TestAppContext) {
    for k in keys {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.press(k, cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
    }
}

/// The text of the active tab.
fn edited(core: &Entity<Core>, cx: &TestAppContext) -> String {
    cx.read(|cx| {
        let s = &core.read(cx).state;
        let f = &s.model.files[0];
        let tab = f.editor.active.expect("a tab");
        s.drafts.files[&f.id].editor.texts[&tab].clone()
    })
}

/// Typing reaches the draft, undo takes it back, find and replace work on
/// the text, the status bar's position follows.
#[gpui_kit::test]
fn the_editor_types_finds_and_replaces(cx: &mut TestAppContext) {
    let (w, core, _) = editor(&[("app.conf", "port = 80\nhost = a\nport = 81\n")], cx);
    type_text(w, "# x\n", cx);
    assert!(edited(&core, cx).starts_with("# x\nport = 80\n"));
    keys(w, &["ctrl-z", "ctrl-z"], cx);
    assert_eq!(edited(&core, cx), "port = 80\nhost = a\nport = 81\n");
    keys(w, &["ctrl-h"], cx);
    type_text(w, "port", cx);
    keys(w, &["enter", "tab"], cx);
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find_by_label("Replace all").is_some());
    })
    .expect("open");
    click(w, "Replace all", cx);
    assert_eq!(edited(&core, cx), " = 80\nhost = a\n = 81\n");
    // Escape gives the keyboard back to the text.
    keys(w, &["escape", "ctrl-z", TEXT_END], cx);
    type_text(w, "end", cx);
    assert_eq!(edited(&core, cx), "port = 80\nhost = a\nport = 81\nend");
}

/// The shortcut styles (#205): a sequence of two keys, lines, the mark.
#[gpui_kit::test]
fn the_editor_follows_the_shortcut_style(cx: &mut TestAppContext) {
    use telepad_app::files::FmEffect;
    let (w, core, _) = editor(&[("notes.txt", "one\ntwo\nthree\n")], cx);
    let saves = |cx: &TestAppContext| {
        cx.read(|cx| {
            let fx = &core.read(cx).effects;
            fx.iter()
                .filter(|e| matches!(e, Effect::Files(FmEffect::Save { .. })))
                .count()
        })
    };
    // VS Code: Ctrl+X without a selection cuts the line.
    keys(w, &["down", "ctrl-x"], cx);
    assert_eq!(edited(&core, cx), "one\nthree\n");
    keys(w, &["ctrl-s"], cx);
    assert_eq!(saves(cx), 1);
    core.update(cx, |c, cx| c.send(Msg::SetEditorKeymap("emacs".into()), cx));
    cx.run_until_parked();
    // Emacs: the mark selects while moving, Ctrl+W cuts, Ctrl+Y pastes.
    keys(
        w,
        &["ctrl-space", "right", "right", "ctrl-w", "ctrl-e", "ctrl-y"],
        cx,
    );
    assert_eq!(edited(&core, cx), "one\nreeth\n");
    // Ctrl+X waits for the next key and types nothing.
    keys(w, &["ctrl-x", "q"], cx);
    assert_eq!(edited(&core, cx), "one\nreeth\n");
}

/// Two files side by side: each keeps its own text; a file loaded again
/// shows its new text.
#[gpui_kit::test]
fn a_compare_and_a_reload_show_the_right_text(cx: &mut TestAppContext) {
    use telepad_app::editor::{EdMsg, Load};
    use telepad_app::files::FmMsg;
    use telepad_core::files::text::Doc;
    let (w, core, id) = editor(&[("a.txt", "1\n2\n3\n"), ("b.txt", "1\n3\n4\n")], cx);
    let tabs = cx.read(|cx| {
        let e = &core.read(cx).state.model.files[0].editor;
        (e.tabs[0].id, e.tabs[1].id)
    });
    core.update(cx, |c, cx| {
        c.state.model.files[0].editor.compare = Some(tabs);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find_by_label("Close compare").is_some());
    })
    .expect("open");
    let msg = EdMsg::Loaded {
        tab: tabs.1,
        load: Load::Reload,
        result: Ok((
            Doc {
                text: "new\n".into(),
                ..Default::default()
            },
            Default::default(),
        )),
    };
    core.update(cx, |c, cx| {
        c.send(Msg::Files(FmMsg::Editor { id, msg }), cx)
    });
    cx.run_until_parked();
    click(w, "Close compare", cx);
    keys(w, &[TEXT_END], cx);
    type_text(w, "x", cx);
    assert_eq!(edited(&core, cx), "new\nx");
}

/// Markdown (#327): the preview shows what is typed, the keyboard follows
/// the view, and Find goes back to the code.
#[gpui_kit::test]
fn a_markdown_file_has_code_preview_and_both(cx: &mut TestAppContext) {
    use telepad_app::editor::EdView;
    use telepad_app::files::FmMsg;
    let (w, core, _) = editor(
        &[("notes.txt", "x\n"), ("README.md", "# Title\n\ntext\n")],
        cx,
    );
    let view = |cx: &TestAppContext| {
        cx.read(|cx| {
            let e = &core.read(cx).state.model.files[0].editor;
            e.tab(e.active.expect("a tab")).expect("open").view
        })
    };
    let shows = |label: &str, cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.try_find_by_label(label).is_some()
        })
        .expect("open")
    };
    click(w, "View: Side by side", cx);
    assert_eq!(view(cx), EdView::Split);
    assert!(shows("Sync scroll", cx));
    // The code half has the keyboard; its text is in the preview after a pause.
    keys(w, &[TEXT_END], cx);
    type_text(w, "more\n", cx);
    assert!(edited(&core, cx).ends_with("text\nmore\n"));
    assert!(shows("View: Side by side", cx));

    click(w, "View: Preview", cx);
    assert_eq!(view(cx), EdView::Preview);
    let before = edited(&core, cx);
    type_text(w, "zz", cx);
    keys(
        w,
        &["ctrl-x", "delete", "ctrl-z", "down", "end", "home"],
        cx,
    );
    assert_eq!(edited(&core, cx), before, "nothing reaches the hidden text");

    // Find works on the text, so the text comes back; undo is still there.
    keys(w, &["ctrl-f"], cx);
    assert_eq!(view(cx), EdView::Code);
    keys(w, &["escape", "ctrl-z"], cx);
    assert_ne!(edited(&core, cx), before);

    // The shortcut goes there and back, and does nothing on other files.
    keys(w, &["ctrl-shift-v"], cx);
    assert_eq!(view(cx), EdView::Preview);
    keys(w, &["ctrl-shift-v"], cx);
    assert_eq!(view(cx), EdView::Code);
    let (id, other) = cx.read(|cx| {
        let f = &core.read(cx).state.model.files[0];
        (f.id, f.editor.tabs[0].id)
    });
    let msg = telepad_app::editor::EdMsg::Activate(other);
    core.update(cx, |c, cx| {
        c.send(Msg::Files(FmMsg::Editor { id, msg }), cx)
    });
    cx.run_until_parked();
    assert!(!shows("View: Side by side", cx), "no switch on a text file");
    keys(w, &["ctrl-shift-v"], cx);
    assert_eq!(view(cx), EdView::Code);
}

/// Formulas of Markdown and LaTeX become pictures, a wrong one stays text;
/// a `.tex` file has the three views too (#328).
#[gpui_kit::test]
fn formulas_are_drawn_in_the_preview(cx: &mut TestAppContext) {
    let md = "# Of $Q$\n\nCosts $5 and $x^2$, or $\\nosuch{1}$.\n\n$$\n\\frac{1}{2}\n$$\n\n\
              | $y$ | b |\n|---|---|\n| c | $z$ |\n";
    let tex = "\\section{A}\nWith $w$ and\n\\[ v \\]\n";
    let counts = |cx: &mut TestAppContext, w: AnyWindowHandle| {
        for _ in 0..3 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
            cx.run_until_parked();
            cx.update_window(w, |_, w, cx| w.render_frame(cx))
                .expect("open");
        }
        cx.read(crate::formula::counts)
    };
    let (w, core, _) = editor(&[("other.tex", tex), ("a.md", md)], cx);
    assert_eq!(counts(cx, w), (0, 0), "the code asks for none");
    click(w, "View: Side by side", cx);
    assert_eq!(counts(cx, w), (5, 1));

    let (id, other) = cx.read(|cx| {
        let f = &core.read(cx).state.model.files[0];
        (f.id, f.editor.tabs[0].id)
    });
    let msg = telepad_app::editor::EdMsg::Activate(other);
    core.update(cx, |c, cx| {
        c.send(
            Msg::Files(telepad_app::files::FmMsg::Editor { id, msg }),
            cx,
        )
    });
    cx.run_until_parked();
    click(w, "View: Preview", cx);
    assert_eq!(counts(cx, w), (7, 1));
}

/// My Computer's programs: asked with the exact command, nothing before the
/// answer, Escape says no (#332).
#[gpui_kit::test]
fn uninstall_asks_with_the_command(cx: &mut TestAppContext) {
    use telepad_app::local::LcMsg;
    use telepad_core::model::{App, HostReport};
    use telepad_core::programs::{NoUninstall, UninstallEntry, uninstall_command};
    // High enough for the whole page.
    let (w, core, _) = window_of(cx, size(px(1900.), px(1600.)));
    let app = |name: &str, blocked| App {
        name: name.into(),
        key: name.into(),
        blocked,
        ..Default::default()
    };
    let apps = vec![
        app("Example Editor", None),
        app("Fixed Tool", Some(NoUninstall::NotRemovable)),
    ];
    core.update(cx, |c, _| {
        c.state.model.local.report = Some(HostReport {
            apps: Some(apps),
            ..Default::default()
        });
    });
    click(w, "My Computer", cx);
    let sees = |label: &str, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.try_find_by_label(label).is_some()
        })
        .expect("open")
    };
    assert!(!sees("Uninstall Fixed Tool…", cx), "no button");
    let ask = |cx: &mut TestAppContext| {
        click(w, "Uninstall Example Editor…", cx);
        let looking = cx.read(|cx| core.read(cx).state.model.local_work.looking.is_some());
        assert!(looking, "the click arrived");
        assert!(!sees("Start uninstaller", cx), "the command is read first");
        let result = uninstall_command(&UninstallEntry {
            command: Some(r"C:\Example Editor\un.exe /S"),
            ..Default::default()
        });
        let key = "Example Editor".into();
        let found = Msg::Local(LcMsg::Found { key, result });
        core.update(cx, |c, cx| c.send(found, cx));
        cx.run_until_parked();
        assert!(sees("Start uninstaller", cx));
    };
    let running =
        |cx: &TestAppContext| cx.read(|cx| core.read(cx).state.model.local_work.running.len());
    ask(cx);
    keys(w, &["enter"], cx);
    assert_eq!(running(cx), 0, "Enter starts nothing");
    keys(w, &["escape"], cx);
    assert!(!sees("Start uninstaller", cx));
    ask(cx);
    click(w, "Start uninstaller", cx);
    assert_eq!(running(cx), 1);
    assert!(!sees("Uninstall Example Editor…", cx), "a spinner instead");
}

/// A box of Windows features asks with the exact command (#333).
#[gpui_kit::test]
fn a_feature_box_asks_first(cx: &mut TestAppContext) {
    use telepad_core::features::Feature;
    use telepad_core::model::HostReport;
    let (w, core, _) = window_of(cx, size(px(1900.), px(1600.)));
    let feature = |name, title, state| Feature::new(name, title, state).expect("a name");
    let report = HostReport {
        features: Some(vec![
            feature("TelnetClient", "Telnet Client", 1),
            feature("Odd", "Odd Feature", 4),
        ]),
        ..Default::default()
    };
    core.update(cx, |c, _| c.state.model.local.report = Some(report));
    click(w, "My Computer", cx);
    let running = |cx: &TestAppContext| {
        let of =
            |f: &telepad_app::local::features::FeatureWork| (f.ask.is_some(), f.running.is_some());
        cx.read(|cx| of(&core.read(cx).state.model.local_work.features))
    };
    click(w, "Turn on Odd Feature…", cx);
    assert_eq!(running(cx), (false, false), "its state is unknown");
    click(w, "Turn off Telnet Client…", cx);
    assert_eq!(running(cx), (true, false));
    keys(w, &["escape"], cx);
    assert_eq!(running(cx), (false, false));
    click(w, "Turn off Telnet Client…", cx);
    click(w, "Turn off", cx);
    assert_eq!(running(cx), (false, true));
}

/// Side by side: the half in use takes the other one to its place, unless
/// that is switched off.
#[gpui_kit::test]
fn the_halves_scroll_together(cx: &mut TestAppContext) {
    use crate::text_editor::{places, scroll_half};
    let text: String = (0..400)
        .map(|n| format!("## Part {n}\n\ntext of it\n\n"))
        .collect();
    let (w, core, id) = editor(&[("long.md", &text)], cx);
    click(w, "View: Side by side", cx);
    let draw = |cx: &mut TestAppContext| {
        for _ in 0..4 {
            cx.run_until_parked();
            cx.update_window(w, |_, w, cx| w.render_frame(cx))
                .expect("open");
        }
        cx.read(|cx| places(id, cx))
    };
    draw(cx);
    cx.update(|cx| scroll_half(id, false, 400, cx));
    let (code, sheet) = draw(cx);
    assert!((code - 400.0).abs() < 1.0, "{code}");
    assert!(
        (sheet - code).abs() < 3.0,
        "preview at {sheet}, code at {code}"
    );
    cx.update(|cx| scroll_half(id, true, 800, cx));
    let (code, sheet) = draw(cx);
    assert!((sheet - 800.0).abs() < 1.0, "{sheet}");
    assert!(
        (sheet - code).abs() < 3.0,
        "preview at {sheet}, code at {code}"
    );
    core.update(cx, |c, cx| {
        let d = c.state.drafts.files.get_mut(&id).expect("a draft");
        d.editor.no_sync_scroll = true;
        cx.notify();
    });
    cx.update(|cx| scroll_half(id, false, 40, cx));
    let (code, sheet) = draw(cx);
    assert!((code - 40.0).abs() < 1.0 && sheet > 700.0, "{code} {sheet}");
}

/// Typing in a 1 MB Markdown file, with and without its preview (#327).
/// `cargo test --release -p telepad-gui typing_beside -- --ignored --nocapture`
#[gpui_kit::test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn typing_beside_a_big_preview(cx: &mut TestAppContext) {
    let part = "## Part\n\nSome *text* with `code` and a [link](https://example.org).\n\n\
                - one\n- two\n\n```sh\necho hello\n```\n\n";
    let text = part.repeat(1024 * 1024 / part.len());
    // 200 different formulas, 20 of them on the first page (#328).
    let math: String = (0..200)
        .map(|n| format!("Value $x_{{{n}}}^2 + \\frac{{{n}}}{{y}}$ and more.\n\n"))
        .collect();
    for (name, text) in [("big.md", text), ("math.md", math)] {
        println!("PERF {name}");
        typing_beside(name, &text, cx);
    }
}

fn typing_beside(name: &str, text: &str, cx: &mut TestAppContext) {
    let (w, _, _) = editor(&[(name, text)], cx);
    let time = |name: &str, cx: &mut TestAppContext| {
        cx.run_until_parked();
        keys(w, &["down"], cx);
        let mut times = Vec::new();
        for _ in 0..12 {
            let t = std::time::Instant::now();
            cx.update_window(w, |_, w, cx| {
                w.press("a", cx);
                w.render_frame(cx);
            })
            .expect("open");
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!("PERF typing, {name}: {:.1} ms", times[times.len() / 2]);
    };
    time("code", cx);
    click(w, "View: Side by side", cx);
    time("side by side", cx);
}

/// A file window of a host: `docs`, `a.txt` and 60 numbered files on both
/// sides.
fn files(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>, u64) {
    use telepad_app::files::{FmMsg, Mode, Side};
    use telepad_core::files::{Entry, Kind};
    let (w, core, _) = window(cx);
    let send = |m: FmMsg, cx: &mut TestAppContext| {
        core.update(cx, |c, cx| c.send(Msg::Files(m), cx));
        cx.run_until_parked();
    };
    send(FmMsg::Open("web-01".into()), cx);
    let id = cx.read(|cx| core.read(cx).state.model.files[0].id);
    let result = Ok((Mode::Sftp, "/srv".into(), None));
    let local_home = "/home/me".into();
    send(
        FmMsg::Connected {
            id,
            result,
            local_home,
        },
        cx,
    );
    let entry = |name: String, kind| Entry {
        name,
        kind,
        size: 5,
        ..Default::default()
    };
    let mut entries = vec![
        entry("docs".into(), Kind::Dir),
        entry("a.txt".into(), Kind::File),
    ];
    entries.extend((0..60).map(|i| entry(format!("f{i:03}"), Kind::File)));
    for (side, path) in [(Side::Local, "/home/me"), (Side::Remote, "/srv")] {
        let result = Ok((path.to_string(), entries.clone()));
        send(FmMsg::Listed { id, side, result }, cx);
    }
    core.update(cx, |c, _| c.effects.clear());
    cx.update_window(w, |_, w, cx| w.render_frame(cx))
        .expect("open");
    cx.run_until_parked();
    (w, core, id)
}

fn picked(core: &Entity<Core>, side: telepad_app::files::Side, cx: &TestAppContext) -> Vec<String> {
    cx.read(|cx| {
        let d = core.read(cx).state.drafts.files.values().next();
        d.expect("a draft").selected(side).iter().cloned().collect()
    })
}

/// The effects of the file windows since the last look.
fn asked(core: &Entity<Core>, cx: &mut TestAppContext) -> Vec<String> {
    core.update(cx, |c, _| {
        let fx = std::mem::take(&mut c.effects);
        fx.iter()
            .filter_map(|e| match e {
                Effect::Files(f) => Some(format!("{f:?}")),
                _ => None,
            })
            .collect()
    })
}

/// Keys act on the pane's list (#250), not while a field has the keyboard.
#[gpui_kit::test]
fn file_panes_follow_the_keys(cx: &mut TestAppContext) {
    use telepad_app::files::Side::{Local, Remote};
    let (w, core, _) = files(cx);
    keys(w, &["home", "down"], cx);
    assert_eq!(picked(&core, Local, cx), ["docs"]);
    keys(w, &["down", "shift-down"], cx);
    assert_eq!(picked(&core, Local, cx), ["a.txt", "f000"]);
    keys(w, &["end"], cx);
    assert_eq!(picked(&core, Local, cx), ["f059"]);
    type_text(w, "a", cx);
    assert_eq!(
        picked(&core, Local, cx),
        ["a.txt"],
        "a letter jumps to the name"
    );
    // The other pane.
    keys(w, &["tab", "home", "down"], cx);
    assert_eq!(picked(&core, Remote, cx), ["docs"]);
    asked(&core, cx);
    keys(w, &["enter"], cx);
    let fx = asked(&core, cx);
    assert!(fx.iter().any(|e| e.contains("/srv/docs")), "{fx:?}");
    // Ctrl+F: typing goes to the filter, Delete does nothing to the files.
    keys(w, &["tab", "end", "ctrl-f"], cx);
    type_text(w, "a.t", cx);
    keys(w, &["delete"], cx);
    let (filter, dialog) = cx.read(|cx| {
        let s = &core.read(cx).state;
        let f = &s.model.files[0];
        (
            s.drafts.files[&f.id].local_filter.clone(),
            f.dialog.is_some(),
        )
    });
    assert_eq!((filter.as_str(), dialog), ("a.t", false));
    // Back in the list Escape clears the filter.
    keys(w, &["escape", "escape"], cx);
    let filter = cx.read(|cx| {
        let s = &core.read(cx).state;
        s.drafts.files[&s.model.files[0].id].local_filter.clone()
    });
    assert_eq!(filter, "");
    keys(w, &["home", "down", "down", "delete"], cx);
    let dialog = cx.read(|cx| core.read(cx).state.model.files[0].dialog.is_some());
    assert!(dialog, "Delete asks first");
}

/// Files dragged onto the other pane are copied; the right button asks.
#[gpui_kit::test]
fn files_are_dragged_between_panes(cx: &mut TestAppContext) {
    use telepad_app::files::Side;
    let (w, core, _) = files(cx);
    // Where a name is drawn: the left pane's row and the right pane's.
    let rows = |name: &str, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            let mut v: Vec<_> = w
                .find_all_by_label(name)
                .iter()
                .map(|e| e.bounds().center())
                .collect();
            v.sort_by(|a, b| f32::from(a.x).total_cmp(&f32::from(b.x)));
            v
        })
        .expect("open")
    };
    let file = rows("a.txt", cx);
    let docs = rows("docs", cx);
    let drag = |from: Point<Pixels>, to: Point<Pixels>, button, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.pointer_move(from, None, cx);
            w.pointer_down(from, button, cx);
            for k in 1..=4 {
                let t = k as f32 / 4.0;
                let at =
                    gpui_kit::point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
                w.pointer_move(at, Some(button), cx);
                w.render_frame(cx);
            }
            w.pointer_up(to, button, cx);
        })
        .expect("open");
        cx.run_until_parked();
    };
    drag(file[0], file[1], MouseButton::Left, cx);
    let fx = asked(&core, cx);
    assert!(
        fx.iter()
            .any(|e| e.starts_with("Plan") && e.contains("a.txt")),
        "copied to the host: {fx:?}"
    );
    drag(file[0], docs[1], MouseButton::Right, cx);
    assert!(asked(&core, cx).is_empty(), "nothing before the answer");
    assert_eq!(picked(&core, Side::Local, cx), ["a.txt"]);
    click(w, "Move here", cx);
    let state = cx.read(|cx| {
        let s = &core.read(cx).state.model.files[0];
        s.dialog.is_some() || !s.transfers.is_empty()
    });
    assert!(state, "asked or planned");
}

/// The icons view (#260): the arrows go sideways, groups fold.
#[gpui_kit::test]
fn the_icons_view_moves_and_folds(cx: &mut TestAppContext) {
    use telepad_app::files::{FmMsg, Side};
    use telepad_core::files::view::{GroupBy, Mode};
    let (w, core, id) = files(cx);
    core.update(cx, |c, cx| {
        let mut look = c.state.model.files[0].local.look.clone();
        look.mode = Mode::Icons;
        look.group = GroupBy::Type;
        let side = Side::Local;
        c.send(Msg::Files(FmMsg::Look { id, side, look }), cx);
    });
    cx.run_until_parked();
    keys(w, &["home", "right", "right"], cx);
    assert_eq!(picked(&core, Side::Local, cx), ["a.txt"]);
    keys(w, &["end"], cx);
    assert_eq!(picked(&core, Side::Local, cx), ["f059"]);
    keys(w, &["home"], cx);
    click(w, "Folders", cx);
    let folded = cx.read(|cx| {
        let d = &core.read(cx).state.drafts.files[&id];
        d.folded.contains(&(Side::Local, "Folders".to_string()))
    });
    assert!(folded);
    keys(w, &["home", "right"], cx);
    assert_eq!(picked(&core, Side::Local, cx), ["a.txt"], "docs is folded");
}

/// Every tab of the lower panel and every dialog can be drawn.
#[gpui_kit::test]
fn file_dialogs_and_panels_are_drawn(cx: &mut TestAppContext) {
    use telepad_app::files::{Dialog, DialogKind, FileDraft, Side};
    use telepad_core::files::{Entry, Kind};
    let (w, core, id) = files(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| w.render_frame(cx))
            .expect("open");
    };
    let sets: [fn(&mut FileDraft); 5] = [
        |d| d.show_history = true,
        |d| d.show_shelf = true,
        |d| d.show_search = true,
        |d| d.show_usage = true,
        |d| {
            d.show_opts = true;
            d.show_preview = true;
            d.compare = true;
        },
    ];
    for set in sets {
        core.update(cx, |c, cx| {
            let d = c.state.drafts.files.get_mut(&id).expect("a draft");
            (d.show_history, d.show_shelf) = (false, false);
            (d.show_search, d.show_usage) = (false, false);
            set(d);
            cx.notify();
        });
        draw(cx);
    }
    let item = Entry {
        name: "a.txt".into(),
        kind: Kind::File,
        size: 5,
        perm: Some(0o644),
        owner: "me".into(),
        ..Default::default()
    };
    let items = vec![item.clone()];
    let kinds = [
        DialogKind::NewFolder,
        DialogKind::NewFile,
        DialogKind::Rename {
            from: "a.txt".into(),
        },
        DialogKind::Delete {
            items: items.clone(),
            measure: None,
            forever: true,
            refused: vec!["a.txt: too big".into()],
        },
        DialogKind::BatchRename {
            items: items.clone(),
        },
        DialogKind::Permissions {
            items: items.clone(),
        },
        DialogKind::Properties {
            item,
            path: "/srv/a.txt".into(),
            measure: None,
            sums: None,
            summing: false,
        },
        DialogKind::Compress {
            items: vec!["a.txt".into()],
        },
        DialogKind::ArchivePassword {
            name: "x.zip".into(),
        },
        DialogKind::ArchiveExisting {
            existing: vec!["a.txt".into()],
            files: 3,
            bytes: 10,
        },
    ];
    for kind in kinds {
        core.update(cx, |c, cx| {
            c.state
                .drafts
                .files
                .get_mut(&id)
                .expect("a draft")
                .show_opts = false;
            c.state.model.files[0].dialog = Some(Dialog {
                side: Side::Remote,
                dir: "/srv".into(),
                kind,
                error: Some("example".into()),
                busy: false,
            });
            cx.notify();
        });
        draw(cx);
        cx.update_window(w, |_, w, _| {
            let n = w.find_all_by_label("Close").len();
            assert!(n >= 2, "the window's and the dialog's x");
        })
        .ok();
    }
}

/// A database window with `shop`.`items` (id, name) open: two rows.
fn items_window(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>, u64) {
    use telepad_app::db::DbMsg;
    use telepad_core::db::{
        Cell, Column, DatabaseInfo, DbTarget, Engine, Grid, Index, IndexKind, ServerInfo,
        TableInfo, TableRef,
    };
    let (w, core, _) = window(cx);
    let send = |m: DbMsg, cx: &mut TestAppContext| {
        core.update(cx, |c, cx| c.send(Msg::Db(m), cx));
        cx.run_until_parked();
    };
    let target = DbTarget {
        host: "web-01".into(),
        engine: Engine::MySql,
        container: "shop-db".into(),
        container_id: "0123456789ab".into(),
        address: "192.0.2.5".into(),
        port: 3306,
    };
    send(DbMsg::Open(target), cx);
    let id = cx.read(|cx| core.read(cx).state.model.db[0].id);
    let store = Ok(());
    send(
        DbMsg::Loaded {
            id,
            profile: None,
            store,
            saved_password: false,
        },
        cx,
    );
    send(DbMsg::Connect(id), cx);
    let databases = vec![DatabaseInfo {
        name: "shop".into(),
        size: Some(1024),
    }];
    let version = "11.4.2-MariaDB".into();
    let result = Ok(ServerInfo { version, databases });
    send(DbMsg::Connected { id, result }, cx);
    let table = TableRef {
        database: "shop".into(),
        schema: String::new(),
        table: "items".into(),
    };
    send(
        DbMsg::SelectTable {
            id,
            table: table.clone(),
        },
        cx,
    );
    let column = |name: &str, kind: &str| Column {
        name: name.into(),
        type_name: kind.into(),
        nullable: name != "id",
        ..Default::default()
    };
    let info = TableInfo {
        table: table.clone(),
        columns: vec![column("id", "INT"), column("name", "VARCHAR")],
        indexes: vec![Index {
            name: "PRIMARY".into(),
            kind: IndexKind::Primary,
            columns: vec!["id".into()],
            constraint: true,
        }],
        ..Default::default()
    };
    send(
        DbMsg::InfoLoaded {
            id,
            table: table.clone(),
            result: Ok(info),
        },
        cx,
    );
    let grid = Grid {
        columns: vec!["id".into(), "name".into()],
        rows: vec![
            vec![Cell::Text("1".into()), Cell::Text("alpha".into())],
            vec![Cell::Text("2".into()), Cell::Null],
        ],
        truncated: false,
    };
    send(
        DbMsg::PageLoaded {
            id,
            table,
            offset: 0,
            result: Ok(grid),
            total: Some(2),
        },
        cx,
    );
    core.update(cx, |c, _| c.effects.clear());
    (w, core, id)
}

/// A double-click edits a cell; nothing is sent before Post shows the SQL
/// and Run is clicked (#53).
#[gpui_kit::test]
fn a_cell_is_edited_and_posted_after_asking(cx: &mut TestAppContext) {
    use telepad_app::db::{DbEffect, DbJob};
    let (w, core, _) = items_window(cx);
    let double = |label: &str, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            let position = w.find_by_label(label).bounds().center();
            w.pointer_move(position, None, cx);
            for click_count in 1..=2 {
                let (button, modifiers) = (MouseButton::Left, w.modifiers());
                let down = MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                };
                w.dispatch_event(down.to_platform_input(), cx);
                w.render_frame(cx);
                let up = MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                };
                w.dispatch_event(up.to_platform_input(), cx);
                w.render_frame(cx);
            }
        })
        .expect("open");
        cx.run_until_parked();
    };
    double("alpha", cx);
    type_text(w, "beta", cx);
    keys(w, &["enter"], cx);
    let edits = cx.read(|cx| core.read(cx).state.model.db[0].data.edits.changed.clone());
    assert_eq!(edits.get(&(0, 1)), Some(&Some("beta".to_string())));
    // Escape keeps what was there.
    double("beta", cx);
    type_text(w, "gamma", cx);
    keys(w, &["escape"], cx);
    let edits = cx.read(|cx| core.read(cx).state.model.db[0].data.edits.changed.clone());
    assert_eq!(edits.get(&(0, 1)), Some(&Some("beta".to_string())));
    let writes = |cx: &TestAppContext| {
        cx.read(|cx| {
            let fx = &core.read(cx).effects;
            fx.iter()
                .filter(|e| {
                    matches!(
                        e,
                        Effect::Db(DbEffect::Job {
                            job: DbJob::Apply { .. },
                            ..
                        })
                    )
                })
                .count()
        })
    };
    click(w, "Post (1)", cx);
    assert_eq!(writes(cx), 0, "only asked");
    click(w, "Run", cx);
    assert_eq!(writes(cx), 1);
}

/// The query editor: F9 runs the text, Shift+F9 the statement at the cursor;
/// every tab and the structure editor can be drawn.
#[gpui_kit::test]
fn queries_run_from_their_editor(cx: &mut TestAppContext) {
    use telepad_app::db::{DbMsg, DbTab};
    let (w, core, id) = items_window(cx);
    for t in DbTab::ALL {
        core.update(cx, |c, cx| c.send(Msg::Db(DbMsg::Tab(id, t)), cx));
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| w.render_frame(cx))
            .expect("open");
    }
    core.update(cx, |c, cx| {
        c.state.drafts.db.get_mut(&id).expect("a draft").queries[0] = "select 1; select 2".into();
        cx.notify();
    });
    cx.run_until_parked();
    click(w, "Run current statement", cx);
    let fx = cx.read(|cx| format!("{:?}", core.read(cx).effects));
    assert!(fx.contains("select 1") && !fx.contains("select 2"), "{fx}");
    core.update(cx, |c, cx| {
        c.send(Msg::Db(DbMsg::Tab(id, DbTab::Table)), cx);
        c.send(Msg::Db(DbMsg::StructureEdit(id)), cx);
    });
    cx.run_until_parked();
    click(w, "Add column", cx);
    let n = cx.read(|cx| {
        let d = &core.read(cx).state.drafts.db[&id];
        d.structure.as_ref().map(|e| e.columns.len())
    });
    assert_eq!(n, Some(3));
}

/// A PDF export (#153) embeds the window's fonts: text, arrows and degree
/// signs all have a glyph. `TELEPAD_TEST_PDF_OUT` keeps the file to look at.
#[test]
fn a_pdf_export_embeds_the_fonts() {
    use telepad_core::table_export::{Format, TableData, render};
    let t = TableData {
        title: "Ports in use on web-01".into(),
        columns: ["Port", "Bind", "→ Container", "Temp"]
            .map(String::from)
            .into(),
        rows: (0..60)
            .map(|i| {
                vec![
                    (8000 + i).to_string(),
                    format!("192.0.2.{i}"),
                    "443/tcp".into(),
                    format!("{}.5 °C", 30 + i % 40),
                ]
            })
            .collect(),
    };
    let fonts = [crate::assets::UBUNTU, crate::assets::HACK];
    let b = render(&t, Format::Pdf, &fonts, "Telepad · test").expect("a PDF");
    assert!(b.starts_with(b"%PDF-"));
    if let Ok(p) = std::env::var("TELEPAD_TEST_PDF_OUT") {
        std::fs::write(p, &b).expect("written");
    }
}

/// A database of a newer Telepad (#180): only the way out is shown.
#[gpui_kit::test]
fn a_newer_database_offers_the_update(cx: &mut TestAppContext) {
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| {
        let n = telepad_core::store::NewerSchema {
            found: 99,
            supported: 8,
            path: "data/telepad.db".into(),
            kind: "host",
            min_compatible: None,
        };
        c.state.model.fatal = Some(n.explanation());
        c.state.model.fatal_newer = Some(n);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update_window(w, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find_by_label("Open the database folder").is_some());
        assert!(w.try_find_by_label("Icons only").is_none(), "no pages");
    })
    .expect("open");
    click(w, "Update Telepad", cx);
    let asked = cx.read(|cx| core.read(cx).state.model.update.phase.clone());
    assert_eq!(asked, telepad_app::UpdatePhase::Checking);
}

/// `cargo test --release -p telepad-gui hundred_thousand -- --ignored --nocapture`
#[gpui_kit::test]
#[ignore = "measures the time of a frame"]
fn a_hundred_thousand_files_scroll(cx: &mut TestAppContext) {
    use telepad_app::files::Side;
    use telepad_core::files::view::Mode;
    let (w, core, id) = files(cx);
    for mode in [Mode::Details, Mode::Icons] {
        core.update(cx, |c, cx| {
            use telepad_core::files::{Entry, Kind};
            let entries = (0..100_000u64).map(|i| Entry {
                name: format!("File {:05}.log", (i * 7919) % 100_000),
                kind: Kind::File,
                size: i * 37,
                mtime: Some(1_700_000_000 + i as i64),
                perm: Some(0o644),
                ..Default::default()
            });
            let p = &mut c.state.model.files[0].local;
            p.entries = entries.collect();
            p.look.mode = mode;
            p.rev += 1;
            cx.notify();
        });
        let t = Instant::now();
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| w.render_frame(cx))
            .expect("open");
        let first = t.elapsed();
        let mut times = Vec::new();
        for i in 0..200 {
            core.update(cx, |c, cx| {
                let names = format!("File {:05}.log", (i * 487) % 100_000);
                let d = c.state.drafts.files.get_mut(&id).expect("a draft");
                d.cursor.insert(Side::Local, (names, 0));
                d.scroll_to = Some(Side::Local);
                cx.notify();
            });
            let t = Instant::now();
            cx.run_until_parked();
            cx.update_window(w, |_, w, cx| w.render_frame(cx))
                .expect("open");
            times.push(t.elapsed());
        }
        times.sort();
        eprintln!(
            "{mode:?}: first {first:?}, jumping {:?} typical, {:?} worst",
            times[100], times[199]
        );
    }
}

/// #297: in a small Telepad window a maximized file window keeps rows in its
/// lists, and nothing lies over the panel's tabs; the panel shrinks first.
#[gpui_kit::test]
fn a_small_window_keeps_the_file_lists(cx: &mut TestAppContext) {
    let (w, _, _) = files(cx);
    for (width, height) in [(900.0, 550.0), (1100.0, 620.0), (1900.0, 800.0)] {
        let (list, other, tab) = cx
            .update_window(w, |_, w, cx| {
                w.resize(size(px(width), px(height)));
                w.render_frame(cx);
                w.render_frame(cx);
                (
                    w.find_by_label("Files /home/me").bounds(),
                    w.find_by_label("Files /srv").bounds(),
                    w.find_by_label("Transfers").bounds(),
                )
            })
            .expect("open");
        for l in [list, other] {
            assert!(
                l.size.height >= px(crate::files::LIST_MIN - 4.0),
                "{width}×{height}: list only {:?} high",
                l.size.height
            );
            assert!(
                l.bottom() <= tab.top(),
                "{width}×{height}: list {l:?} reaches the panel tab {tab:?}"
            );
        }
    }
    assert!(
        crate::files::panel_height(190.0, 300.0) < 190.0,
        "the panel shrinks first"
    );
    assert_eq!(
        crate::files::panel_height(190.0, 300.0),
        crate::files::PANEL_MIN.max(135.0)
    );
    assert_eq!(
        crate::files::panel_height(150.0, 1000.0),
        150.0,
        "a dragged height stays"
    );
    assert_eq!(
        crate::files::panel_height(190.0, 100.0),
        crate::files::PANEL_MIN
    );
}

/// #306: the System section says which processor a Mac has, and why a value is
/// missing; never a bare question mark.
#[gpui_kit::test]
fn the_host_page_names_the_processor(cx: &mut TestAppContext) {
    use telepad_core::model::CoreKind;
    let (w, core, _) = window(cx);
    core.update(cx, |c, cx| {
        let r = c.state.model.hosts[0].report.as_mut().expect("reported");
        r.cpu_model = "Apple M2 Pro".into();
        r.cpu_cores = Some(12);
        r.cpu_core_kinds = [("performance", 8), ("efficiency", 4)]
            .map(|(name, count)| CoreKind {
                name: name.into(),
                count,
            })
            .to_vec();
        c.send(Msg::Select(Some(0)), cx);
    });
    cx.run_until_parked();
    let shows = |label: &str, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.try_find_by_label(label).is_some()
        })
        .expect("open")
    };
    assert!(shows(
        "Apple M2 Pro (12 cores: 8 performance + 4 efficiency)",
        cx
    ));
    assert!(shows("Uptime: not reported by this host", cx));
    core.update(cx, |c, cx| c.send(Msg::Select(Some(1)), cx));
    cx.run_until_parked();
    assert!(shows("CPU: not reported by this host", cx));
}
