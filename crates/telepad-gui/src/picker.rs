//! The searchable dropdowns of the top bar (#92, #94): workspaces and open
//! windows. Search on top, up / down move, Enter picks, Escape closes.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::workspace::{WkMsg, WsMsg};
use telepad_app::{Msg, matches_query};
use telepad_core::prefs::Current;

use crate::core::Core;
use crate::icons::{self, icon, label};
use crate::pages::title;
use crate::theme::pal;
use crate::ui::{P, tool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Workspaces,
    Windows,
}

struct Item {
    glyph: &'static str,
    label: String,
    current: bool,
    note: &'static str,
    msg: Msg,
    /// A trailing delete icon: its tip and message.
    delete: Option<(String, Msg)>,
}

struct Footer {
    glyph: &'static str,
    label: &'static str,
    tip: &'static str,
    enabled: bool,
    msg: Msg,
}

pub struct Picker {
    core: Entity<Core>,
    kind: Kind,
    query: Entity<InputState>,
    highlight: usize,
    open: bool,
}

/// Longer button texts end in "…" so the top bar keeps its place.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

fn items(kind: Kind, p: &P<'_>) -> Vec<Item> {
    let m = p.m;
    match kind {
        Kind::Windows => {
            m.ws.open_windows()
                .into_iter()
                .map(|(w, minimized)| {
                    let (glyph, label) = title(m, w);
                    Item {
                        glyph,
                        label,
                        current: m.ws.focused == Some(w),
                        note: if minimized { "minimized" } else { "" },
                        msg: Msg::Ws(WsMsg::Open(w)),
                        delete: None,
                    }
                })
                .collect()
        }
        Kind::Workspaces => [Current::None, Current::Own]
            .into_iter()
            .chain(m.wss.custom.iter().map(|(l, _)| Current::Custom(l.clone())))
            .map(|c| {
                let name = c.label().to_string();
                Item {
                    glyph: match c {
                        Current::None => icons::X_CIRCLE,
                        _ => icons::LAYOUT,
                    },
                    current: c == m.wss.current,
                    note: match c {
                        Current::None => "no windows",
                        Current::Own => "default",
                        Current::Custom(_) => "",
                    },
                    delete: matches!(c, Current::Custom(_)).then(|| {
                        (
                            format!("Delete the workspace {name}…"),
                            Msg::Wk(WkMsg::AskDelete(name.clone())),
                        )
                    }),
                    label: name,
                    msg: Msg::Wk(WkMsg::Switch(c)),
                }
            })
            .collect(),
    }
}

fn footer(kind: Kind, p: &P<'_>) -> Vec<Footer> {
    if kind == Kind::Windows {
        return Vec::new();
    }
    vec![
        Footer {
            glyph: icons::SAVE,
            label: "Save",
            tip: "Save the windows of this workspace now (changes are saved automatically too)",
            enabled: p.m.wss.current != Current::None && p.m.prefs_ok,
            msg: Msg::Wk(WkMsg::Save),
        },
        Footer {
            glyph: icons::PLUS,
            label: "Add…",
            tip: "A new workspace with the windows that are open now",
            enabled: p.m.prefs_ok,
            msg: Msg::Wk(WkMsg::AskAdd),
        },
    ]
}

impl Picker {
    pub fn new(core: Entity<Core>, kind: Kind, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = match kind {
            Kind::Workspaces => "Search workspaces…",
            Kind::Windows => "Search windows…",
        };
        let query = cx.new(|cx| InputState::new(w, cx).placeholder(hint));
        cx.subscribe(&query, |s, _, e: &InputEvent, cx| match e {
            InputEvent::Change => {
                s.highlight = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                let pick = s.shown(cx).into_iter().nth(s.highlight).map(|i| i.msg);
                if let Some(msg) = pick {
                    s.pick(msg, cx);
                }
            }
            _ => {}
        })
        .detach();
        cx.observe(&core, |_, _, cx| cx.notify()).detach();
        Self {
            core,
            kind,
            query,
            highlight: 0,
            open: false,
        }
    }

    fn shown(&self, cx: &App) -> Vec<Item> {
        let q = self.query.read(cx).value();
        let mut all = items(self.kind, &P::new(&self.core, cx));
        all.retain(|i| matches_query(&i.label, &q));
        all
    }

    fn pick(&mut self, msg: Msg, cx: &mut Context<Self>) {
        self.open = false;
        self.core.update(cx, |c, cx| c.send(msg, cx));
        cx.notify();
    }

