//! What every page builds with: the page context `P`, text fields bound to a
//! draft, buttons by risk, dialogs. A page is a plain function of the model
//! that returns an element and sends `Msg`s.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Sizable, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::{Drafts, Model, Msg};

use crate::core::Core;
use crate::icons::{self, icon, label};
use crate::menu::{self, Item};
use crate::theme::{HOVER, Ink, pal};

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

    /// The same outside a click (Enter in a field).
    pub fn sends(&self, msg: Msg) -> Rc<dyn Fn(&mut App)> {
        let core = self.core.clone();
        Rc::new(move |cx| core.update(cx, |c, cx| c.send(msg.clone(), cx)))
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
            .text_color(pal(self.cx).link)
            .hover(|s| s.underline())
            .child(text)
    }

    /// The ☰ of a row: opens `items` under the mouse.
    pub fn menu_button(
        &self,
        id: impl Into<ElementId>,
        tip: &'static str,
        items: impl Fn(&P<'_>) -> Vec<Item> + 'static,
    ) -> impl Part {
        let core = self.core.clone();
        tool(id, icons::MENU, tip).on_click(move |e, w, cx| {
            cx.stop_propagation();
            let items = items(&P::new(&core, cx));
            menu::open(&core, &items, e.position(), w, cx);
        })
    }

    pub fn color(&self, c: Ink, text: impl Into<SharedString>) -> Div {
        div().text_color(c).child(text.into())
    }

    pub fn warning(&self, text: impl Into<SharedString>) -> Div {
        self.color(pal(self.cx).warning, text)
    }

    pub fn mono(&self, text: impl Into<SharedString>) -> Div {
        div()
            .font_family(self.cx.theme().mono_font_family.clone())
            .child(text.into())
    }

    pub fn weak(&self) -> Hsla {
        self.cx.theme().muted_foreground
    }

    /// Secondary text.
    pub fn note(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(self.weak()).child(text.into())
    }

    pub fn danger(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(pal(self.cx).danger).child(text.into())
    }

    /// A text field that shows `value` and writes what is typed with `set`.
    pub fn field(
        &self,
        id: impl Into<ElementId>,
        value: &str,
        set: impl Fn(&mut Drafts, String) + 'static,
    ) -> Field {
        let core = self.core.clone();
        self.field_of(
            id,
            value,
            Rc::new(move |text, cx| {
                core.update(cx, |c, cx| {
                    set(&mut c.state.drafts, text);
                    cx.notify();
                });
            }),
        )
    }

    /// A text field over a text that is not a draft.
    pub fn field_of(&self, id: impl Into<ElementId>, value: &str, set: Set) -> Field {
        Field {
            id: id.into(),
            value: value.to_string(),
            placeholder: "".into(),
            focus: false,
            all: false,
            masked: false,
            small: false,
            rows: 1,
            mono: false,
            locked: false,
            commit: false,
            lazy: false,
            set,
            enter: None,
        }
    }

    /// One tab; the page adds what a click does.
    pub fn tab<N: Into<SharedString>>(
        &self,
        glyph: &'static str,
        name: N,
        on: bool,
    ) -> impl Part + use<N> {
        let name: SharedString = name.into();
        let (t, c) = (self.cx.theme(), pal(self.cx));
        let (on_bg, on_fg) = (t.primary, t.primary_foreground);
        label(glyph, name.clone())
            .id(name.clone())
            .role(Role::Tab)
            .aria_label(name)
            .h(px(28.))
            .px_3()
            .rounded_t(px(6.))
            .cursor_pointer()
            .map(|d| {
                if on {
                    d.bg(on_bg)
                        .text_color(on_fg)
                        .font_weight(FontWeight::SEMIBOLD)
                } else {
                    d.bg(c.tab)
                        .text_color(c.tab_text)
                        .hover(|s| s.opacity(0.85))
                }
            })
            .test_support()
    }

    /// Tabs: icon, name, shown, what a click sends.
    pub fn tabs(
        &self,
        tabs: impl IntoIterator<Item = (&'static str, &'static str, bool, Msg)>,
    ) -> Div {
        wrap().gap_1().children(
            tabs.into_iter()
                .map(|(glyph, name, on, msg)| self.tab(glyph, name, on).on_click(self.send(msg))),
        )
    }

    /// A button that shows the current choice and opens the others.
    pub fn choice(&self, id: impl Into<ElementId>, shown: &str, items: Vec<Item>) -> Button {
        let core = self.core.clone();
        Button::new(id)
            .outline()
            .label(shown.to_string())
            .dropdown_caret(true)
            .on_click(move |e, w, cx| menu::open(&core, &items, e.position(), w, cx))
    }

    /// A button in its risk colour.
    pub fn act(
        &self,
        id: impl Into<ElementId>,
        act: Act,
        glyph: &'static str,
        text: &str,
    ) -> Button {
        // The theme gives these four their colours (`Act::colors`).
        let b = Button::new(id);
        match act {
            Act::Danger => b.danger(),
            Act::Edit => b.warning(),
            Act::Add => b.success(),
            Act::Caution => b.info(),
        }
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

/// The frame around a panel, a field or a window: rounded, with the theme's
/// border.
pub trait Framed: Styled + Sized {
    fn framed(self, radius: f32, t: &Theme) -> Self {
        self.rounded(px(radius)).border_1().border_color(t.border)
    }
}

impl<T: Styled> Framed for T {}

/// A long page as `count` lines of any height, of which only those on screen
/// are built (#296). `sig` is what the lines' heights depend on: they are
/// measured again only when it changes, because measuring asks for another
/// frame and doing it every time would never stop.
pub fn lines(
    key: &'static str,
    sig: impl Hash,
    count: usize,
    core: &Entity<Core>,
    window: &mut Window,
    cx: &mut App,
    draw: impl Fn(&P<'_>, usize) -> AnyElement + 'static,
) -> Stateful<Div> {
    let state = window.use_keyed_state(key, cx, |_, _| {
        (ListState::new(0, ListAlignment::Top, px(800.)), 0u64)
    });
    let sig = {
        let mut h = DefaultHasher::new();
        (count, sig).hash(&mut h);
        h.finish()
    };
    let state = state.update(cx, |(list, seen), _| {
        if *seen != sig {
            *seen = sig;
            if list.item_count() == count {
                list.remeasure_items(0..count);
            } else {
                list.splice(0..list.item_count(), count);
            }
        }
        list.clone()
    });
    let core = core.clone();
    let items = list(state.clone(), move |n, _, cx| draw(&P::new(&core, cx), n));
    div()
        .id(key)
        .size_full()
        .child(items.size_full())
        .vertical_scrollbar(&state)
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
    Edit,
    Add,
    Caution,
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
    all: bool,
    masked: bool,
    small: bool,
    mono: bool,
    locked: bool,
    /// More than one: a text of several lines.
    rows: usize,
    /// Leaving the field counts as Enter.
    commit: bool,
    /// Written on Enter or when left, not while typing.
    lazy: bool,
    set: Set,
    enter: Option<Enter>,
}

impl Field {
    /// For numbers: what is typed counts on Enter or when the field is left;
    /// what the draft makes of it shows then.
    pub fn lazy(mut self) -> Self {
        self.lazy = true;
        self
    }

    /// Shown, selected and copied, but not changed.
    pub fn read_only(mut self, yes: bool) -> Self {
        self.locked = yes;
        self
    }

    /// Monospace text.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// Several lines high, for text of several lines.
    pub fn rows(mut self, n: usize) -> Self {
        self.rows = n;
        self
    }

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

    /// A password: dots instead of letters.
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Takes the keyboard when it appears.
    pub fn focused(mut self) -> Self {
        self.focus = true;
        self
    }

    /// Takes the keyboard with its whole text selected.
    pub fn selected(mut self) -> Self {
        self.focus = true;
        self.all = true;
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
    lazy: bool,
    enter: Option<Enter>,
    _sub: Subscription,
}

struct AreaState {
    input: Entity<TextareaState>,
    last: String,
    set: Set,
    _sub: Subscription,
}

impl Field {
    fn area(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let (value, hint, set, focus) = (self.value, self.placeholder, self.set, self.focus);
        let st = window.use_keyed_state(self.id.clone(), cx, |w, cx: &mut Context<AreaState>| {
            let text = value.clone();
            let input = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .placeholder(hint)
                    .default_value(text)
            });
            if focus {
                input.update(cx, |i, cx| i.focus(w, cx));
            }
            let _sub = cx.subscribe(&input, |s: &mut AreaState, input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    if text != s.last {
                        s.last = text.clone();
                        let set = s.set.clone();
                        cx.defer(move |cx| set(text, cx));
                    }
                }
            });
            AreaState {
                input,
                last: value.clone(),
                set: set.clone(),
                _sub,
            }
        });
        let changed = st.update(cx, |s, _| {
            s.set = set;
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
        let area = Textarea::new(&input).readonly(self.locked);
        let area = area.h(px(20. * self.rows as f32 + 16.));
        let mono = cx.theme().mono_font_family.clone();
        div()
            .when(self.mono, |d| d.font_family(mono))
            .child(area)
            .into_any_element()
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.rows > 1 {
            return self.area(window, cx);
        }
        let (value, hint, focus, masked) = (self.value, self.placeholder, self.focus, self.masked);
        let (set, enter, commit) = (self.set, self.enter, self.commit);
        let (lazy, all) = (self.lazy, self.all);
        let st = window.use_keyed_state(self.id.clone(), cx, |w, cx: &mut Context<FieldState>| {
            let text = value.clone();
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .masked(masked)
                    .default_value(text)
            });
            if focus {
                input.update(cx, |i, cx| {
                    i.focus(w, cx);
                    if all {
                        i.select_all(w, cx);
                    }
                });
            }
            let sub = cx.subscribe(&input, |s: &mut FieldState, input, e: &InputEvent, cx| {
                match e {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        // Also comes after `set_value`: nothing was typed then.
                        if text != s.last && !s.lazy {
                            s.last = text.clone();
                            let set = s.set.clone();
                            // After this update: `set` redraws the pages.
                            cx.defer(move |cx| set(text, cx));
                        }
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        let left = matches!(e, InputEvent::Blur);
                        let text = input.read(cx).value().to_string();
                        if s.lazy && text != s.last {
                            s.last = text.clone();
                            let set = s.set.clone();
                            cx.defer(move |cx| set(text, cx));
                        }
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
                lazy,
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
        let mono = self.mono.then(|| cx.theme().mono_font_family.clone());
        Input::new(&input)
            .id(self.id)
            .disabled(self.locked)
            .when_some(mono, |i, f| i.font_family(f))
            // In a table's filter row the box around it draws the frame.
            .when(small, |i| i.small().appearance(false))
            .into_any_element()
    }
}

/// A heading with a line under it.
pub fn section(p: &P<'_>, glyph: &'static str, title: &str) -> Div {
    label(glyph, title.to_string())
        .flex_none()
        .mt_3()
        .pb_1()
        .text_size(px(17.))
        .border_b_1()
        .border_color(p.cx.theme().border)
}

/// Names on the left, what is known on the right.
pub fn facts(rows: Vec<(SharedString, AnyElement)>) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .children(rows.into_iter().map(|(name, value)| {
            div()
                .flex()
                .items_start()
                .gap_4()
                .child(
                    div()
                        .w(px(190.))
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(value))
        }))
}

/// Buttons and texts that wrap onto more lines.
pub fn wrap() -> Div {
    div().flex().flex_none().flex_wrap().items_center().gap_2()
}

type Head = Rc<dyn Fn(bool) -> AnyElement>;

/// A part that opens and closes with a click on its head.
#[derive(IntoElement)]
pub struct Fold {
    id: ElementId,
    open: bool,
    head: Head,
    /// Beside the head: not part of the click.
    beside: Vec<AnyElement>,
    body: Vec<AnyElement>,
}

impl Fold {
    /// `head` gets whether it is open; `open`: at first.
    pub fn new(
        id: impl Into<ElementId>,
        open: bool,
        head: impl Fn(bool) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open,
            head: Rc::new(head),
            beside: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn beside(mut self, e: impl IntoElement) -> Self {
        self.beside.push(e.into_any_element());
        self
    }
}

impl ParentElement for Fold {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Fold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let first = self.open;
        let st = window.use_keyed_state(self.id.clone(), cx, |_, _| first);
        let open = *st.read(cx);
        let head = (self.head)(open);
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .child(
                wrap()
                    .child(
                        div()
                            .id("head")
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .child(icon(if open {
                                icons::CARET_DOWN
                            } else {
                                icons::CARET_RIGHT
                            }))
                            .child(head)
                            .on_click(move |_, _, cx| {
                                st.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                });
                            }),
                    )
                    .children(self.beside),
            )
            .when(open, |d| {
                d.child(div().flex().flex_col().gap_1().pl_4().children(self.body))
            })
    }
}

/// Text that is copied with a click handler.
pub fn copies(text: String) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
}

/// A small icon button without a frame (title bars, rows).
pub fn tool(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: impl Into<SharedString>,
) -> impl Part {
    let tip = tip.into();
    let shown = tip.clone();
    quiet_tool(id, glyph, tip).tooltip(move |w, cx| Tooltip::new(shown.clone()).build(w, cx))
}

/// `tool` without a tooltip: `name` is only for screen readers.
pub fn quiet_tool(
    id: impl Into<ElementId>,
    glyph: &'static str,
    name: impl Into<SharedString>,
) -> impl Part {
    div()
        .id(id)
        .role(Role::Button)
        .test_support()
        .aria_label(name)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(HOVER))
        // A press on it is not the start of dragging what lies below.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph).text_size(px(14.)))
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
        Self::closing(p, id, glyph, title, p.sends(close))
    }

    /// A dialog closed by `close`.
    pub fn closing(
        _: &P<'_>,
        id: &'static str,
        glyph: &'static str,
        title: impl Into<SharedString>,
        close: Rc<dyn Fn(&mut App)>,
    ) -> Self {
        Self {
            id: id.into(),
            glyph,
            title: title.into(),
            width: px(440.),
            close,
            body: Vec::new(),
        }
    }

    /// A dialog that only the drafts know: closing changes them.
    pub fn with(
        p: &P<'_>,
        id: &'static str,
        glyph: &'static str,
        title: impl Into<SharedString>,
        close: impl Fn(&mut Drafts) + 'static,
    ) -> Self {
        let core = p.core.clone();
        let close = Rc::new(move |cx: &mut App| {
            core.update(cx, |c, cx| {
                close(&mut c.state.drafts);
                cx.notify();
            });
        });
        Self::closing(p, id, glyph, title, close)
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
            .bg(pal(cx).title)
            .text_color(pal(cx).title_text)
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
                .bg(pal(cx).scrim)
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
                        .framed(8., t)
                        .overflow_hidden()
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

/// A line between two parts of a window, dragged to change the size of the
/// part after it (below or to the right), or with `before` of the one before.
#[derive(IntoElement)]
pub struct Edge {
    id: ElementId,
    /// Dragged up and down; else sideways.
    rows: bool,
    before: bool,
    size: f32,
    range: Range<f32>,
    set: Rc<dyn Fn(f32, &mut App)>,
}

impl Edge {
    pub fn new(
        id: impl Into<ElementId>,
        rows: bool,
        size: f32,
        range: Range<f32>,
        set: impl Fn(f32, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            rows,
            before: false,
            size,
            range,
            set: Rc::new(set),
        }
    }

    /// The part before the line changes its size.
    pub fn before(mut self) -> Self {
        self.before = true;
        self
    }
}

impl RenderOnce for Edge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Where the drag began: mouse, size.
        let st = window.use_keyed_state(self.id.clone(), cx, |_, _| None::<(Pixels, f32)>);
        let (down, rows, size) = (st.clone(), self.rows, self.size);
        let along = move |p: Point<Pixels>| if rows { p.y } else { p.x };
        let on = st.read(cx).is_some();
        let line = cx.theme().ring;
        let (set, range, sign) = (self.set, self.range, if self.before { 1.0 } else { -1.0 });
        div()
            .id(self.id)
            .flex_none()
            .map(|d| {
                if rows {
                    d.h(px(5.)).w_full().cursor(CursorStyle::ResizeRow)
                } else {
                    d.w(px(5.)).h_full().cursor(CursorStyle::ResizeColumn)
                }
            })
            .when(on, |d| d.bg(line))
            .hover(|s| s.bg(line))
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                down.update(cx, |s, cx| {
                    *s = Some((along(e.position), size));
                    cx.notify();
                });
            })
            .child(canvas(
                |_, _, _| {},
                move |_, _, w, _| {
                    if !on {
                        return;
                    }
                    let (moving, up) = (st.clone(), st);
                    w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some((from, base)) = *moving.read(cx)
                        {
                            let by: f32 = (along(e.position) - from).into();
                            set((base + sign * by).clamp(range.start, range.end), cx);
                        }
                    });
                    w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            up.update(cx, |s, cx| {
                                *s = None;
                                cx.notify();
                            });
                        }
                    });
                },
            ))
    }
}
