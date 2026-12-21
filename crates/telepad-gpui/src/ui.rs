//! What every page builds with: the page context `P`, text fields bound to a
//! draft, buttons by risk, dialogs. A page is a plain function of the model
//! that returns an element and sends `Msg`s, as in the egui window.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::{Drafts, Model, Msg};

use crate::core::Core;
use crate::icons::{self, icon, label};
use crate::theme::pal;

/// What a page reads while it is drawn, and how it answers.
#[derive(Clone, Copy)]
pub struct P<'a> {
    pub core: &'a Entity<Core>,
    pub m: &'a Model,
    pub d: &'a Drafts,
    pub cx: &'a App,
}

impl<'a> P<'a> {
    pub fn new(core: &'a Entity<Core>, cx: &'a App) -> Self {
        let s = &core.read(cx).state;
        Self {
            core,
            m: &s.model,
            d: &s.drafts,
            cx,
        }
    }

    /// A click handler that sends `msg`.
    pub fn send(&self, msg: Msg) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let core = self.core.clone();
        move |_, _, cx| core.update(cx, |c, cx| c.send(msg.clone(), cx))
    }

    /// A handler that changes the drafts (a checkbox, a choice).
    pub fn edit<E: ?Sized + 'static>(
        &self,
        f: impl Fn(&mut Drafts, &E) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let core = self.core.clone();
        move |e, _, cx| {
            core.update(cx, |c, cx| {
                f(&mut c.state.drafts, e);
                cx.notify();
            });
        }
    }

    /// Text that is clicked like a link.
    pub fn link(&self, id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl Part {
        let text = text.into();
        div()
            .id(id)
            .role(Role::Link)
            .test_support()
            .aria_label(text.clone())
            .cursor_pointer()
            .text_color(rgb(pal(self.cx).blue))
            .hover(|s| s.underline())
            .child(text)
    }

    pub fn weak(&self) -> Hsla {
        self.cx.theme().muted_foreground
    }

    /// Secondary text.
    pub fn note(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(self.weak()).child(text.into())
    }

    pub fn red(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(rgb(pal(self.cx).red)).child(text.into())
    }

    /// A text field that shows `value` and writes what is typed with `set`.
    pub fn field(
        &self,
        id: impl Into<ElementId>,
        value: &str,
        set: impl Fn(&mut Drafts, String) + 'static,
    ) -> Field {
        let core = self.core.clone();
        Field {
            id: id.into(),
            value: value.to_string(),
            placeholder: "".into(),
            focus: false,
            masked: false,
            small: false,
            commit: false,
            set: Rc::new(move |text, cx| {
                core.update(cx, |c, cx| {
                    set(&mut c.state.drafts, text);
                    cx.notify();
                });
            }),
            enter: None,
        }
    }

    /// A button in its risk colour.
    pub fn act(
        &self,
        id: impl Into<ElementId>,
        act: Act,
        glyph: &'static str,
        text: &str,
    ) -> Button {
        let [fill, hover, press, fg] = act.colors(self.cx.theme().is_dark());
        let h = |c: u32| -> Hsla { rgb(c).into() };
        Button::new(id)
            .custom(
                ButtonCustomVariant::new(self.cx)
                    .color(h(fill))
                    .hover(h(hover))
                    .active(h(press))
                    .foreground(h(fg)),
            )
            .accessibility_label(text.to_string())
            .child(label(glyph, text.to_string()))
    }

    /// An ordinary button with an icon.
    pub fn button(&self, id: impl Into<ElementId>, glyph: &'static str, text: &str) -> Button {
        Button::new(id)
            .outline()
            .accessibility_label(text.to_string())
            .child(label(glyph, text.to_string()))
    }
}

/// An element that takes styles, children and clicks. Test builds wrap what
/// has a name for the tests, so functions return this and not `Stateful<Div>`.
pub trait Part:
    StatefulInteractiveElement + InteractiveElement + ParentElement + Styled + IntoElement
{
}

