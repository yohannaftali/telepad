//! The window: top bar, page sidebar, the page, status bar, and the delete
//! question.

use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::workspace::{Win, WsMsg};
use telepad_app::{Model, Msg};
use telepad_core::config::SetKind;
use telepad_core::store::ThemePref;

use crate::core::Core;
use crate::hosts::Hosts;
use crate::icons::{self, icon, label};
use crate::theme;

pub struct Shell {
    core: Entity<Core>,
    pub table: Entity<TableState<Hosts>>,
    filter: Entity<InputState>,
    /// Dark theme as last applied.
    dark: Option<bool>,
    /// The delete question is on screen.
    asking: bool,
    _subs: Vec<Subscription>,
}

impl Shell {
    pub fn new(core: Entity<Core>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let hosts = Hosts::new(core.clone(), cx);
        let table = cx.new(|cx| TableState::new(hosts, w, cx).col_selectable(false));
        let filter =
            cx.new(|cx| InputState::new(w, cx).placeholder("Search host, IP, OS, container"));
        let subs = vec![
            cx.observe_in(&core, w, |s, _, w, cx| s.changed(w, cx)),
            cx.observe_window_appearance(w, |s, w, cx| s.changed(w, cx)),
            cx.observe_window_activation(w, |s, w, cx| {
                s.core.read(cx).set_focused(w.is_window_active());
            }),
            cx.subscribe_in(&filter, w, |s, input, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    s.core.update(cx, |c, cx| {
                        c.state.drafts.filter = text;
                        cx.notify();
                    });
                }
            }),
            // A click selects the row, a double-click opens the host.
            cx.subscribe_in(&table, w, |s, table, e: &TableEvent, _, cx| {
                if let TableEvent::DoubleClickedRow(row) = e
                    && let Some(&i) = table.read(cx).delegate().rows.get(*row)
                {
                    s.core.update(cx, |c, cx| c.send(Msg::Select(Some(i)), cx));
                }
            }),
        ];
        let mut s = Self {
            core,
            table,
            filter,
            dark: None,
            asking: false,
            _subs: subs,
        };
        s.changed(w, cx);
        s
    }

    /// The model changed (or the system's theme): rows, theme, dialogs.
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &self.core.read(cx).state;
        let dark = match state.drafts.theme {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let ask = state.model.pending_delete.clone().map(|(_, a)| a);
        if self.dark != Some(dark) {
            self.dark = Some(dark);
            theme::apply(dark, cx);
        }
        self.table.update(cx, |t, cx| {
            t.delegate_mut().fill(cx);
            cx.notify();
        });
        match ask {
            Some(alias) if !self.asking => {
                self.asking = true;
                self.ask_delete(alias, w, cx);
            }
            None => self.asking = false,
            _ => {}
        }
        cx.notify();
    }

    fn ask_delete(&mut self, alias: String, w: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        w.open_alert_dialog(cx, move |d, _, _| {
            let (yes, no) = (core.clone(), core.clone());
            d.title("Delete host")
                .description(format!(
                    "Delete {alias} from the host database? Its ssh config entry is removed too. \
                     Export first if you may need it back."
                ))
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    yes.update(cx, |c, cx| c.send(Msg::ConfirmDelete, cx));
                    true
                })
                .on_cancel(move |_, _, cx| {
                    no.update(cx, |c, cx| c.send(Msg::CancelDelete, cx));
                    true
                })
        });
    }

    fn top_bar(&self, cx: &App) -> Div {
        let s = &self.core.read(cx).state;
        let (m, now) = (&s.model, s.drafts.theme);
        let p = theme::pal(cx);
        let (refresh, menu) = (self.core.clone(), self.core.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(44.))
            .bg(cx.theme().sidebar)
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                label(icons::DATABASE, "Telepad")
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                Button::new("refresh-all")
                    .outline()
                    .label("Refresh all")
                    .disabled(m.busy > 0)
                    .on_click(move |_, _, cx| {
                        refresh.update(cx, |c, cx| c.send(Msg::RefreshAll, cx));
                    }),
            )
            .child(label(icons::DOT, format!("{} up", m.online_count())).text_color(rgb(p.green)))
            .child(label(icons::DOT, format!("{} down", m.offline_count())).text_color(rgb(p.red)))
            .child(format!("{} hosts", m.hosts.len()))
            .children((m.busy > 0).then(|| format!("{} loading", m.busy)))
            .child(div().flex_1())
            .child(
                Button::new("theme")
                    .ghost()
                    .label("Theme")
                    .dropdown_caret(true)
                    .dropdown_menu(move |pm, _, _| {
                        ThemePref::ALL.into_iter().fold(pm, |pm, t| {
                            let core = menu.clone();
                            pm.item(PopupMenuItem::new(t.title()).checked(t == now).on_click(
                                move |_, _, cx| {
                                    core.update(cx, |c, cx| c.send(Msg::SetTheme(t), cx));
                                },
                            ))
                        })
                    }),
            )
    }

    fn sidebar(&self, cx: &App) -> Stateful<Div> {
        let m = &self.core.read(cx).state.model;
        let folded = m.ws.sidebar_collapsed;
        let t = cx.theme();
        let hover = t.sidebar_accent;
        let toggle = self.core.clone();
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
                row("Fold the sidebar")
                    .hover(move |s| s.bg(hover))
                    .child(icon(icons::SIDEBAR).text_size(px(18.)))
                    .children((!folded).then_some("Pages"))
                    .on_click(move |_, _, cx| {
                        toggle.update(cx, |c, cx| {
                            c.send(Msg::Ws(WsMsg::SetSidebarCollapsed(!folded)), cx);
                        });
                    }),
            );
        for (title, pages) in pages() {
            if !folded {
                bar = bar.child(
                    div()
                        .px_2()
                        .pt_3()
                        .pb_1()
                        .text_size(px(11.))
                        .text_color(t.muted_foreground)
                        .child(title),
                );
            }
            for (win, glyph, name) in pages {
                let on = m.ws.focused == Some(win) && m.ws.is_open(win);
                let core = self.core.clone();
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
                        .map(|d| {
                            if folded {
                                d.tooltip(move |w, cx| Tooltip::new(name).build(w, cx))
                            } else {
                                d.child(name)
                            }
                        })
                        .on_click(move |_, _, cx| {
                            core.update(cx, |c, cx| c.send(open(win), cx));
                        }),
                );
            }
        }
        bar
    }

    fn page(&self, cx: &App) -> Div {
        let m = &self.core.read(cx).state.model;
        let page = div().size_full().flex().flex_col();
        if let Some(e) = &m.fatal {
            return page.p_4().child(e.clone());
        }
        let weak = cx.theme().muted_foreground;
        let shown = m.ws.focused.filter(|&w| m.ws.is_open(w));
        if shown.is_none_or(|w| w == Win::Overview) {
            let rows = self.table.read(cx).delegate().rows.len();
            return page
                .gap_2()
                .p_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().w(px(300.)).child(Input::new(&self.filter)))
                        .child(
                            div()
                                .text_color(weak)
                                .child(format!("{rows} of {} hosts", m.hosts.len())),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(DataTable::new(&self.table).stripe(true)),
                );
        }
        let back = self.core.clone();
        page.items_center()
            .justify_center()
            .gap_3()
            .child(div().text_size(px(18.)).child(page_name(m)))
            .child(
                div()
                    .text_color(weak)
                    .child("This page is not part of the trial window; open it in Telepad."),
            )
            .child(
                Button::new("back")
                    .primary()
                    .label("Back to Hosts")
                    .on_click(move |_, _, cx| {
                        back.update(cx, |c, cx| c.send(open(Win::Overview), cx));
                    }),
            )
    }

    fn status_bar(&self, cx: &App) -> Div {
        let m = &self.core.read(cx).state.model;
        let db = m
            .db_path
            .as_ref()
            .map(|p| format!("database: {}", p.display()));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(26.))
            .text_size(px(12.))
            .bg(cx.theme().status_bar)
            .border_t_1()
            .border_color(cx.theme().sidebar_border)
            .text_color(cx.theme().muted_foreground)
            .children(db)
            .child(concat!("v", env!("CARGO_PKG_VERSION"), " · GPUI trial"))
            .children(
                m.message_at(Instant::now())
                    .map(|t| div().text_color(cx.theme().foreground).child(t.to_string())),
            )
    }
}

