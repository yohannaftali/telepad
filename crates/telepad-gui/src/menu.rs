//! Right-click menus: a page describes them as a list of `Item`s, the window
//! shows one at a time where the mouse is.

use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use telepad_app::{Drafts, Msg};

use crate::core::Core;
use crate::theme::Ink;
use crate::ui::P;

type Run = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub enum Item {
    Do {
        glyph: &'static str,
        text: String,
        color: Option<Ink>,
        on: bool,
        run: Run,
    },
    /// A choice, marked when it is the current one.
    Check {
        text: String,
        checked: bool,
        run: Run,
    },
    Label(String),
    Sep,
    Sub {
        glyph: &'static str,
        text: String,
        items: Rc<Vec<Item>>,
    },
}

fn sends(p: &P<'_>, msg: Msg) -> Run {
    let core = p.core.clone();
    Rc::new(move |cx| core.update(cx, |c, cx| c.send(msg.clone(), cx)))
}

impl Item {
    pub fn new(p: &P<'_>, glyph: &'static str, text: impl Into<String>, msg: Msg) -> Self {
        Self::run(glyph, text, sends(p, msg))
    }

    pub fn run(glyph: &'static str, text: impl Into<String>, run: Run) -> Self {
        Item::Do {
            glyph,
            text: text.into(),
            color: None,
            on: true,
            run,
        }
    }

    pub fn check(p: &P<'_>, text: impl Into<String>, checked: bool, msg: Msg) -> Self {
        Item::Check {
            text: text.into(),
            checked,
            run: sends(p, msg),
        }
    }

    /// Puts `text` on the clipboard.
    pub fn copy(glyph: &'static str, name: &str, text: String) -> Self {
        Self::run(
            glyph,
            name,
            Rc::new(move |cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))),
        )
    }

    /// A choice that only changes the drafts.
    pub fn edit(p: &P<'_>, text: &str, checked: bool, f: impl Fn(&mut Drafts) + 'static) -> Self {
        let core = p.core.clone();
        Item::Check {
            text: text.to_string(),
            checked,
            run: Rc::new(move |cx| {
                core.update(cx, |c, cx| {
                    f(&mut c.state.drafts);
                    cx.notify();
                });
            }),
        }
    }

    pub fn color(mut self, c: Ink) -> Self {
        if let Item::Do { color, .. } = &mut self {
            *color = Some(c);
        }
        self
    }

    pub fn enabled(mut self, yes: bool) -> Self {
        if let Item::Do { on, .. } = &mut self {
            *on = yes;
        }
        self
    }

    pub fn sub(glyph: &'static str, text: impl Into<String>, items: Vec<Item>) -> Self {
        Item::Sub {
            glyph,
            text: text.into(),
            items: Rc::new(items),
        }
    }
}

/// An icon as the picture a menu's icon place takes: all texts of a menu
/// start at the same place.
fn picture(glyph: &str) -> Option<Icon> {
    crate::assets::glyph_path(glyph).map(|p| Icon::empty().path(p))
}

/// `items` as a gpui-kit menu.
pub fn fill(
    items: &[Item],
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    items.iter().fold(menu, |menu, item| match item.clone() {
        Item::Label(text) => menu.label(text),
        Item::Sep => menu.separator(),
        Item::Do {
            glyph,
            text,
            color,
            on,
            run,
        } => {
            let shown = text.clone();
            let color = color.filter(|_| on);
            let item = PopupMenuItem::element(move |_, _| {
                let d = div().child(shown.clone());
                match color {
                    Some(c) => d.text_color(c),
                    None => d,
                }
            })
            .accessibility_label(text)
            .disabled(!on)
            .on_click(move |_, _, cx| run(cx));
            menu.item(match (picture(glyph), color) {
                (Some(i), Some(c)) => item.icon(i.text_color(c)),
                (Some(i), None) => item.icon(i),
                (None, _) => item,
            })
        }
        Item::Check { text, checked, run } => menu.item(
            PopupMenuItem::new(text)
                .checked(checked)
                .on_click(move |_, _, cx| run(cx)),
        ),
        Item::Sub { glyph, text, items } => {
            menu.submenu_with_icon(picture(glyph), text, window, cx, move |menu, w, cx| {
                fill(&items, menu, w, cx)
            })
        }
    })
}

/// The menu on screen: the window draws it.
pub struct Open {
    pub menu: Entity<PopupMenu>,
    pub at: Point<Pixels>,
    _closed: Subscription,
}

/// Show `items` where the mouse is. A menu already open goes.
pub fn open(
    core: &Entity<Core>,
    items: &[Item],
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if items.is_empty() {
        return;
    }
    // gpui-kit takes no clicks below 450 px of a menu unless it may be taller.
    let tall = window.viewport_size().height - px(24.);
    let menu = PopupMenu::build(window, cx, |menu, w, cx| {
        fill(items, menu.max_h(tall), w, cx)
    });
    menu.focus_handle(cx).focus(window, cx);
    core.update(cx, |c, cx| {
        let _closed = cx.subscribe(&menu, |c: &mut Core, _, _: &DismissEvent, cx| {
            c.menu = None;
            cx.notify();
        });
        c.menu = Some(Open { menu, at, _closed });
        cx.notify();
    });
}