impl<T> Part for T where
    T: StatefulInteractiveElement + InteractiveElement + ParentElement + Styled + IntoElement
{
}

/// Buttons by risk (#76): deletes, edits, adds, things to be careful with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Danger,
    #[expect(dead_code, reason = "the pages with edit buttons follow (#280)")]
    Edit,
    Add,
}

impl Act {
    /// Rest, hover, pressed, text: as in the egui window.
    fn colors(self, dark: bool) -> [u32; 4] {
        match (self, dark) {
            (Act::Danger, true) => [0x8f1d1d, 0xa82424, 0x731616, 0xffe4e4],
            (Act::Danger, false) => [0xdc2626, 0xc81e1e, 0xb21a1a, 0xffffff],
            (Act::Edit, true) => [0xca8a04, 0xdb9a10, 0xa87203, 0x1a1000],
            (Act::Edit, false) => [0xfacc15, 0xf0bf0a, 0xd9ab06, 0x422006],
            (Act::Add, true) => [0x166534, 0x1b7a3f, 0x11522a, 0xe6ffee],
            (Act::Add, false) => [0x15803d, 0x13703a, 0x0f5e30, 0xffffff],
        }
    }
}

type Set = Rc<dyn Fn(String, &mut App)>;
type Enter = Rc<dyn Fn(&mut App)>;

/// A text field over a draft: the draft is the truth. Typing writes it; a
/// draft changed elsewhere (cleared, filled) shows in the field.
#[derive(IntoElement)]
pub struct Field {
    id: ElementId,
    value: String,
    placeholder: SharedString,
    focus: bool,
    masked: bool,
    small: bool,
    /// Leaving the field counts as Enter.
    commit: bool,
    set: Set,
    enter: Option<Enter>,
}

impl Field {
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Enter pressed, or the field left.
    pub fn on_commit(mut self, f: impl Fn(&mut App) + 'static) -> Self {
        self.commit = true;
        self.on_enter(f)
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Takes the keyboard when it appears.
    pub fn focused(mut self) -> Self {
        self.focus = true;
        self
    }

    /// Enter pressed in the field.
    pub fn on_enter(mut self, f: impl Fn(&mut App) + 'static) -> Self {
        self.enter = Some(Rc::new(f));
        self
    }
}

struct FieldState {
    input: Entity<InputState>,
    /// The draft's text as last seen or written.
    last: String,
    set: Set,
    commit: bool,
    enter: Option<Enter>,
    _sub: Subscription,
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (value, hint, focus, masked) = (self.value, self.placeholder, self.focus, self.masked);
        let (set, enter, commit) = (self.set, self.enter, self.commit);
        let st = window.use_keyed_state(self.id.clone(), cx, |w, cx: &mut Context<FieldState>| {
            let text = value.clone();
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .masked(masked)
                    .default_value(text)
            });
            if focus {
                input.update(cx, |i, cx| i.focus(w, cx));
            }
            let sub = cx.subscribe(&input, |s: &mut FieldState, input, e: &InputEvent, cx| {
                match e {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        // Also comes after `set_value`: nothing was typed then.
                        if text != s.last {
                            s.last = text.clone();
                            let set = s.set.clone();
                            // After this update: `set` redraws the pages.
                            cx.defer(move |cx| set(text, cx));
                        }
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        let left = matches!(e, InputEvent::Blur);
                        if (!left || s.commit)
                            && let Some(f) = s.enter.clone()
                        {
                            cx.defer(move |cx| f(cx));
                        }
                    }
                    _ => {}
                }
            });
            FieldState {
                input,
                last: value.clone(),
                set: set.clone(),
                enter: enter.clone(),
                commit,
                _sub: sub,
            }
        });
        let changed = st.update(cx, |s, _| {
            s.set = set;
            s.enter = enter;
            let changed = s.last != value;
            if changed {
                s.last = value.clone();
            }
            changed
        });
        let input = st.read(cx).input.clone();
        if changed {
            input.update(cx, |i, cx| i.set_value(value, window, cx));
        }
        let small = self.small;
        Input::new(&input)
            .id(self.id)
            // In a table's filter row the box around it draws the frame.
            .when(small, |i| i.small().appearance(false))
    }
}