fn open(w: Win) -> Msg {
    Msg::Ws(WsMsg::Open(w))
}

type Page = (Win, &'static str, &'static str);

/// Pages of the sidebar, as in the egui window (without file windows).
fn pages() -> [(&'static str, Vec<Page>); 3] {
    [
        (
            "MONITOR",
            vec![
                (Win::MyComputer, icons::DESKTOP, "My Computer"),
                (Win::Sets(SetKind::Group), icons::FOLDERS, "Groups"),
                (
                    Win::Sets(SetKind::Cluster),
                    icons::CIRCLES_THREE,
                    "Clusters",
                ),
                (Win::Overview, icons::OVERVIEW, "Hosts"),
                (Win::Security, icons::SHIELD, "Security"),
                (Win::Certificates, icons::LOCK, "Certificates"),
            ],
        ),
        (
            "CONTAINERS",
            vec![
                (Win::Docker, icons::CONTAINER, "Docker / Podman"),
                (Win::Kube, icons::NETWORK, "Kubernetes"),
                (Win::Swarm, icons::STACK, "Docker Swarm"),
                (Win::Portainers, icons::CONTAINER, "Portainers"),
            ],
        ),
        (
            "TOOLS",
            vec![
                (Win::Keys, icons::KEY, "Authorized keys"),
                (Win::HostSync, icons::SYNC, "Host Management"),
                (Win::Config, icons::GEAR, "Config"),
            ],
        ),
    ]
}

fn page_name(m: &Model) -> String {
    let Some(w) = m.ws.focused else {
        return String::new();
    };
    if w == Win::Host
        && let Some(h) = m.selected.and_then(|i| m.hosts.get(i))
    {
        return format!("Host — {}", h.entry.alias);
    }
    pages()
        .iter()
        .flat_map(|(_, p)| p)
        .find(|p| p.0 == w)
        .map_or("Page".into(), |p| p.2.to_string())
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.top_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(cx))
                    .child(div().flex_1().min_w_0().h_full().child(self.page(cx))),
            )
            .child(self.status_bar(cx))
    }
}
