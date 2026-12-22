//! How much a redraw costs with a large inventory and many windows open (#296).
//! `cargo test --release -p telepad-gui perf -- --ignored --nocapture` prints
//! the times; the counting tests run with the others.

use std::time::Instant;

use gpui_kit::base::Root;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, px, size};
use telepad_app::workspace::Win;
use telepad_app::{HostState, State};
use telepad_core::config::{HostEntry, SetKind};
use telepad_core::model::{Container, Disk, HostReport, Memory, PortMap};
use telepad_core::store::ThemePref;

use crate::core::Core;
use crate::shell::Shell;

fn host(id: i64) -> HostState {
    let mut h = HostState::new(HostEntry {
        id: Some(id),
        hostname: format!("192.0.2.{}", id % 250),
        ..HostEntry::new(format!("node-{id:02}").parse().unwrap())
    });
    let containers = (0..10)
        .map(|c| Container {
            id: format!("{id:04}{c:08}"),
            name: format!("app{c}-{id}"),
            image: format!("example/app{c}:1.{id}"),
            state: if c % 4 == 0 { "exited" } else { "running" }.into(),
            status: "Up 3 days".into(),
            ports: format!("0.0.0.0:{}->80/tcp", 8000 + c),
            stack: format!("stack{}", c % 3),
            published: vec![PortMap {
                host_ip: "0.0.0.0".into(),
                host_port: 8000 + c as u16,
                container_port: 80,
                proto: "tcp".into(),
            }],
            networks: vec![("bridge".into(), format!("172.17.0.{c}"))],
            ..Default::default()
        })
        .collect();
    let mut r = HostReport {
        os_pretty: "Ubuntu 24.04 LTS".into(),
        os_type: "Linux".into(),
        cpu_usage_pct: Some((id * 7 % 100) as f32),
        memory: Some(Memory {
            total_kb: 8_000_000,
            available_kb: 2_000_000,
            swap_total_kb: 0,
            swap_free_kb: 0,
        }),
        disks: vec![Disk {
            filesystem: "/dev/sda1".into(),
            mount: "/".into(),
            total_kb: 100_000_000,
            used_kb: 40_000_000,
            available_kb: 60_000_000,
        }],
        ..Default::default()
    };
    r.docker.runtime = "Docker version 27.0.3".into();
    r.docker.containers = containers;
    h.report = Some(r);
    h.updated = Some(Instant::now());
    h
}

/// 60 hosts, 600 containers, seven windows open.
fn big(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Core>, Entity<Shell>) {
    big_with(
        cx,
        &[
            Win::Sets(SetKind::Group),
            Win::Sets(SetKind::Cluster),
            Win::Docker,
            Win::Security,
            Win::Strategy,
            Win::Overview,
        ],
    )
}

fn big_with(
    cx: &mut TestAppContext,
    wins: &[Win],
) -> (AnyWindowHandle, Entity<Core>, Entity<Shell>) {
    cx.update(gpui_kit::init);
    let mut state = State::default();
    state.drafts.theme = ThemePref::Dark;
    state.model.hosts = (1..=60).map(host).collect();
    let core = cx.new(|_| Core::without_runtime(state));
    core.update(cx, |c, _| {
        let ws = &mut c.state.model.ws;
        for &win in wins {
            ws.open(win);
        }
    });
    let mut shell = None;
    let c = core.clone();
    let w = cx.open_window(size(px(1900.), px(1000.)), |w, cx| {
        let view = cx.new(|cx| Shell::new(c, w, cx));
        shell = Some(view.clone());
        Root::new(view, w, cx)
    });
    cx.run_until_parked();
    let w: AnyWindowHandle = w.into();
    cx.update_window(w, |_, w, cx| w.render_frame(cx))
        .expect("open");
    (w, core, shell.expect("built"))
}

/// Milliseconds per redraw after `poke`.
fn time(
    w: AnyWindowHandle,
    cx: &mut TestAppContext,
    n: u32,
    poke: impl Fn(&mut gpui_kit::App),
) -> f64 {
    let start = Instant::now();
    for _ in 0..n {
        cx.update_window(w, |_, w, cx| {
            poke(cx);
            frame(w, cx);
        })
        .expect("open");
    }
    start.elapsed().as_secs_f64() * 1000.0 / n as f64
}

#[gpui_kit::test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn perf_redraw_times(cx: &mut TestAppContext) {
    let (w, core, shell) = big(cx);
    let s = shell.entity_id();
    let spin = time(w, cx, 30, |cx| cx.notify(s));
    let c = core.clone();
    let change = time(w, cx, 30, move |cx| c.update(cx, |_, cx| cx.notify()));
    println!("PERF spinner step: {spin:.2} ms, model change: {change:.2} ms");
}