/// A small icon button without a frame (title bars, rows).
pub fn tool(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: impl Into<SharedString>,
) -> impl Part {
    let tip = tip.into();
    let shown = tip.clone();
    div()
        .id(id)
        .role(Role::Button)
        .test_support()
        .aria_label(tip)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgba(0x80a0d050)))
        // A press on it is not the start of dragging what lies below.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph).text_size(px(14.)))
        .tooltip(move |w, cx| Tooltip::new(shown.clone()).build(w, cx))
}

/// A dialog over the whole window: centred, dragged by its title. Escape and
/// the x answer with `close`.
#[derive(IntoElement)]
pub struct Dialog {
    id: SharedString,
    glyph: &'static str,
    title: SharedString,
    width: Pixels,
    close: Rc<dyn Fn(&mut App)>,
    body: Vec<AnyElement>,
}

impl Dialog {
    pub fn new(
        p: &P<'_>,
        id: &'static str,
        glyph: &'static str,
        title: impl Into<SharedString>,
        close: Msg,
    ) -> Self {
        let core = p.core.clone();
        Self {
            id: id.into(),
            glyph,
            title: title.into(),
            width: px(440.),
            close: Rc::new(move |cx| core.update(cx, |c, cx| c.send(close.clone(), cx))),
            body: Vec::new(),
        }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = px(w);
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

struct DialogState {
    /// Moved away from the centre.
    offset: Point<Pixels>,
    /// Where the title was pressed, and the offset then.
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    focus: FocusHandle,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let st = window.use_keyed_state(self.id.clone(), cx, |w, cx| {
            let focus = cx.focus_handle();
            // Escape works at once; a field that wants the keyboard takes it.
            focus.focus(w, cx);
            DialogState {
                offset: Point::default(),
                drag: None,
                focus,
            }
        });
        let (offset, dragging, focus) = {
            let s = st.read(cx);
            (s.offset, s.drag.is_some(), s.focus.clone())
        };
        let t = cx.theme();
        let (esc, x) = (self.close.clone(), self.close);
        let (down, moved, up) = (st.clone(), st.clone(), st);
        let title = div()
            .id("title")
            .flex()
            .items_center()
            .justify_between()
            .h(px(32.))
            .px_2()
            .bg(rgb(0x223d75))
            .text_color(gpui_kit::white())
            .cursor_move()
            .child(label(self.glyph, self.title.clone()).font_weight(FontWeight::SEMIBOLD))
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                down.update(cx, |s, cx| {
                    s.drag = Some((e.position, s.offset));
                    cx.notify();
                });
            })
            .child(tool("close", icons::X, "Close").on_click(move |_, _, cx| x(cx)));
        deferred(
            div()
                .id(self.id)
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000060))
                .occlude()
                .track_focus(&focus)
                .on_key_down(move |e, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        esc(cx);
                    }
                })
                .when(dragging, |d| {
                    d.on_mouse_move(move |e, _, cx| {
                        moved.update(cx, |s, cx| {
                            if let Some((from, base)) = s.drag {
                                s.offset = base + (e.position - from);
                                cx.notify();
                            }
                        });
                    })
                    .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                        up.update(cx, |s, cx| {
                            s.drag = None;
                            cx.notify();
                        });
                    })
                })
                .child(
                    div()
                        .relative()
                        .left(offset.x)
                        .top(offset.y)
                        .w(self.width)
                        .max_h(relative(0.9))
                        .flex()
                        .flex_col()
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(t.border)
                        .bg(t.background)
                        .shadow_lg()
                        .child(title)
                        .child(
                            div()
                                .id("body")
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_3()
                                .overflow_y_scroll()
                                .children(self.body),
                        ),
                ),
        )
        .with_priority(10)
    }
}
