//! The window: top bar, page sidebar, the workspace with its inner windows,
//! status bar and dialogs.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::workspace::{Win, WkMsg, WsMsg};
use telepad_app::{ClusterKind, Msg, UpdatePhase};
use telepad_core::config::SetKind;
use telepad_core::store::ThemePref;
use telepad_core::update::CURRENT_VERSION;

use crate::core::Core;
use crate::desk::Desk;
use crate::icons::{self, icon, label};
use crate::pages::title;
use crate::picker::{Kind, Picker};
use crate::theme::{self, pal};
use crate::ui::{Act, P};
use crate::{
    certs, cluster, config, dialogs, docker, host, host_sync, hosts, keys, logins, portainer,
    security, sets, strategy,
};

pub struct Shell {
    core: Entity<Core>,
    pub desk: Entity<Desk>,
    workspaces: Entity<Picker>,
    windows: Entity<Picker>,
    /// Dark theme as last applied.
    dark: Option<bool>,
    _subs: Vec<Subscription>,
}

impl Shell {
    pub fn new(core: Entity<Core>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe_in(&core, w, |s, _, w, cx| s.changed(w, cx)),
            cx.observe_window_appearance(w, |s, w, cx| s.changed(w, cx)),
            cx.observe_window_activation(w, |s, w, cx| {
                s.core.read(cx).set_focused(w.is_window_active());
            }),
        ];
        // Closing asks first when something would be lost (#99).
        let guard = core.clone();
        w.on_window_should_close(cx, move |_, cx| {
            guard.update(cx, |c, cx| {
                if !c.state.model.quit && c.state.drafts.ws_leave.is_none() {
                    c.send(Msg::Wk(WkMsg::AskQuit), cx);
                }
                c.state.model.quit
            })
        });
        let page = {
            let core = core.clone();
            Rc::new(
                move |win: Win, _focused: bool, w: &mut Window, cx: &mut App| {
                    // A Config page restored with a workspace reads its files
                    // the first time it shows.
                    let c = &core.read(cx).state.model.config;
                    if win == Win::Config && c.current.is_none() && !c.loading && c.error.is_none()
                    {
                        let core = core.clone();
                        w.defer(cx, move |_, cx| {
                            let msg = Msg::Config(telepad_app::config::CfgMsg::Refresh);
                            core.update(cx, |c, cx| c.send(msg, cx));
                        });
                    }
                    content(&core, win, cx)
                },
            )
        };
        let desk = cx.new(|cx| Desk::new(core.clone(), page, cx));
        let workspaces = cx.new(|cx| Picker::new(core.clone(), Kind::Workspaces, w, cx));
        let windows = cx.new(|cx| Picker::new(core.clone(), Kind::Windows, w, cx));
        let mut s = Self {
            core,
            desk,
            workspaces,
            windows,
            dark: None,
            _subs: subs,
        };
        s.changed(w, cx);
        s
    }

    /// The model changed (or the system's theme): rows, theme, the end.
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &self.core.read(cx).state;
        if state.model.quit {
            w.remove_window();
            return;
        }
        let dark = match state.drafts.theme {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        if self.dark != Some(dark) {
            self.dark = Some(dark);
            theme::apply(dark, cx);
        }
        cx.notify();
    }

    fn top_bar(&self, p: &P<'_>) -> Div {
        let m = p.m;
        let c = pal(p.cx);
        let line = || div().w(px(1.)).h(px(22.)).bg(p.cx.theme().sidebar_border);
        let update = match &m.update.phase {
            UpdatePhase::Installed(v) => Some(
                p.act(
                    "restart",
                    Act::Add,
                    icons::REFRESH,
                    &format!("Restart for {v}"),
                )
                .on_click(p.send(Msg::Restart))
                .into_any_element(),
            ),
            UpdatePhase::Installing => Some(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(Spinner::new())
                    .child("updating…")
                    .into_any_element(),
            ),
            _ => m.update.banner().map(|n| {
                p.act(
                    "update",
                    Act::Add,
                    icons::IMPORT,
                    &format!("Update {} available", n.version),
                )
                .tooltip(format!("Installed: {CURRENT_VERSION}"))
                .on_click(p.send(Msg::UpdateWindow(true)))
                .into_any_element()
            }),
        };
        let items = div()
            .flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                label(icons::DATABASE, "Telepad")
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(line())
            .children(update)
            .child(
                p.button("refresh-all", icons::REFRESH, "Refresh all")
                    .disabled(m.busy > 0)
                    .on_click(p.send(Msg::RefreshAll)),
            )
            .child(line())
            .child(self.workspaces.clone())
            .child(self.windows.clone())
            .child(arrange(p))
            .child(line())
            .child(label(icons::DOT, format!("{} up", m.online_count())).text_color(rgb(c.green)))
            .child(label(icons::DOT, format!("{} down", m.offline_count())).text_color(rgb(c.red)))
            .child(format!("{} hosts", m.hosts.len()))
            .when(m.busy > 0, |d| {
                d.child(Spinner::new()).child(format!("{} loading", m.busy))
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .bg(p.cx.theme().sidebar)
            .border_b_1()
            .border_color(p.cx.theme().sidebar_border)
            .child(items)
            .child(settings_menu(p))
    }

    fn sidebar(&self, p: &P<'_>) -> Stateful<Div> {
        let m = p.m;
        let folded = m.ws.sidebar_collapsed;
        let t = p.cx.theme();
        let hover = t.sidebar_accent;
        let row = |id: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .test_support()
                .aria_label(id)
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px_2()
                .h(px(30.))
                .rounded(px(6.))
                .cursor_pointer()
        };
        let fold = if folded {
            "Show page names"
        } else {
            "Icons only"
        };
        let mut bar = div()
            .id("sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if folded { 48. } else { 208. }))
            .h_full()
            .overflow_y_scroll()
            .p_1p5()
            .gap_0p5()
            .bg(t.sidebar)
            .text_color(t.sidebar_foreground)
            .border_r_1()
            .border_color(t.sidebar_border)
            .child(
                row(fold)
                    .hover(move |s| s.bg(hover))
                    .tooltip(move |w, cx| Tooltip::new(fold).build(w, cx))
                    .child(icon(icons::SIDEBAR).text_size(px(18.)))
                    .children((!folded).then_some("Pages"))
                    .on_click(p.send(Msg::Ws(WsMsg::SetSidebarCollapsed(!folded)))),
            );
        // This computer's file window (#224), when it is open.
        let local_files = m
            .files
            .iter()
            .find(|s| s.host.alias == telepad_core::config::LOCAL_ALIAS)
            .map(|s| Win::Files(s.id));
        for (section, pages) in sections(p, local_files) {
            if !folded {
                bar = bar.child(
                    div()
                        .px_2()
                        .pt_3()
                        .pb_1()
                        .text_size(px(11.))
                        .text_color(t.muted_foreground)
                        .child(section),
                );
            }
            for Page {
                win,
                glyph,
                name,
                tip,
                msg,
            } in pages
            {
                let on = win.is_some_and(|w| m.ws.focused == Some(w) && m.ws.is_open(w));
                bar = bar.child(
                    row(name)
                        .map(|d| {
                            if on {
                                d.bg(t.sidebar_primary)
                                    .text_color(t.sidebar_primary_foreground)
                            } else {
                                d.hover(move |s| s.bg(hover))
                            }
                        })
                        .child(icon(glyph).text_size(px(18.)))
                        .children((!folded).then_some(name))
                        .tooltip(move |w, cx| Tooltip::new(format!("{name}: {tip}")).build(w, cx))
                        .on_click(p.send(msg)),
                );
            }
        }
        bar
    }

    fn status_bar(&self, p: &P<'_>) -> Div {
        let m = p.m;
        let amber: Hsla = rgb(pal(p.cx).amber).into();
        let paused = if m.strategy.paused {
            Some(strategy::paused_text(m))
        } else {
            match m.paused_hosts.len() {
                0 => None,
                1 => Some("1 host paused".into()),
                n => Some(format!("{n} hosts paused")),
            }
        };
        let bg = telepad_app::background_transfers(m);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(26.))
            .overflow_hidden()
            .text_size(px(12.))
            .bg(p.cx.theme().status_bar)
            .border_t_1()
            .border_color(p.cx.theme().sidebar_border)
            .text_color(p.weak())
            .children(m.db_path.as_ref().map(|path| {
                let tip = m
                    .ssh_config_path
                    .as_ref()
                    .map(|c| format!("ssh uses the generated file {}", c.display()));
                div()
                    .id("db-path")
                    .child(format!("database: {}", path.display()))
                    .when_some(tip, |d, tip| {
                        d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    })
            }))
            .child(format!("v{CURRENT_VERSION}"))
            .children(m.update.error.as_ref().map(|e| {
                let tip = format!("Update check failed: {e}");
                icon(icons::WARNING)
                    .id("update-error")
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            }))
            .children(paused.map(|text| {
                label(icons::PAUSE, text)
                    .id("paused")
                    .text_color(amber)
                    .cursor_pointer()
                    .on_click(p.send(Msg::StrategyOpen))
            }))
            .children(m.newer_db.map(|v| {
                div().text_color(amber).child(format!(
                    "database from a newer Telepad (schema {v}): some features need an update"
                ))
            }))
            .when(bg > 0, |d| {
                d.child(label(
                    icons::ARROW_RIGHT,
                    format!("{bg} file transfer(s) running in the background"),
                ))
            })
            .children(m.message_at(Instant::now()).map(|t| {
                div()
                    .text_color(p.cx.theme().foreground)
                    .child(t.to_string())
            }))
    }
}