#[gpui_kit::test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn perf_page_times(cx: &mut TestAppContext) {
    for win in [
        Win::Sets(SetKind::Group),
        Win::Sets(SetKind::Cluster),
        Win::Docker,
        Win::Security,
        Win::Strategy,
        Win::Overview,
        Win::MyComputer,
    ] {
        let (w, core, _) = big_with(cx, &[win]);
        let change = time(w, cx, 10, move |cx| core.update(cx, |_, cx| cx.notify()));
        println!("PERF {win:?}: {change:.2} ms");
        cx.update_window(w, |_, w, _| w.remove_window()).ok();
    }
}

/// A frame as the window draws it: only what is dirty is built again
/// (`render_frame` builds everything).
fn frame(w: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    w.draw(cx).clear(cx);
}

fn redraw(w: AnyWindowHandle, cx: &mut TestAppContext, poke: impl FnOnce(&mut gpui_kit::App)) {
    cx.update_window(w, |_, w, cx| frame(w, cx)).expect("open");
    cx.run_until_parked();
    crate::perf::take_pages();
    cx.update_window(w, |_, w, cx| {
        poke(cx);
        frame(w, cx);
    })
    .expect("open");
}

#[gpui_kit::test]
fn only_what_changed_is_built_again(cx: &mut TestAppContext) {
    let (w, core, shell) = big(cx);
    // A spinner step in the top bar: no page.
    let s = shell.entity_id();
    redraw(w, cx, |cx| cx.notify(s));
    let built = crate::perf::take_pages();
    assert!(built.is_empty(), "{built:?}");
    // Something inside the Docker page: that page only.
    let desk = cx.read(|cx| shell.read(cx).desk.clone());
    let docker = cx
        .read(|cx| desk.read(cx).page_of(Win::Docker))
        .expect("shown");
    redraw(w, cx, |cx| cx.notify(docker));
    let built = crate::perf::take_pages();
    assert_eq!(built.keys().collect::<Vec<_>>(), ["Docker"], "{built:?}");
    // The model changed: the focused window at once, the others a moment
    // later in one frame, each once.
    let focused = cx.read(|cx| core.read(cx).state.model.ws.focused);
    assert_eq!(focused, Some(Win::Overview));
    redraw(w, cx, |cx| core.update(cx, |_, cx| cx.notify()));
    let built = crate::perf::take_pages();
    assert_eq!(built.keys().collect::<Vec<_>>(), ["Overview"], "{built:?}");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    cx.run_until_parked();
    cx.update_window(w, |_, w, cx| frame(w, cx)).expect("open");
    let built = crate::perf::take_pages();
    assert_eq!(built.len(), 5, "{built:?}");
    assert!(!built.contains_key("Overview"), "{built:?}");
    assert!(built.values().all(|&n| n == 1), "{built:?}");
    // A second passed: the pages that show ages ("12s ago") only.
    redraw(w, cx, |cx| cx.set_global(crate::core::Clock));
    let built = crate::perf::take_pages();
    assert!(built.contains_key("Overview"), "{built:?}");
    assert!(!built.contains_key("Docker"), "{built:?}");
}

#[gpui_kit::test]
fn the_docker_page_builds_only_what_shows(cx: &mut TestAppContext) {
    let (w, _, _) = big_with(cx, &[Win::Docker]);
    let (first, last) = cx
        .update_window(w, |_, w, cx| {
            w.render_frame(cx);
            (
                w.try_find_by_label("app0-1").is_some(),
                w.try_find_by_label("app0-60").is_some(),
            )
        })
        .expect("open");
    assert!(first, "the first host's containers show");
    assert!(!last, "the last host's are not built");
}

#[gpui_kit::test]
fn a_docker_stack_folds_and_opens(cx: &mut TestAppContext) {
    let (w, _, _) = big_with(cx, &[Win::Docker]);
    let shows = |w: AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.try_find_by_label("app0-1").is_some()
        })
        .expect("open")
    };
    assert!(shows(w, cx));
    crate::tests::click(w, "stack0", cx);
    assert!(!shows(w, cx), "folded");
    crate::tests::click(w, "stack0", cx);
    assert!(shows(w, cx), "open again");
}

#[gpui_kit::test]
fn host_cards_build_only_what_shows(cx: &mut TestAppContext) {
    let (w, core, _) = big_with(cx, &[Win::Overview]);
    core.update(cx, |c, cx| {
        c.state.drafts.overview_cards = true;
        cx.notify();
    });
    cx.run_until_parked();
    let found = |w: AnyWindowHandle, cx: &mut TestAppContext, label: &str| {
        cx.update_window(w, |_, w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
            w.try_find_by_label(label).is_some()
        })
        .expect("open")
    };
    assert!(found(w, cx, "Host node-01"), "the first card shows");
    assert!(!found(w, cx, "Host node-60"), "the last is not built");
}