    fn set_open(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        if open {
            self.query.update(cx, |q, cx| q.set_value("", w, cx));
            // The current choice is highlighted, so Enter keeps it.
            self.highlight = self.shown(cx).iter().position(|i| i.current).unwrap_or(0);
            let query = self.query.clone();
            w.defer(cx, move |w, cx| query.update(cx, |q, cx| q.focus(w, cx)));
        }
        cx.notify();
    }

    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.shown(cx);
        let last = shown.len().saturating_sub(1);
        self.highlight = self.highlight.min(last);
        let cx: &Context<Self> = cx;
        let t = cx.theme();
        let danger: Hsla = pal(cx).danger.into();
        let foot = footer(self.kind, &P::new(&self.core, cx));
        let row = |n: usize, i: Item, cx: &Context<Self>| {
            let (msg, delete) = (i.msg, i.delete);
            div()
                .id(("item", n))
                .role(Role::MenuItem)
                .test_support()
                .aria_label(i.label.clone())
                .flex()
                .items_center()
                .gap_2()
                .h(px(28.))
                .px_1p5()
                .rounded(px(4.))
                .cursor_pointer()
                .when(n == self.highlight, |d| d.bg(t.primary.opacity(0.45)))
                .child(
                    div()
                        .w(px(16.))
                        .children(i.current.then(|| icon(icons::CHECK))),
                )
                .child(label(i.glyph, i.label))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted_foreground)
                        .child(i.note),
                )
                .child(div().flex_1())
                .children(delete.map(|(tip, msg)| {
                    tool("delete", icons::TRASH, tip)
                        .text_color(danger)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.pick(msg.clone(), cx);
                        }))
                }))
                .on_mouse_move(cx.listener(move |s, _, _, cx| {
                    if s.highlight != n {
                        s.highlight = n;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |s, _, _, cx| s.pick(msg.clone(), cx)))
        };
        let empty = shown.is_empty();
        let rows: Vec<_> = shown
            .into_iter()
            .enumerate()
            .map(|(n, i)| row(n, i, cx))
            .collect();
        let foot: Vec<_> = foot
            .into_iter()
            .enumerate()
            .map(|(n, f)| {
                let tip = f.tip;
                div()
                    .id(("foot", n))
                    .role(Role::MenuItem)
                    .test_support()
                    .aria_label(f.label)
                    .h(px(28.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .child(label(f.glyph, f.label))
                    .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                    .map(|d| {
                        if f.enabled {
                            d.cursor_pointer()
                                .hover(|s| s.bg(t.accent))
                                .on_click(cx.listener(move |s, _, _, cx| s.pick(f.msg.clone(), cx)))
                        } else {
                            d.text_color(t.muted_foreground).opacity(0.6)
                        }
                    })
            })
            .collect();
        div()
            .w(px(if self.kind == Kind::Windows {
                320.
            } else {
                280.
            }))
            .flex()
            .flex_col()
            .gap_1()
            // Before the text field gets them.
            .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "down" => s.highlight = (s.highlight + 1).min(last),
                    "up" => s.highlight = s.highlight.saturating_sub(1),
                    "escape" => s.open = false,
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(Input::new(&self.query))
            .child(
                div()
                    .id("list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .when(empty, |d| {
                        d.child(div().text_color(t.muted_foreground).child(match self.kind {
                            Kind::Workspaces => "No matching workspace",
                            Kind::Windows => "No matching windows",
                        }))
                    }),
            )
            .when(!foot.is_empty(), |d| {
                d.child(div().h(px(1.)).bg(t.border)).children(foot)
            })
            .into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = P::new(&self.core, cx);
        let m = p.m;
        let wins = m.ws.open_windows();
        let (id, glyph, text, tip, off) = match self.kind {
            Kind::Workspaces => (
                "workspaces",
                icons::LAYOUT,
                shorten(m.wss.current.label(), 24),
                "Workspace: a saved set of windows with their places. <none> closes every window",
                false,
            ),
            Kind::Windows => {
                let (glyph, text) = match m.ws.focused.filter(|&w| m.ws.is_open(w)) {
                    _ if wins.is_empty() => (icons::APP_WINDOW, "No windows".to_string()),
                    Some(w) => {
                        let (glyph, name) = title(m, w);
                        (glyph, format!("{} · {}", shorten(&name, 28), wins.len()))
                    }
                    None => (icons::APP_WINDOW, format!("Windows · {}", wins.len())),
                };
                (
                    "windows",
                    glyph,
                    text,
                    "Open windows: search and pick one to bring it to the front",
                    wins.is_empty(),
                )
            }
        };
        let button = p
            .button(id, glyph, &text)
            .dropdown_caret(true)
            .tooltip(tip)
            .disabled(off);
        let (this, toggled) = (cx.entity(), cx.entity());
        Popover::new((ElementId::from(id), "popover"))
            .open(self.open)
            .on_open_change(move |open, w, cx| {
                let open = *open;
                toggled.update(cx, |s, cx| s.set_open(open, w, cx));
            })
            .trigger(button)
            .content(move |_, _, cx| this.update(cx, |s, cx| s.list(cx)))
    }
}