/// Tile, Stack, Minimize all, Restore all (#94).
fn arrange(p: &P<'_>) -> impl IntoElement + use<> {
    let groups = &p.m.ws.groups;
    let shown = groups.iter().any(|g| !g.minimized);
    let minimized = groups.iter().any(|g| g.minimized);
    let core = p.core.clone();
    p.button("arrange", icons::GRID_FOUR, "Arrange")
        .dropdown_caret(true)
        .disabled(groups.is_empty())
        .dropdown_menu(move |menu, _, cx| {
            // The size when the menu opens, not when the bar was drawn.
            let [w, h] = core.read(cx).state.drafts.ws_area;
            [
                (icons::GRID_FOUR, "Tile", shown, WsMsg::Tile { w, h }),
                (icons::BROWSERS, "Stack", shown, WsMsg::Stack { w, h }),
                (
                    icons::ARROW_LINE_DOWN,
                    "Minimize all",
                    shown,
                    WsMsg::MinimizeAll,
                ),
                (
                    icons::ARROW_LINE_UP,
                    "Restore all",
                    minimized,
                    WsMsg::RestoreAll,
                ),
            ]
            .into_iter()
            .fold(menu, |menu, (glyph, text, on, msg)| {
                menu.item(menu_item(&core, glyph, text, Msg::Ws(msg)).disabled(!on))
            })
        })
}

/// A menu row with an icon that sends `msg`.
fn menu_item(
    core: &Entity<Core>,
    glyph: &'static str,
    text: &'static str,
    msg: Msg,
) -> PopupMenuItem {
    let core = core.clone();
    PopupMenuItem::element(move |_, _| label(glyph, text))
        .accessibility_label(text)
        .on_click(move |_, _, cx| core.update(cx, |c, cx| c.send(msg.clone(), cx)))
}

/// The menu at the top right: theme, Update Strategy, software update.
fn settings_menu(p: &P<'_>) -> impl IntoElement + use<> {
    let core = p.core.clone();
    Button::new("menu")
        .ghost()
        .accessibility_label("Settings")
        .tooltip("Settings (theme, editor colours) · Update Strategy · Software update")
        .child(icon(icons::MENU).text_size(px(20.)))
        .dropdown_menu(move |menu, window, cx| {
            let now = core.read(cx).state.drafts.theme;
            let menu = ThemePref::ALL
                .into_iter()
                .fold(menu.label("Theme"), |menu, t| {
                    let core = core.clone();
                    menu.item(PopupMenuItem::new(t.title()).checked(t == now).on_click(
                        move |_, _, cx| {
                            core.update(cx, |c, cx| c.send(Msg::SetTheme(t), cx));
                        },
                    ))
                });
            let p = P::new(&core, cx);
            let schemes = crate::text_editor::scheme_items(&p);
            let editor = crate::menu::Item::sub(icons::PALETTE, "Editor colours", schemes);
            crate::menu::fill(
                &[crate::menu::Item::Sep, editor, crate::menu::Item::Sep],
                menu,
                window,
                cx,
            )
            .item(menu_item(
                &core,
                icons::CLOCK,
                "Update Strategy…",
                Msg::StrategyOpen,
            ))
            .item(menu_item(
                &core,
                icons::IMPORT,
                "Software update…",
                Msg::UpdateWindow(true),
            ))
        })
}

struct Page {
    /// The window that lights this row, when it is the one in front.
    win: Option<Win>,
    glyph: &'static str,
    name: &'static str,
    tip: &'static str,
    msg: Msg,
}

/// The rows of the sidebar.
fn sections(p: &P<'_>, local_files: Option<Win>) -> [(&'static str, Vec<Page>); 3] {
    let open = |w: Win| Msg::Ws(WsMsg::Open(w));
    let page = |w: Win, tip: &'static str, msg: Msg| {
        let glyph = title(p.m, w).0;
        let name = match w {
            Win::MyComputer => "My Computer",
            Win::Sets(SetKind::Group) => "Groups",
            Win::Sets(SetKind::Cluster) => "Clusters",
            Win::Overview => "Hosts",
            Win::Security => "Security",
            Win::Certificates => "Certificates",
            Win::Docker => "Docker / Podman",
            Win::Kube => "Kubernetes",
            Win::Swarm => "Docker Swarm",
            Win::Portainers => "Portainers",
            Win::Keys => "Authorized keys",
            Win::HostSync => "Host Management",
            _ => "Config",
        };
        Page {
            win: Some(w),
            glyph,
            name,
            tip,
            msg,
        }
    };
    let plain = |w: Win, tip| page(w, tip, open(w));
    // Pages with a session of their own: opened once, then brought forward.
    let once = |w: Win, tip, first: Msg| {
        let msg = if p.m.ws.is_open(w) { open(w) } else { first };
        page(w, tip, msg)
    };
    use telepad_app::security::ScMsg;
    [
        (
            "MONITOR",
            vec![
                plain(
                    Win::MyComputer,
                    "This computer: system, usage, disks, network, Docker, ports; Terminal and Files",
                ),
                plain(
                    Win::Sets(SetKind::Group),
                    "Your host groups (and Ungrouped); open one for its hosts",
                ),
                plain(
                    Win::Sets(SetKind::Cluster),
                    "Your host clusters (separate from groups); open one for its hosts",
                ),
                plain(
                    Win::Overview,
                    "All hosts as a table or cards; SSH and Files per host",
                ),
                page(
                    Win::Security,
                    "Security findings of every host: exposed services, startup entries, keys, \
                     processes, connections, IOCs and Hunt",
                    Msg::Security(ScMsg::Open),
                ),
                page(
                    Win::Certificates,
                    "TLS certificates every host serves and keeps: kind, expiry, wrong names, \
                     ports that disagree, renewed but not deployed",
                    Msg::Security(ScMsg::CertOpen),
                ),
            ],
        ),
        (
            "CONTAINERS",
            vec![
                plain(Win::Docker, "Containers of all hosts, grouped by stack"),
                plain(Win::Kube, "Kubernetes clusters found on your hosts"),
                plain(Win::Swarm, "Docker Swarm clusters found on your hosts"),
                page(
                    Win::Portainers,
                    "Your Portainer servers, their environments and stacks",
                    Msg::Portainer(telepad_app::portainer::PtMsg::OpenList),
                ),
            ],
        ),
        (
            "TOOLS",
            vec![
                Page {
                    win: local_files,
                    glyph: icons::FOLDER_OPEN,
                    name: "This computer files",
                    tip: "Browse this computer's folders side by side and copy between them",
                    msg: Msg::Files(telepad_app::files::FmMsg::Open(
                        telepad_core::config::LOCAL_ALIAS.to_string(),
                    )),
                },
                once(
                    Win::Keys,
                    "The keys on each server, by server or by key; add or revoke",
                    Msg::KeysOpen,
                ),
                once(
                    Win::HostSync,
                    "Compare and sync with an OpenSSH config",
                    Msg::HostSync(telepad_app::hostsync::HsMsg::Open),
                ),
                page(
                    Win::Config,
                    "Every configuration file; edit settings as a form or JSON; export / import \
                     all as a zip",
                    Msg::Config(telepad_app::config::CfgMsg::Open),
                ),
            ],
        ),
    ]
}

/// What an inner window shows.
fn content(core: &Entity<Core>, win: Win, cx: &App) -> AnyElement {
    let p = P::new(core, cx);
    match win {
        Win::Overview => hosts::page(&p),
        Win::Sets(kind) => sets::page(&p, kind),
        Win::SetHosts(id) => sets::hosts_page(&p, id),
        Win::Keys => keys::page(&p),
        Win::Strategy => strategy::page(&p),
        Win::Logins(id) => logins::page(&p, id),
        Win::HostSync => host_sync::page(&p),
        Win::Config => config::page(&p),
        Win::Files(id) => crate::files::page(&p, id),
        Win::Editor(id) => crate::text_editor::page(&p, id),
        Win::Portainers => portainer::page(&p),
        Win::Portainer(id) => portainer::server_page(&p, id),
        Win::PtStack(id) => portainer::stack_page(&p, id),
        Win::PtVars(id) => portainer::vars_page(&p, id),
        Win::Host => host::host_page(&p),
        Win::MyComputer => host::local_page(&p),
        Win::Security => security::page(&p),
        Win::Certificates => certs::page(&p),
        Win::Docker => docker::page(&p),
        Win::Kube => cluster::page(&p, ClusterKind::Kube),
        Win::Swarm => cluster::page(&p, ClusterKind::Swarm),
        _ => div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(div().text_size(px(18.)).child(title(p.m, win).1))
            .child(p.note("This page has not moved to the new window yet (#273)."))
            .into_any_element(),
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let core = self.core.clone();
        let p = P::new(&core, cx);
        let t = cx.theme();
        let root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .bg(t.background)
            .text_color(t.foreground)
            .child(self.top_bar(&p));
        let root = match &p.m.fatal {
            Some(e) => root.child(div().flex_1().p_4().child(p.red(e.clone()))),
            None => root.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(&p))
                    .child(div().flex_1().min_w_0().h_full().child(self.desk.clone())),
            ),
        };
        let menu = core.read(cx).menu.as_ref().map(|o| {
            deferred(
                anchored()
                    .position(o.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(o.menu.clone()),
            )
            .with_priority(20)
        });
        root.child(self.status_bar(&p))
            .children(dialogs::all(&p))
            .children(menu)
    }
}
