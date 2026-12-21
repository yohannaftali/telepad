//! File windows (#62): two panes with tabs, folders and files as details or
//! icons, keys (#250), dragging between panes and from outside (#254), the
//! preview pane. One [`Fm`] per file window; the panel below the panes is in
//! `files_panel.rs`, the dialogs in `files_dialogs.rs`.
//!
//! The model and the drafts hold everything Telepad knows; an `Fm` keeps what
//! only the window knows: focus, prepared lists, pictures, sizes of its parts.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::component::{VirtualListScrollHandle, v_virtual_list};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::editor::EdMsg;
use telepad_app::files::{
    ExtractTo, FileDraft, FileSession, FmMsg, Mode, Move, OpKind, PARENT, PvState, Side, SortCol,
    Status, THUMBS_MAX, archive_blocked, crumbs, join, op_blocked, other, place_key,
    relocate_blocked, thumbs_blocked, thumbs_on,
};
use telepad_app::grid::Dir;
use telepad_app::workspace::Win;
use telepad_app::{Model, Msg};
use telepad_core::db::human_size;
use telepad_core::files::compare::{self, Diff};
use telepad_core::files::preview::Shown;
use telepad_core::files::transfer::Options as TransferOptions;
use telepad_core::files::view::{self, GroupBy, Look, Mode as ViewMode};
use telepad_core::files::{Entry, Kind as EntryKind, archive, local_parent, time_text};

use crate::core::Core;
use crate::file_list::{self, BaseKey, List, UP, head};
use crate::icons::{self, icon, label};
use crate::menu::{self, Item};
use crate::table::{Col, Controlled, Kind, Table};
use crate::theme::pal;
use crate::ui::{Act, P, tool, wrap};

const ROW_H: f32 = 25.0;
const SIDES: [Side; 2] = [Side::Local, Side::Remote];

type Marks = BTreeMap<String, Diff>;

pub fn fm(m: FmMsg) -> Msg {
    Msg::Files(m)
}

fn at(side: Side) -> usize {
    usize::from(side == Side::Remote)
}

pub fn session(m: &Model, id: u64) -> Option<&FileSession> {
    m.files.iter().find(|s| s.id == id && !s.background)
}

pub fn where_text(s: &FileSession, side: Side) -> String {
    match side {
        Side::Remote if !s.host.is_local() => s.host.alias.clone(),
        _ => "this computer".into(),
    }
}

/// Full path of an item of the folder shown.
fn folder_path(s: &FileSession, side: Side, name: &str) -> String {
    join(s.local_side(side), &s.pane(side).path, name)
}

/// Every open file window. Kept outside the inner windows, so one that is
/// minimized keeps its lists and pictures.
#[derive(Default)]
pub struct Fms(pub HashMap<u64, Entity<Fm>>);

impl Global for Fms {}

pub fn page(p: &P<'_>, id: u64) -> AnyElement {
    Host {
        core: p.core.clone(),
        id,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Host {
    core: Entity<Core>,
    id: u64,
}

impl RenderOnce for Host {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let known = cx.default_global::<Fms>().0.get(&self.id).cloned();
        let view = known.unwrap_or_else(|| {
            let v = cx.new(|cx| Fm::new(self.core, self.id, window, cx));
            cx.default_global::<Fms>().0.insert(self.id, v.clone());
            v
        });
        div().size_full().child(view)
    }
}

/// Files dragged from a pane: the row grabbed; the whole selection goes when
/// that row is part of it.
struct Dragged {
    window: u64,
    from: Side,
    name: String,
    hint: SharedString,
}

struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(4.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .child(self.0.clone())
    }
}

/// A part of the window whose size is dragged.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Panel,
    Preview,
}

/// Which two lists a comparison was made of.
type MarksKey = [(u64, String, usize); 2];

pub struct Fm {
    core: Entity<Core>,
    me: WeakEntity<Fm>,
    pub id: u64,
    window: AnyWindowHandle,
    focus: FocusHandle,
    /// The file lists: keys act on the one that has the focus.
    lists: [FocusHandle; 2],
    path: [Entity<InputState>; 2],
    filter: [Entity<InputState>; 2],
    pub search: Entity<InputState>,
    prepared: [Option<Rc<List>>; 2],
    marks: Option<(MarksKey, Rc<Marks>)>,
    marks_no: u64,
    /// Width and height of the lists as last drawn.
    room: [(f32, f32); 2],
    icons: [VirtualListScrollHandle; 2],
    panel_h: f32,
    preview_w: f32,
    drag: Option<(Edge, Pixels, f32)>,
    /// The right button is down: where it was pressed.
    right: Option<(Side, String)>,
    pictures: HashMap<(Side, String), (usize, Arc<RenderImage>)>,
    /// The preview's picture or text, of the read with this number.
    image: Option<(u64, Arc<RenderImage>)>,
    text: Option<(u64, Entity<EditorState>)>,
    /// Ctrl + wheel between two icon sizes.
    zoom: f32,
    was_front: bool,
    had_dialog: bool,
    waiting: bool,
    _subs: Vec<Subscription>,
}

/// A dialog of this window has the keyboard.
fn asks(s: &FileSession, d: &FileDraft) -> bool {
    d.fav_form.is_some()
        || s.dialog.is_some()
        || s.ask.is_some()
        || s.sync.is_some()
        || d.show_opts
        || s.preview.as_ref().is_some_and(|p| p.quick)
}

impl Fm {
    fn new(core: Entity<Core>, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |hint: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        };
        let path = [field("Folder", cx), field("Folder", cx)];
        let filter = [field("Filter", cx), field("Filter", cx)];
        let search = field("name, *.log, size:>10mb, dm:7d, content:\"text\"", cx);
        let me = cx.weak_entity();
        let mut subs = vec![
            cx.intercept_keystrokes({
                let me = me.clone();
                move |e, window, cx| {
                    let taken = me.update(cx, |f, cx| f.key(&e.keystroke, window, cx));
                    if taken.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                }
            }),
            cx.observe_in(&core, window, |f, _, window, cx| {
                f.sync(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&search, window, |f, input, e, _, cx| match e {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    f.search_typed(text, cx);
                }
                InputEvent::PressEnter { .. } => f.send(FmMsg::SearchRun(f.id), cx),
                _ => {}
            }),
        ];
        for side in SIDES {
            let i = at(side);
            subs.push(
                cx.subscribe_in(&path[i], window, move |f, input, e, window, cx| {
                    let text = input.read(cx).value().to_string();
                    match e {
                        InputEvent::PressEnter { .. } => {
                            f.end_path(side, cx);
                            let id = f.id;
                            f.send(
                                FmMsg::Navigate {
                                    id,
                                    side,
                                    path: text,
                                },
                                cx,
                            );
                            f.focus_list(side, window, cx);
                        }
                        InputEvent::Blur => f.end_path(side, cx),
                        _ => {}
                    }
                }),
            );
            subs.push(cx.subscribe_in(
                &filter[i],
                window,
                move |f, input, e, window, cx| match e {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        f.draft(cx, |d| match side {
                            Side::Local => d.local_filter = text,
                            Side::Remote => d.remote_filter = text,
                        });
                    }
                    InputEvent::Focus => f.draft(cx, |d| d.active = Some(side)),
                    // On to the rows found.
                    InputEvent::PressEnter { .. } => f.focus_list(side, window, cx),
                    _ => {}
                },
            ));
        }
        let mut f = Self {
            core,
            me,
            id,
            window: window.window_handle(),
            focus: cx.focus_handle(),
            lists: [cx.focus_handle(), cx.focus_handle()],
            path,
            filter,
            search,
            prepared: [None, None],
            marks: None,
            marks_no: 0,
            room: [(0.0, 0.0); 2],
            icons: [
                VirtualListScrollHandle::new(),
                VirtualListScrollHandle::new(),
            ],
            panel_h: 190.0,
            preview_w: 320.0,
            drag: None,
            right: None,
            pictures: HashMap::new(),
            image: None,
            text: None,
            zoom: 0.0,
            was_front: false,
            had_dialog: false,
            waiting: false,
            _subs: subs,
        };
        f.sync(window, cx);
        f
    }

    pub fn send(&self, m: FmMsg, cx: &mut App) {
        self.core.update(cx, |c, cx| c.send(fm(m), cx));
    }

    /// Changes this window's drafts, and draws them.
    fn draft(&self, cx: &mut App, f: impl FnOnce(&mut FileDraft)) {
        let id = self.id;
        self.core.update(cx, |c, cx| {
            if let Some(d) = c.state.drafts.files.get_mut(&id) {
                f(d);
            }
            cx.notify();
        });
    }

    /// The same without drawing again (what was drawn is written back).
    fn note<R>(&self, cx: &mut App, f: impl FnOnce(&mut FileDraft) -> R) -> Option<R> {
        let id = self.id;
        self.core
            .update(cx, |c, _| Some(f(c.state.drafts.files.get_mut(&id)?)))
    }

    fn focus_list(&self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.lists[at(side)].focus(window, cx);
        self.draft(cx, |d| d.active = Some(side));
    }

    /// The window follows the model.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let st = &core.read(cx).state;
        let id = self.id;
        let (Some(s), Some(d)) = (session(&st.model, id), st.drafts.files.get(&id)) else {
            cx.defer(move |cx| {
                cx.default_global::<Fms>().0.remove(&id);
            });
            return;
        };
        let front = st.model.ws.focused == Some(Win::Files(id));
        let (asks, active) = (asks(s, d), d.active);
        let search_focus = d.search_focus;
        let texts = [
            (self.filter[0].clone(), d.local_filter.clone()),
            (self.filter[1].clone(), d.remote_filter.clone()),
            (self.search.clone(), d.search_text.clone()),
        ];
        // The preview waits until the selection rests (#252).
        let target = active.and_then(|side| {
            let n = d.open_target(side).filter(|n| n != PARENT)?;
            Some((side, n))
        });
        let current = s.preview.as_ref().map(|p| (p.side, p.name.clone()));
        let preview = d.show_preview && !asks && target.is_some() && target != current;
        // On this computer the search follows the typing (#253).
        let typing = s.search.as_ref().is_some_and(|v| {
            let t = d.search_text.trim();
            d.show_search && s.local_side(v.side) && !v.running && !t.is_empty() && t != v.text
        });
        let shown = s.preview.as_ref().and_then(|p| match &p.state {
            PvState::Ready(x) => Some((p.seq, x.clone())),
            _ => None,
        });

        for (input, text) in texts {
            if input.read(cx).value().as_ref() != text {
                input.update(cx, |i, cx| i.set_value(text, window, cx));
            }
        }
        if search_focus {
            self.note(cx, |d| d.search_focus = false);
            self.search.update(cx, |i, cx| i.focus(window, cx));
        }
        let now = Instant::now();
        if preview {
            let side = target.as_ref().map_or(Side::Local, |t| t.0);
            match self.note(cx, |d| d.preview_due(target, now)).flatten() {
                Some(name) => self.send(
                    FmMsg::PreviewOpen {
                        id,
                        side,
                        name,
                        quick: false,
                    },
                    cx,
                ),
                None => self.later(FileDraft::PREVIEW_DELAY, cx),
            }
        }
        if typing {
            if self.note(cx, |d| d.search_due(now)).unwrap_or(false) {
                self.send(FmMsg::SearchRun(id), cx);
            } else {
                self.later(FileDraft::SEARCH_DELAY, cx);
            }
        }
        self.prepare_preview(shown, window, cx);
        // The list takes the keyboard when the window comes to the front, and
        // again when a dialog has closed.
        let opened = front && !self.was_front;
        let closed = front && self.had_dialog && !asks;
        self.was_front = front;
        self.had_dialog = asks;
        if (opened && !self.focus.contains_focused(window, cx) && !search_focus) || closed {
            let list = self.lists[at(active.unwrap_or(Side::Local))].clone();
            window.on_next_frame(move |w, cx| list.focus(w, cx));
            if active.is_none() {
                self.note(cx, |d| d.active = Some(Side::Local));
            }
        }
    }

    /// Looks at the model again after `by`.
    fn later(&mut self, by: std::time::Duration, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.waiting, true) {
            return;
        }
        let window = self.window;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(by + std::time::Duration::from_millis(20))
                .await;
            let _ = window.update(cx, |_, w, cx| {
                this.update(cx, |f, cx| {
                    f.waiting = false;
                    f.sync(w, cx);
                    cx.notify();
                })
            });
        })
        .detach();
    }

    fn search_typed(&mut self, text: String, cx: &mut Context<Self>) {
        let st = &self.core.read(cx).state;
        let Some(d) = st.drafts.files.get(&self.id) else {
            return;
        };
        if d.search_text == text {
            return;
        }
        // A new letter stops the search before it.
        let stop = session(&st.model, self.id)
            .and_then(|s| Some((s, s.search.as_ref()?)))
            .is_some_and(|(s, v)| v.running && s.local_side(v.side));
        self.draft(cx, |d| {
            d.search_text = text;
            d.search_wait = None;
        });
        if stop {
            self.send(FmMsg::SearchCancel(self.id), cx);
        }
    }

    /// The preview's text or picture, made once per read.
    fn prepare_preview(
        &mut self,
        shown: Option<(u64, Arc<Shown>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seq = shown.as_ref().map(|x| x.0);
        if self.text.as_ref().is_some_and(|t| Some(t.0) != seq) {
            self.text = None;
        }
        if self.image.as_ref().is_some_and(|t| Some(t.0) != seq)
            && let Some((_, old)) = self.image.take()
        {
            let _ = window.drop_image(old);
        }
        let Some((seq, shown)) = shown else { return };
        let scheme = self.core.read(cx).state.drafts.editor_scheme.clone();
        match &*shown {
            Shown::Text { text, lang, .. } if self.text.is_none() => {
                let input = crate::text_editor::reader(text.clone(), *lang, window, cx);
                self.text = Some((seq, input));
            }
            Shown::Text { .. } => {}
            Shown::Image {
                width,
                height,
                rgba,
                ..
            } if self.image.is_none() => {
                self.image = picture(*width, *height, rgba).map(|i| (seq, i));
            }
            _ => {}
        }
        if let Some((_, t)) = &self.text {
            crate::text_editor::dress(t, &scheme, true, cx);
        }
    }

    pub fn preview_text(&self) -> Option<&Entity<EditorState>> {
        self.text.as_ref().map(|t| &t.1)
    }

    pub fn preview_image(&self) -> Option<&Arc<RenderImage>> {
        self.image.as_ref().map(|t| &t.1)
    }

    /// Calls `f` from a button or a menu.
    pub fn on(
        &self,
        f: impl Fn(&mut Fm, &mut Window, &mut Context<Fm>) + 'static,
    ) -> Rc<dyn Fn(&mut App)> {
        let (me, window) = (self.me.clone(), self.window);
        let f = Rc::new(f);
        Rc::new(move |cx| {
            let (me, f) = (me.clone(), f.clone());
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| me.update(cx, |v, cx| f(v, w, cx)));
            });
        })
    }

    fn click(
        &self,
        f: impl Fn(&mut Fm, &mut Window, &mut Context<Fm>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let f = self.on(f);
        move |_, _, cx| f(cx)
    }

    // ----------------------------------------------------------------- path

    /// The path as a text box with all of it selected, as an address bar.
    fn edit_path(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = session(&self.core.read(cx).state.model, self.id) else {
            return;
        };
        let path = s.pane(side).path.clone();
        self.draft(cx, |d| {
            d.active = Some(side);
            d.edit_path.insert(side);
        });
        self.path[at(side)].update(cx, |i, cx| {
            i.set_value(path, window, cx);
            i.focus(window, cx);
            i.select_all(window, cx);
        });
    }

    fn end_path(&mut self, side: Side, cx: &mut Context<Self>) {
        self.draft(cx, |d| {
            d.edit_path.remove(&side);
        });
    }

    // ----------------------------------------------------------------- keys

    fn key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let core = self.core.clone();
        let st = &core.read(cx).state;
        let id = self.id;
        let (Some(s), Some(d)) = (session(&st.model, id), st.drafts.files.get(&id)) else {
            return false;
        };
        if st.model.ws.focused != Some(Win::Files(id)) || core.read(cx).menu.is_some() {
            return false;
        }
        let quick = s.preview.as_ref().filter(|p| p.quick).map(|p| p.side);
        if let Some(side) = quick {
            return self.quick_key(side, k, window, cx);
        }
        let Some(side) = SIDES
            .into_iter()
            .find(|x| self.lists[at(*x)].is_focused(window))
            // Nothing has the keyboard: the pane used last takes it.
            .or_else(|| {
                let free = window.focused(cx).is_none() || self.focus.is_focused(window);
                free.then(|| d.active.unwrap_or(Side::Local))
            })
        else {
            // Escape in the path gives the list the keyboard back.
            let typing = SIDES.into_iter().find(|x| {
                let has = |i: &Entity<InputState>| i.read(cx).focus_handle(cx).is_focused(window);
                has(&self.path[at(*x)]) || has(&self.filter[at(*x)])
            });
            if let Some(side) = typing
                && k.key == "escape"
            {
                self.focus_list(side, window, cx);
                return true;
            }
            return false;
        };
        if asks(s, d) || s.status != Status::Ready {
            return false;
        }
        if !self.lists[at(side)].is_focused(window) {
            let list = self.lists[at(side)].clone();
            window.on_next_frame(move |w, cx| list.focus(w, cx));
        }
        let Some(list) = self.prepared[at(side)].clone() else {
            return false;
        };
        let m = k.modifiers;
        let (ctrl, alt, shift) = (m.control || m.platform, m.alt, m.shift);
        let key = k.key.as_str();
        let order: Vec<&str> = list.drawn.iter().map(String::as_str).collect();
        let icons = list.look().mode == ViewMode::Icons;
        let step = match key {
            "up" => Some(Move::Up),
            "down" => Some(Move::Down),
            "pageup" => Some(Move::PageUp),
            "pagedown" => Some(Move::PageDown),
            "home" => Some(Move::Home),
            "end" => Some(Move::End),
            // Only the icons view has files side by side.
            "left" if icons => Some(Move::Left),
            "right" if icons => Some(Move::Right),
            _ => None,
        };
        if let Some(step) = step.filter(|_| !alt) {
            self.move_cursor(side, &order, step, ctrl, shift, cx);
            return true;
        }
        let ask = |op| {
            // As the toolbar buttons: a blocked operation does nothing.
            let why = op_blocked(s, d.selected(side).len(), side, op);
            why.is_none().then_some(FmMsg::Ask { id, side, op })
        };
        let entry = |n: &str| s.pane(side).entries.iter().find(|e| e.name == n);
        let target = d.open_target(side);
        let mut change: Option<Box<dyn FnOnce(&mut FileDraft)>> = None;
        let names = || -> Vec<String> { list.names().iter().map(|n| n.to_string()).collect() };
        let msg = match (key, ctrl, alt, shift) {
            ("enter", true, false, false) => target
                .as_deref()
                .and_then(entry)
                .filter(|e| e.is_dir())
                .map(|e| FmMsg::TabNew {
                    id,
                    side,
                    path: Some(folder_path(s, side, &e.name)),
                    show: true,
                }),
            ("enter", false, false, false) => match target.as_deref() {
                Some(PARENT) => Some(FmMsg::Up { id, side }),
                Some(n) => entry(n).and_then(|e| open_entry(s, side, e)),
                None => None,
            },
            ("enter", false, true, false) => ask(OpKind::Properties),
            ("space", false, false, false) if d.typed.is_empty() => target
                .filter(|n| n != PARENT)
                .map(|name| FmMsg::PreviewOpen {
                    id,
                    side,
                    name,
                    quick: true,
                }),
            ("space", true, false, false) => {
                change = Some(Box::new(move |d| d.toggle_cursor(side)));
                None
            }
            ("t", true, false, false) => Some(FmMsg::TabNew {
                id,
                side,
                path: None,
                show: true,
            }),
            ("w", true, false, false) => Some(FmMsg::TabClose {
                id,
                side,
                tab: s.shown_tab_id(side),
            }),
            ("a", true, false, true) => Some(FmMsg::ShelfAdd { id, side }),
            ("f", true, false, true) => Some(FmMsg::SearchShow { id, side }),
            ("backspace", false, false, false) | ("up", false, true, false) => {
                Some(FmMsg::Up { id, side })
            }
            ("tab", false, false, _) => {
                self.focus_list(other(side), window, cx);
                return true;
            }
            ("escape", false, false, false) => {
                self.escape(side, cx);
                return true;
            }
            ("a", true, false, false) => {
                let all = names();
                change = Some(Box::new(move |d| {
                    let all: Vec<&str> = all.iter().map(String::as_str).collect();
                    d.select_all(side, &all);
                }));
                None
            }
            ("f", true, false, false) => {
                self.filter[at(side)].update(cx, |i, cx| i.focus(window, cx));
                return true;
            }
            ("l", true, false, false) => {
                self.edit_path(side, window, cx);
                return true;
            }
            ("left", false, true, false) => Some(FmMsg::Go {
                id,
                side,
                back: true,
            }),
            ("right", false, true, false) => Some(FmMsg::Go {
                id,
                side,
                back: false,
            }),
            ("c", true, false, true) => Some(FmMsg::CopyPath { id, side }),
            ("c", true, false, false) | ("insert", true, false, false) => Some(FmMsg::Clip {
                id,
                side,
                cut: false,
            }),
            ("x", true, false, false) => Some(FmMsg::Clip {
                id,
                side,
                cut: true,
            }),
            ("v", true, false, false) | ("insert", false, false, true) => {
                Some(FmMsg::Paste { id, side })
            }
            ("r", true, false, false) | ("f6", false, false, false) => {
                Some(FmMsg::Refresh { id, side })
            }
            ("f5", false, false, false) => Some(FmMsg::Copy {
                id,
                from: side,
                names: d.selected(side).iter().cloned().collect(),
            }),
            ("f5", false, false, true) => Some(FmMsg::MoveOver { id, side }),
            ("d", true, false, false) => Some(FmMsg::Duplicate { id, side }),
            ("n", true, false, true) | ("f7", false, false, false) => ask(OpKind::NewFolder),
            ("f4", false, false, false) => ask(OpKind::Edit),
            ("f2", false, false, false) => ask(OpKind::Rename),
            ("delete", false, false, false) => ask(OpKind::Delete),
            ("delete", false, false, true) => ask(OpKind::DeleteForever),
            ("z", true, false, false) => Some(FmMsg::Undo(id)),
            ("y", true, false, false) | ("z", true, false, true) => Some(FmMsg::Redo(id)),
            _ => {
                // Letters jump to the next name that starts with them. AltGr
                // arrives as Ctrl+Alt.
                let text = k.key_char.clone().filter(|_| ctrl == alt);
                let Some(text) = text.filter(|t| !t.chars().any(char::is_control)) else {
                    return false;
                };
                self.draft(cx, |d| d.type_to(side, &order, &text, Instant::now()));
                return true;
            }
        };
        // Letters after another key begin a new name.
        self.draft(cx, |d| {
            d.typed.clear();
            if let Some(f) = change {
                f(d);
            }
        });
        if let Some(m) = msg {
            self.send(m, cx);
        }
        true
    }

    fn move_cursor(
        &mut self,
        side: Side,
        order: &[&str],
        step: Move,
        ctrl: bool,
        shift: bool,
        cx: &mut App,
    ) {
        let (w, h) = self.room[at(side)];
        let look = self.prepared[at(side)].as_ref().map(|l| l.look().clone());
        let icons = look.filter(|l| l.mode == ViewMode::Icons).map(|l| {
            let t = tile(&l);
            let line = ((w / t.0) as usize).max(1);
            (line, ((h / t.1) as usize).max(1) * line)
        });
        // Without the header and one row of the page before.
        let rows = ((h - 2.0 * ROW_H - 32.0) / ROW_H) as usize;
        self.draft(cx, |d| {
            match icons {
                Some((line, page)) => {
                    d.line.insert(side, line);
                    d.page_rows.insert(side, page);
                }
                None => {
                    d.line.remove(&side);
                    d.page_rows.insert(side, rows.max(1));
                }
            }
            d.move_cursor(side, order, step, ctrl, shift);
        });
    }

    /// Escape: the filters, then the selection.
    fn escape(&mut self, side: Side, cx: &mut Context<Self>) {
        let key = self.table_key(side, cx);
        let id = self.id;
        self.core.update(cx, |c, cx| {
            let drafts = &mut c.state.drafts;
            let boxes = key.and_then(|k| drafts.tables.get_mut(&k));
            let boxed = boxes
                .as_ref()
                .is_some_and(|t| t.filters.iter().any(|f| !f.is_empty()));
            if let Some(d) = drafts.files.get_mut(&id) {
                let text = match side {
                    Side::Local => &mut d.local_filter,
                    Side::Remote => &mut d.remote_filter,
                };
                if text.is_empty() && !boxed {
                    d.clear_selection(side);
                } else {
                    text.clear();
                    if let Some(t) = boxes {
                        t.filters.iter_mut().for_each(String::clear);
                    }
                }
                d.typed.clear();
            }
            cx.notify();
        });
    }

    /// Quick Look (#252): the arrows go on to the next item, Space or Escape
    /// closes.
    fn quick_key(
        &mut self,
        side: Side,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k.modifiers.modified() {
            return false;
        }
        let id = self.id;
        let step = match k.key.as_str() {
            "space" | "escape" => {
                self.send(FmMsg::PreviewClose(id), cx);
                return true;
            }
            "down" | "right" => Move::Down,
            "up" | "left" => Move::Up,
            _ => return false,
        };
        // The text of the preview scrolls with the arrows once clicked.
        let reading = self
            .preview_text()
            .is_some_and(|t| t.read(cx).focus_handle(cx).is_focused(window));
        let Some(list) = self.prepared[at(side)].clone().filter(|_| !reading) else {
            return false;
        };
        let order: Vec<&str> = list.drawn.iter().map(String::as_str).collect();
        self.draft(cx, |d| {
            d.line.remove(&side);
            d.move_cursor(side, &order, step, false, false);
        });
        let d = self.core.read(cx).state.drafts.files.get(&id);
        let name = d.and_then(|d| d.open_target(side)).filter(|n| n != PARENT);
        if let Some(name) = name {
            self.send(
                FmMsg::PreviewOpen {
                    id,
                    side,
                    name,
                    quick: true,
                },
                cx,
            );
        }
        true
    }

    // ---------------------------------------------------------------- mouse

    /// The rows dragged: the selection, when the grabbed row is in it.
    fn names(&self, from: Side, name: &str, cx: &App) -> Vec<String> {
        let d = self.core.read(cx).state.drafts.files.get(&self.id);
        match d.map(|d| d.selected(from)) {
            Some(sel) if sel.contains(name) => sel.iter().cloned().collect(),
            _ => vec![name.to_string()],
        }
    }

    /// Items of a pane dropped on a folder (`into`) or list (`None`): copied,
    /// or asked about.
    #[allow(clippy::too_many_arguments)]
    fn dropped(
        &mut self,
        from: Side,
        name: &str,
        to: Side,
        into: Option<String>,
        ask: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id;
        if from == to && into.is_none() {
            return;
        }
        let names = self.names(from, name, cx);
        if from == to && into.as_ref().is_some_and(|i| names.contains(i)) {
            return;
        }
        // Inside one pane it is not clear what is meant: always asked.
        if ask || from == to || window.modifiers().alt {
            let core = self.core.clone();
            let p = P::new(&core, cx);
            let what = match names.as_slice() {
                [one] => one.clone(),
                n => format!("{} items", n.len()),
            };
            let drop = |mv| {
                fm(FmMsg::Drop {
                    id,
                    from,
                    names: names.clone(),
                    to,
                    into: into.clone(),
                    mv,
                })
            };
            let items = [
                Item::Label(what),
                Item::new(&p, icons::COPY, "Copy here", drop(false)),
                Item::new(&p, icons::ARROW_RIGHT, "Move here", drop(true)),
            ];
            menu::open(&core, &items, window.mouse_position(), window, cx);
            return;
        }
        let m = match into {
            // The usual Upload / Download.
            None => FmMsg::Copy { id, from, names },
            into => FmMsg::Drop {
                id,
                from,
                names,
                to,
                into,
                mv: false,
            },
        };
        self.send(m, cx);
    }

    fn outside(&self, paths: &ExternalPaths, to: Side, into: Option<String>, cx: &mut App) {
        let paths = paths
            .paths()
            .iter()
            .map(|p: &std::path::PathBuf| Path::display(p).to_string())
            .collect();
        let id = self.id;
        self.send(
            FmMsg::DropFiles {
                id,
                to,
                into,
                paths,
            },
            cx,
        );
    }

    /// The right button goes down on a row: it acts on that row, unless the
    /// row is in the selection.
    fn press_right(&mut self, side: Side, name: Option<String>, cx: &mut App) {
        self.right = name.clone().map(|n| (side, n));
        self.draft(cx, |d| {
            d.active = Some(side);
            if let Some(n) = name
                && !d.selected(side).contains(&n)
            {
                d.click_row(side, &n, &[], false, false);
            }
        });
    }

    /// The right button is let go over a pane (`into`: over a folder there).
    fn drop_right(
        &mut self,
        to: Side,
        into: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((from, name)) = self.right.take() {
            self.dropped(from, &name, to, into, true, window, cx);
        }
    }

    fn clicked(&mut self, side: Side, r: usize, count: usize, m: Modifiers, cx: &mut App) {
        let Some(list) = self.prepared[at(side)].clone() else {
            return;
        };
        let id = self.id;
        if let Some(g) = head(r) {
            let Some(title) = list.groups.get(g).map(|g| g.title) else {
                return;
            };
            self.draft(cx, |d| {
                d.active = Some(side);
                file_list::fold(d, side, title);
            });
            return;
        }
        if r == UP {
            if count == 2 {
                self.send(FmMsg::Up { id, side }, cx);
            } else {
                self.draft(cx, |d| {
                    d.active = Some(side);
                    d.click_parent(side);
                });
            }
            return;
        }
        let Some(e) = list.entry(r) else { return };
        if count == 2 {
            let core = self.core.clone();
            let s = session(&core.read(cx).state.model, id);
            if let Some(m) = s.and_then(|s| open_entry(s, side, e)) {
                self.send(m, cx);
            }
            return;
        }
        self.draft(cx, |d| {
            d.active = Some(side);
            let ctrl = m.control || m.platform;
            d.click_row(side, &e.name, &list.names(), ctrl, m.shift);
        });
    }

    /// Dragging, dropping, middle click and the cursor's outline of a row or
    /// an icon.
    fn row_events(
        &self,
        d: Stateful<Div>,
        side: Side,
        list: &List,
        r: usize,
        p: &P<'_>,
    ) -> Stateful<Div> {
        if head(r).is_some() {
            return d.cursor_pointer();
        }
        let id = self.id;
        let e = list.entry(r);
        let name = e.map_or(PARENT, |e| e.name.as_str()).to_string();
        let draft = p.d.files.get(&id);
        let on = draft.is_some_and(|d| {
            d.active == Some(side) && d.cursor.get(&side).is_some_and(|(n, _)| *n == name)
        });
        let line = p.cx.theme().foreground;
        let d = d.when(on, |d| d.border_1().border_color(line));
        let accent = p.cx.theme().ring;
        let folder = r == UP || e.is_some_and(Entry::is_dir);
        let me = self.me.clone();
        let d = d.when(folder, |d| {
            let (into, own) = (name.clone(), name.clone());
            let (drop, out, up) = (me.clone(), me.clone(), me.clone());
            let (into2, into3) = (name.clone(), name.clone());
            let mine = move |g: &Dragged| g.window == id && !(g.from == side && g.name == own);
            let can = mine.clone();
            d.can_drop(move |v, _, _| match v.downcast_ref::<Dragged>() {
                Some(g) => can(g),
                None => v.is::<ExternalPaths>(),
            })
            .drag_over::<Dragged>(move |s, g, _, _| {
                if mine(g) {
                    s.border_1().border_color(accent)
                } else {
                    s
                }
            })
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_1().border_color(accent))
            .on_drop(move |g: &Dragged, w, cx| {
                let _ = drop.update(cx, |f, cx| {
                    f.dropped(g.from, &g.name, side, Some(into.clone()), false, w, cx);
                });
            })
            .on_drop(move |g: &ExternalPaths, _, cx| {
                let _ = out.update(cx, |f, cx| {
                    f.outside(g, side, Some(into2.clone()), cx);
                });
            })
            .on_mouse_up(MouseButton::Right, move |_, w, cx| {
                let _ = up.update(cx, |f, cx| f.drop_right(side, Some(into3.clone()), w, cx));
                cx.stop_propagation();
            })
        });
        let Some(e) = e else { return d };
        // Middle click on a folder: a new tab behind the others.
        let d = if e.is_dir()
            && let Some(s) = session(p.m, id)
        {
            let tab = p.sends(fm(FmMsg::TabNew {
                id,
                side,
                path: Some(folder_path(s, side, &e.name)),
                show: false,
            }));
            d.on_mouse_down(MouseButton::Middle, move |_, _, cx| tab(cx))
        } else {
            d
        };
        let n = draft.map_or(0, |d| {
            let sel = d.selected(side);
            if sel.contains(&name) { sel.len() } else { 1 }
        });
        let hint = if n == 1 {
            name.clone()
        } else {
            format!("{n} items")
        };
        d.on_drag(
            Dragged {
                window: id,
                from: side,
                name,
                hint: hint.into(),
            },
            |g, _, _, cx| {
                let hint = g.hint.clone();
                cx.new(|_| Ghost(hint))
            },
        )
    }

    // -------------------------------------------------------------- the list

    /// Where the filter boxes and widths of a pane's list are kept.
    fn table_key(&self, side: Side, cx: &App) -> Option<String> {
        let s = session(&self.core.read(cx).state.model, self.id)?;
        Some(format!(
            "files:{}:{side:?}:{}",
            self.id,
            s.shown_tab_id(side)
        ))
    }

    /// Prepares both lists, the comparison and what has to be scrolled to.
    fn prepare(&mut self, cx: &mut Context<Self>) -> [Option<usize>; 2] {
        let core = self.core.clone();
        let st = &core.read(cx).state;
        let id = self.id;
        let (Some(s), Some(d)) = (session(&st.model, id), st.drafts.files.get(&id)) else {
            return [None, None];
        };
        let ci = cfg!(windows) || s.host.is_local();
        // Compare directories (#131): one map for both panes, by name.
        if d.compare {
            let key = SIDES.map(|x| {
                let p = s.pane(x);
                (p.rev, p.path.clone(), p.entries.len())
            });
            if self.marks.as_ref().is_none_or(|(k, _)| *k != key) {
                let m = compare::compare(&s.local.entries, &s.remote.entries, ci);
                self.marks = Some((key, Rc::new(m)));
                self.marks_no += 1;
            }
        } else {
            self.marks = None;
        }
        let hide = self.marks.as_ref().filter(|_| d.hide_same);
        let mut scroll = [None, None];
        for side in SIDES {
            let p = s.pane(side);
            let remote = side == Side::Remote && !s.host.is_local();
            let cols: Vec<SortCol> = [
                SortCol::Name,
                SortCol::Size,
                SortCol::Modified,
                SortCol::Permissions,
                SortCol::Owner,
            ]
            .into_iter()
            .filter(|c| (*c != SortCol::Owner || remote) && !p.look.hidden.contains(c))
            .collect();
            let filter = match side {
                Side::Local => &d.local_filter,
                Side::Remote => &d.remote_filter,
            };
            let key = BaseKey {
                path: p.path.clone(),
                rev: p.rev,
                at: (p.entries.as_ptr() as usize, p.entries.len()),
                hidden: d.show_hidden,
                filter: filter.clone(),
                look: p.look.clone(),
                cols: cols.clone(),
                marks: hide.map_or(0, |_| self.marks_no),
            };
            // The icons view has no boxes to see the filters in.
            let boxes = self
                .table_key(side, cx)
                .and_then(|k| st.drafts.tables.get(&k))
                .filter(|_| p.look.mode == ViewMode::Details);
            let mut filters = boxes.map(|t| t.filters.clone()).unwrap_or_default();
            filters.resize(cols.len(), String::new());
            let same = |e: &Entry| {
                hide.is_some_and(|(_, m)| m.get(&compare::key(&e.name, ci)) == Some(&Diff::Same))
            };
            let old = self.prepared[at(side)].take();
            let up = has_up(s, side);
            let l = file_list::prepare(old.as_ref(), s, d, side, key, &filters, up, &|e| !same(e));
            if d.scroll_to == Some(side) {
                scroll[at(side)] = d.cursor.get(&side).and_then(|(n, _)| {
                    let i = l.drawn.iter().position(|x| x == n)?;
                    l.at.get(i).copied()
                });
            }
            self.prepared[at(side)] = Some(l);
        }
        if d.scroll_to.is_some() {
            self.note(cx, |d| d.scroll_to = None);
        }
        scroll
    }

    fn details(
        &self,
        p: &P<'_>,
        s: &FileSession,
        side: Side,
        list: &Rc<List>,
        scroll: Option<usize>,
    ) -> Table {
        let id = self.id;
        let cols: Vec<Col> = list
            .cols()
            .iter()
            .map(|c| match c {
                SortCol::Name => Col::new(c.title()).beside(28.).grow(),
                SortCol::Modified | SortCol::Permissions => Col::new(c.title()).mono(),
                _ => Col::new(c.title()),
            })
            .collect();
        let look = list.look();
        let sort = list
            .cols()
            .iter()
            .position(|c| *c == look.sort)
            .map(|i| (i, if look.descending { Dir::Desc } else { Dir::Asc }));
        let key = self.table_key(side, p.cx).unwrap_or_default();
        let filters = p.d.tables.get(&key).map(|t| t.filters.clone());
        let mut filters = filters.unwrap_or_default();
        filters.resize(cols.len(), String::new());
        let place = match side {
            Side::Local => "This computer",
            Side::Remote => &s.host.alias,
        };
        let title = format!("Files {place} {}", s.pane(side).path);
        let (core, sorted, set_key) = (p.core.clone(), list.clone(), key.clone());
        let ctl = Controlled {
            sort,
            on_sort: Rc::new(move |c, cx| {
                if let Some(col) = sorted.cols().get(c).copied() {
                    core.update(cx, |k, cx| k.send(fm(FmMsg::Sort { id, side, col }), cx));
                }
            }),
            filters: Some(filters),
            set_filter: Rc::new(move |d, c, text| {
                *d.tables.entry(set_key.clone()).or_default().filter_mut(c) = text;
            }),
            rows: list.src.clone(),
            all: Some(list.shown.clone()),
            text: {
                let l = list.clone();
                Rc::new(move |r, c, _| l.text(r, c))
            },
        };
        let look = Rc::new(self.names_look(p, s, side));
        let (l1, l2, l3, l4) = (list.clone(), list.clone(), list.clone(), list.clone());
        let l5 = list.clone();
        let (me, me2, me3) = (self.me.clone(), self.me.clone(), self.me.clone());
        let me4 = self.me.clone();
        Table::controlled(p, key, title, cols, ctl)
            .kind(Kind::Fill)
            .row_h(ROW_H)
            .scroll_to(scroll)
            .export(list.shown.clone())
            .selected({
                let core = p.core.clone();
                move |r, cx| {
                    let d = core.read(cx).state.drafts.files.get(&id);
                    d.is_some_and(|d| match l1.entry(r) {
                        Some(e) => d.selected(side).contains(&e.name),
                        None => r == UP && d.parent_selected.contains(&side),
                    })
                }
            })
            .cell(move |r, c, p| {
                if c > 0 {
                    // The title of a group has only its first cell.
                    return (l2.entry(r).is_none()).then(|| div().into_any_element());
                }
                if let Some(g) = head(r).and_then(|g| l2.groups.get(g)) {
                    return Some(group_title(g).into_any_element());
                }
                Some(match l2.entry(r) {
                    None => label(icons::FOLDER, PARENT).into_any_element(),
                    Some(e) => look.name(p, e).into_any_element(),
                })
            })
            .rows_with(move |d, r, p| match me.upgrade() {
                Some(f) => f.read(p.cx).row_events(d, side, &l3, r, p),
                None => d,
            })
            .right_drag(
                move |r, _, _, cx| {
                    let name = l4.entry(r).map(|e| e.name.clone());
                    let _ = me2.update(cx, |f, cx| f.press_right(side, name, cx));
                },
                move |r, cx| {
                    let name = l5.entry(r).map(|e| e.name.as_str());
                    me3.upgrade().is_some_and(|f| {
                        let pressed = &f.read(cx).right;
                        pressed.as_ref().map(|(s, n)| (*s, n.as_str())) == name.map(|n| (side, n))
                    })
                },
            )
            .menu({
                let (me, l) = (self.me.clone(), list.clone());
                move |r, _, p| match (me.upgrade(), l.entry(r)) {
                    (Some(f), Some(e)) => f.read(p.cx).row_menu(p, side, e, &l),
                    _ => Vec::new(),
                }
            })
            .on_row(move |e, _, cx| {
                let _ = me4.update(cx, |f, cx| f.clicked(side, e.row, e.count, e.modifiers, cx));
            })
    }

    fn names_look(&self, p: &P<'_>, s: &FileSession, side: Side) -> NamesLook {
        // Cut items look faded until they are pasted.
        let cut = p.m.file_clip.as_ref();
        let cut = cut.filter(|c| c.cut && c.alias == place_key(s, side));
        NamesLook {
            side,
            ci: cfg!(windows) || s.host.is_local(),
            local: s.local_side(side),
            path: s.pane(side).path.clone(),
            cut: cut
                .map(|c| c.sources.iter().map(|(p, _)| p.clone()).collect())
                .unwrap_or_default(),
            marks: self.marks.as_ref().map(|m| m.1.clone()),
        }
    }

    // ------------------------------------------------------------ icons view

    /// The pictures of the icons on screen (#260): what is there is made
    /// ready for drawing, the rest is asked for.
    fn thumbs(&mut self, side: Side, rows: Range<usize>, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let st = &core.read(cx).state;
        let id = self.id;
        let (Some(s), Some(l)) = (session(&st.model, id), self.prepared[at(side)].clone()) else {
            return;
        };
        if thumbs_blocked(s, side).is_some() || !thumbs_on(s, side, &st.model.file_places) {
            return;
        }
        let local = s.local_side(side);
        let (mut want, mut missing) = (BTreeSet::new(), false);
        let mut gone = Vec::new();
        for &r in l.src.get(rows).unwrap_or_default() {
            let Some(e) = l.entry(r).filter(|e| view::has_thumb(e)) else {
                continue;
            };
            let path = join(local, &s.pane(side).path, &e.name);
            match s.thumbs.get(side, &path, e) {
                Some(Some(t)) => {
                    let stamp = Arc::as_ptr(t) as usize;
                    let key = (side, path);
                    if self.pictures.get(&key).is_none_or(|(x, _)| *x != stamp)
                        && let Some(i) = picture(t.width, t.height, &t.rgba)
                        && let Some((_, old)) = self.pictures.insert(key, (stamp, i))
                    {
                        gone.push(old);
                    }
                }
                Some(None) => {}
                None if e.size <= view::thumb_limit(local) => {
                    missing |= !s.thumbs.waiting(side, &path);
                    want.insert(e.name.clone());
                }
                None => {}
            }
        }
        if self.pictures.len() > THUMBS_MAX {
            let old = self
                .pictures
                .extract_if(|(side, path), _| !s.thumbs.holds(*side, path));
            gone.extend(old.map(|(_, (_, i))| i));
        }
        if !gone.is_empty() {
            self.forget(gone, cx);
        }
        if missing {
            let names = want;
            let core = self.core.clone();
            cx.defer(move |cx| {
                let m = fm(FmMsg::ThumbsWant { id, side, names });
                core.update(cx, |c, cx| c.send(m, cx));
            });
        }
    }

    /// Pictures no longer drawn leave the graphics memory.
    fn forget(&self, images: Vec<Arc<RenderImage>>, cx: &mut App) {
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, _| {
                for i in images {
                    let _ = w.drop_image(i);
                }
            });
        });
    }

    fn icons_view(&self, side: Side, list: &Rc<List>, scroll: Option<usize>) -> AnyElement {
        let Some(me) = self.me.upgrade() else {
            return div().into_any_element();
        };
        let t = tile(list.look());
        let cols = ((self.room[at(side)].0 / t.0) as usize).max(1);
        let lines = Rc::new(file_list::lines(&list.src, cols));
        if let Some(k) = scroll {
            let i = lines.partition_point(|l| l.0 <= k).saturating_sub(1);
            self.icons[at(side)].scroll_to_item(i, ScrollStrategy::Nearest);
        }
        let sizes: Rc<Vec<Size<Pixels>>> = Rc::new(
            lines
                .iter()
                .map(|l| size(px(0.), px(if l.2 { 28.0 } else { t.1 })))
                .collect(),
        );
        let (l, handle) = (list.clone(), self.icons[at(side)].clone());
        let wheel = self.me.clone();
        let icons = v_virtual_list(me, ("icons", at(side)), sizes, move |f, range, _, cx| {
            let first = lines.get(range.start).map_or(0, |x| x.0);
            let end = range.end.checked_sub(1).and_then(|i| lines.get(i));
            f.thumbs(side, first..end.map_or(first, |x| x.0 + x.1), cx);
            let core = f.core.clone();
            let p = P::new(&core, cx);
            let Some(s) = session(p.m, f.id) else {
                return Vec::new();
            };
            let look = f.names_look(&p, s, side);
            range
                .filter_map(|i| lines.get(i))
                .map(|&(from, n, _)| {
                    div()
                        .flex()
                        .w_full()
                        .children((from..from + n).map(|k| f.icon(&p, side, &l, l.src[k], &look)))
                })
                .collect()
        })
        .track_scroll(&handle)
        .size_full();
        div()
            .id(("icons-box", at(side)))
            .relative()
            .size_full()
            .child(icons)
            .vertical_scrollbar(&handle)
            // Ctrl + wheel: the size of the icons.
            .on_scroll(move |e, _, cx| {
                if e.modifiers.control || e.modifiers.platform {
                    let by: f32 = e.delta.pixel_delta(px(20.)).y.into();
                    let _ = wheel.update(cx, |f, cx| f.resize_icons(side, by, cx));
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    }

    fn resize_icons(&mut self, side: Side, by: f32, cx: &mut App) {
        let Some(l) = self.prepared[at(side)].clone() else {
            return;
        };
        let step = f32::from(view::ICON_STEP);
        let now = f32::from(l.look().icon);
        // Small turns add up until they make a step.
        if (self.zoom - now).abs() >= step {
            self.zoom = now;
        }
        let v = self.zoom + by.signum() * by.abs().min(60.0) * 0.4;
        self.zoom = v.clamp(f32::from(view::ICON_MIN), f32::from(view::ICON_MAX));
        let icon = ((self.zoom / step).round() * step) as u16;
        if icon != l.look().icon {
            let look = Look {
                icon,
                ..l.look().clone()
            };
            let id = self.id;
            self.send(FmMsg::Look { id, side, look }, cx);
        }
    }

    /// One file of the icons view.
    fn icon(
        &self,
        p: &P<'_>,
        side: Side,
        list: &Rc<List>,
        r: usize,
        look: &NamesLook,
    ) -> AnyElement {
        let me = self.me.clone();
        let click = move |e: &ClickEvent, _: &mut Window, cx: &mut App| {
            let (n, m) = (e.click_count(), e.modifiers());
            let _ = me.update(cx, |f, cx| f.clicked(side, r, n, m, cx));
        };
        if let Some(g) = head(r).and_then(|g| list.groups.get(g)) {
            return div()
                .id(("group", r))
                .role(Role::Button)
                .test_support()
                .aria_label(g.title)
                .flex()
                .items_center()
                .h(px(28.))
                .px_2()
                .w_full()
                .cursor_pointer()
                .child(group_title(g))
                .on_click(click)
                .into_any_element();
        }
        let t = p.cx.theme();
        let (w, h) = tile(list.look());
        let size = f32::from(list.look().icon);
        let e = list.entry(r);
        let name = e.map_or(PARENT, |e| e.name.as_str()).to_string();
        let on = p.d.files.get(&self.id).is_some_and(|d| match e {
            Some(e) => d.selected(side).contains(&e.name),
            None => d.parent_selected.contains(&side),
        });
        let path = join(look.local, &look.path, &name);
        let shown = e.and_then(|_| self.pictures.get(&(side, path)));
        let square = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size))
            .map(|d| match shown {
                Some((_, i)) => d.child(
                    img(ImageSource::Render(i.clone()))
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown),
                ),
                None => d.child(
                    icon(e.map_or(icons::FOLDER, file_list::icon))
                        .text_size(px(size * 0.7))
                        .text_color(t.muted_foreground),
                ),
            });
        let color = e.and_then(|e| look.color(p, e));
        let tip = e.map(|e| {
            let mut v = vec![e.name.clone()];
            if !e.is_dir() {
                v.push(human_size(e.size));
            }
            v.push(time_text(e.mtime));
            SharedString::from(v.join("\n"))
        });
        let (down, up, up_name) = (self.me.clone(), self.me.clone(), name.clone());
        let pressed = e.map(|e| e.name.clone());
        let l = list.clone();
        let cell = div()
            .id(("icon", r))
            .role(Role::Cell)
            .aria_label(name.clone())
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .w(px(w - 4.0))
            .h(px(h - 4.0))
            .m(px(2.))
            .pt(px(4.))
            .rounded(px(4.))
            .overflow_hidden()
            .map(|d| {
                if on {
                    d.bg(t.table_active)
                } else {
                    d.hover(|s| s.bg(t.table_hover))
                }
            })
            .child(square)
            .child(
                div()
                    .w_full()
                    .px_1()
                    .text_center()
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .line_clamp(2)
                    .when_some(color, |d, c| d.text_color(c))
                    .child(name),
            )
            .on_click(click)
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                let pressed = pressed.clone();
                let _ = down.update(cx, |f, cx| f.press_right(side, pressed, cx));
            })
            .on_mouse_up(MouseButton::Right, move |e, w, cx| {
                let Some(f) = up.upgrade() else { return };
                if f.read(cx).right != Some((side, up_name.clone())) {
                    return;
                }
                f.update(cx, |f, _| f.right = None);
                let Some(entry) = l.entry(r) else { return };
                let core = f.read(cx).core.clone();
                let items = f.read(cx).row_menu(&P::new(&core, cx), side, entry, &l);
                menu::open(&core, &items, e.position, w, cx);
                cx.stop_propagation();
            })
            .when_some(tip, |d, tip| {
                d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            });
        self.row_events(cell, side, list, r, p).into_any_element()
    }

    // ---------------------------------------------------------------- menus

    fn row_menu(&self, p: &P<'_>, side: Side, e: &Entry, list: &Rc<List>) -> Vec<Item> {
        let id = self.id;
        let (Some(s), Some(d)) = (session(p.m, id), p.d.files.get(&id)) else {
            return Vec::new();
        };
        let item = |glyph, text: &str, m: FmMsg| Item::new(p, glyph, text, fm(m));
        let maybe = |glyph, text: &str, why: Option<&str>, m: FmMsg| match why {
            None => item(glyph, text, m),
            Some(w) => item(glyph, &format!("{text} — {w}"), m).enabled(false),
        };
        let (glyph, text) = match (side, s.host.is_local()) {
            (Side::Local, false) => (icons::ARROW_RIGHT, "Upload"),
            (Side::Remote, false) => (icons::ARROW_LEFT, "Download"),
            (Side::Local, true) => (icons::ARROW_RIGHT, "Copy to the right"),
            (Side::Remote, true) => (icons::ARROW_LEFT, "Copy to the left"),
        };
        let sel = d.selected(side);
        let names = sel.iter().cloned().collect();
        let mut v = vec![
            item(
                glyph,
                text,
                FmMsg::Copy {
                    id,
                    from: side,
                    names,
                },
            ),
            Item::Sep,
        ];
        let c = pal(p.cx);
        for (op, glyph, _, hint) in ops_for(side) {
            let why = op_blocked(s, sel.len(), side, op);
            let i = maybe(glyph, hint, why, FmMsg::Ask { id, side, op });
            v.push(match op_act(op) {
                Some(Act::Danger) => i.color(c.red),
                Some(Act::Edit) => i.color(c.amber),
                Some(Act::Add) => i.color(c.green),
                _ => i,
            });
        }
        v.push(item(
            icons::COPY,
            "Copy path (Ctrl+Shift+C)",
            FmMsg::CopyPath { id, side },
        ));
        v.push(Item::Sep);
        // Cut, Copy, Paste, Duplicate and Move (#254).
        let why = relocate_blocked(s, side);
        let to = other(side);
        let there = why.or_else(|| relocate_blocked(s, to));
        let (arrow, over) = if to == Side::Remote {
            (icons::ARROW_RIGHT, "Move to the right (Shift+F5)")
        } else {
            (icons::ARROW_LEFT, "Move to the left (Shift+F5)")
        };
        let clip = |cut| FmMsg::Clip { id, side, cut };
        v.extend([
            maybe(icons::MINUS, "Cut (Ctrl+X)", why, clip(true)),
            maybe(icons::COPY, "Copy (Ctrl+C)", why, clip(false)),
            maybe(
                icons::IMPORT,
                "Paste into this folder (Ctrl+V)",
                why,
                FmMsg::Paste { id, side },
            ),
            maybe(
                icons::CLONE,
                "Duplicate (Ctrl+D)",
                why,
                FmMsg::Duplicate { id, side },
            ),
            maybe(arrow, over, there, FmMsg::MoveOver { id, side }),
            maybe(
                icons::FOLDER,
                "Move to new folder…",
                why,
                FmMsg::Ask {
                    id,
                    side,
                    op: OpKind::MoveToNew,
                },
            ),
            item(
                icons::FOLDERS,
                "Add to shelf (Ctrl+Shift+A)",
                FmMsg::ShelfAdd { id, side },
            ),
        ]);
        let entries = &s.pane(side).entries;
        if entries.iter().any(|e| e.is_dir() && sel.contains(&e.name)) {
            v.push(item(
                icons::GAUGE,
                "Calculate size",
                FmMsg::CalcSizes { id, side },
            ));
        }
        v.push(item(
            icons::DISKS,
            "Disk use of this folder",
            FmMsg::UsageShow { id, side },
        ));
        v.push(Item::Sep);
        // Archives (#258).
        let why = archive_blocked(s, side);
        let inside = s.pane(side).archive.is_some();
        let one = !inside && e.kind == EntryKind::File && sel.len() <= 1;
        if one {
            let name = e.name.clone();
            v.push(maybe(
                icons::STACK,
                "Open as folder",
                why,
                FmMsg::ArchiveOpen { id, side, name },
            ));
        }
        if inside || one {
            for (glyph, text, to) in extract_to(s, side) {
                v.push(maybe(
                    glyph,
                    &text,
                    why,
                    FmMsg::ArchiveExtract { id, side, to },
                ));
            }
        }
        if !inside {
            v.push(maybe(
                icons::ARROW_LINE_UP,
                "Compress…",
                why,
                FmMsg::CompressAsk { id, side },
            ));
        }
        v.push(Item::Sep);
        let tab = |path| FmMsg::TabNew {
            id,
            side,
            path,
            show: true,
        };
        if e.is_dir() {
            let path = folder_path(s, side, &e.name);
            v.push(item(
                icons::BROWSERS,
                "Open in new tab (Ctrl+Enter)",
                tab(Some(path.clone())),
            ));
            v.push(item(
                icons::STAR,
                "Add to favorites",
                FmMsg::AddFavorite { id, side, path },
            ));
        }
        v.push(item(icons::PLUS, "New tab (Ctrl+T)", tab(None)));
        v.push(Item::Sep);
        for (text, invert) in [("Select all (Ctrl+A)", false), ("Invert selection", true)] {
            let l = list.clone();
            v.push(Item::run(
                icons::ROWS,
                text,
                self.on(move |f, _, cx| {
                    f.draft(cx, |d| {
                        if invert {
                            d.invert(side, &l.names());
                        } else {
                            d.select_all(side, &l.names());
                        }
                    });
                }),
            ));
        }
        v
    }

    /// The View menu of a pane (#260).
    fn view_menu(&self, p: &P<'_>, s: &FileSession, side: Side) -> Vec<Item> {
        let id = self.id;
        let now = &s.pane(side).look;
        let set = |text: &str, on: bool, look: Look| {
            Item::check(p, text, on, fm(FmMsg::Look { id, side, look }))
        };
        let with = |f: fn(&mut Look)| {
            let mut l = now.clone();
            f(&mut l);
            l
        };
        let icons_on = now.mode == ViewMode::Icons;
        let mut v = vec![
            Item::Label("Show as".into()),
            set("Details", !icons_on, with(|l| l.mode = ViewMode::Details)),
            set("Icons", icons_on, with(|l| l.mode = ViewMode::Icons)),
            Item::Sep,
        ];
        if icons_on {
            let sizes = [64u16, 96, 128, 160, 192];
            let sizes = sizes
                .into_iter()
                .map(|n| {
                    let look = Look {
                        icon: n,
                        ..now.clone()
                    };
                    set(&format!("{n} pixels"), now.icon == n, look)
                })
                .collect();
            v.push(Item::sub(
                crate::icons::GRID_FOUR,
                "Size (Ctrl + mouse wheel)",
                sizes,
            ));
            v.push(Item::Sep);
        }
        v.push(Item::Label("Groups".into()));
        v.extend(GroupBy::ALL.into_iter().map(|g| {
            let look = Look {
                group: g,
                ..now.clone()
            };
            set(g.title(), now.group == g, look)
        }));
        v.push(Item::Sep);
        if icons_on {
            v.push(Item::Label("Sort by".into()));
            for c in [SortCol::Name, SortCol::Size, SortCol::Modified] {
                let look = Look {
                    sort: c,
                    ..now.clone()
                };
                v.push(set(c.title(), now.sort == c, look));
            }
            let look = with(|l| l.descending = !l.descending);
            v.push(set("Descending", now.descending, look));
        } else {
            v.push(Item::Label("Columns".into()));
            let owner = !s.local_side(side);
            for c in SortCol::HIDEABLE {
                if c == SortCol::Owner && !owner {
                    continue;
                }
                let on = !now.hidden.contains(&c);
                let mut look = now.clone();
                if on {
                    look.hidden.insert(c);
                } else {
                    look.hidden.remove(&c);
                }
                v.push(set(c.title(), on, look));
            }
        }
        v.push(Item::Sep);
        let on = thumbs_on(s, side, &p.m.file_places);
        let text = if s.local_side(side) {
            "Thumbnails of pictures".to_string()
        } else {
            format!("Thumbnails of pictures on {}", s.host.alias)
        };
        v.push(match thumbs_blocked(s, side) {
            Some(why) => Item::run(
                icons::FILE_IMAGE,
                format!("{text} — {why}"),
                Rc::new(|_| {}),
            )
            .enabled(false),
            None => Item::check(p, text, on, fm(FmMsg::ThumbsOn { id, side, on: !on })),
        });
        v.push(Item::Sep);
        v.push(Item::new(
            p,
            icons::REFRESH,
            "Reset to default (this folder and below)",
            fm(FmMsg::LookReset { id, side }),
        ));
        v
    }

    // ------------------------------------------------------------- the panes

    fn tabs(&self, p: &P<'_>, s: &FileSession, side: Side) -> Option<Div> {
        let id = self.id;
        let tabs = s.pane_tabs(side);
        if tabs.len() < 2 {
            return None;
        }
        let shown = s.shown_tab(side);
        let n = tabs.len();
        Some(
            wrap()
                .gap_1()
                .px_1()
                .children(tabs.iter().enumerate().map(|(i, t)| {
                    let path = s.tab_path(side, i).to_string();
                    let name = crumbs(s.local_side(side), &path)
                        .pop()
                        .map_or_else(|| path.clone(), |(n, _)| n);
                    let tab = t.id;
                    let glyph = if t.pinned { icons::LOCK } else { icons::FOLDER };
                    let close = p.sends(fm(FmMsg::TabClose { id, side, tab }));
                    let pinned = t.pinned;
                    let left = i > 0 && tabs[i - 1].pinned == pinned;
                    let right = i + 1 < n && tabs[i + 1].pinned == pinned;
                    let core = p.core.clone();
                    let tip: SharedString = path.into();
                    p.tab(glyph, name, i == shown)
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                        .on_click(p.send(fm(FmMsg::TabShow { id, side, tab })))
                        .on_mouse_down(MouseButton::Middle, move |_, _, cx| close(cx))
                        .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                            let p = P::new(&core, cx);
                            let by = |by| fm(FmMsg::TabMove { id, side, tab, by });
                            let items = [
                                Item::new(
                                    &p,
                                    icons::LOCK,
                                    if pinned { "Unpin" } else { "Pin" },
                                    fm(FmMsg::TabPin { id, side, tab }),
                                ),
                                Item::new(&p, icons::CARET_LEFT, "Move left", by(-1)).enabled(left),
                                Item::new(&p, icons::CARET_RIGHT, "Move right", by(1))
                                    .enabled(right),
                                Item::new(
                                    &p,
                                    icons::X,
                                    "Close (Ctrl+W, middle click)",
                                    fm(FmMsg::TabClose { id, side, tab }),
                                )
                                .enabled(!pinned),
                            ];
                            menu::open(&core, &items, e.position, w, cx);
                            cx.stop_propagation();
                        })
                })),
        )
    }

    /// Back, Forward, Up, Home, Refresh, the path, folders visited last and
    /// favorites (#249).
    fn navigation(&self, p: &P<'_>, s: &FileSession, d: &FileDraft, side: Side) -> Div {
        let id = self.id;
        let pane = s.pane(side);
        let i = at(side);
        let go = |key: &'static str, glyph, back: bool, to: Option<&String>| {
            let name = if back { "Back" } else { "Forward" };
            let tip = to.map_or(name.to_string(), |t| format!("{name} to {t}"));
            Button::new((key, i))
                .ghost()
                .small()
                .accessibility_label(name)
                .tooltip(tip)
                .child(icon(glyph))
                .disabled(to.is_none())
                .on_click(p.send(fm(FmMsg::Go { id, side, back })))
        };
        let simple = |key: &'static str, glyph, tip: &'static str, m: FmMsg| {
            tool((key, i), glyph, tip).on_click(p.send(fm(m)))
        };
        let places = p.m.file_places.get(place_key(s, side));
        let open = |glyph, text: &str, m: FmMsg| Item::new(p, glyph, text, fm(m));
        let mut recent: Vec<Item> = places
            .iter()
            .flat_map(|x| &x.recent)
            .filter(|x| **x != pane.path)
            .map(|x| {
                let path = x.clone();
                open(icons::FOLDER, x, FmMsg::Navigate { id, side, path })
            })
            .collect();
        if recent.is_empty() {
            recent.push(Item::Label("No other folders visited yet".into()));
        }
        let mut stars: Vec<Item> = places
            .iter()
            .flat_map(|x| &x.favorites)
            .map(|f| {
                let path = f.path.clone();
                open(
                    icons::FOLDER,
                    &f.name,
                    FmMsg::OpenFavorite { id, side, path },
                )
            })
            .collect();
        let some = !stars.is_empty();
        if some {
            stars.push(Item::Sep);
        }
        let known = places.is_some_and(|x| x.is_favorite(&pane.path));
        let path = pane.path.clone();
        stars.push(
            open(
                icons::PLUS,
                "Add this folder",
                FmMsg::AddFavorite { id, side, path },
            )
            .enabled(!pane.path.is_empty() && !known),
        );
        stars.push(
            open(
                icons::EDIT,
                "Edit favorites…",
                FmMsg::EditFavorites { id, side },
            )
            .enabled(some),
        );
        let list = |key: &'static str, glyph, tip: &'static str, items: Vec<Item>| {
            let core = p.core.clone();
            tool((key, i), glyph, tip)
                .on_click(move |e, w, cx| menu::open(&core, &items, e.position(), w, cx))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .child(go("back", icons::CARET_LEFT, true, pane.back.last()))
            .child(go(
                "forward",
                icons::CARET_RIGHT,
                false,
                pane.forward.last(),
            ))
            .child(simple(
                "up",
                icons::CARET_UP,
                "Up (Backspace)",
                FmMsg::Up { id, side },
            ))
            .child(simple(
                "home",
                icons::OVERVIEW,
                "Home",
                FmMsg::Home { id, side },
            ))
            .child(simple(
                "refresh",
                icons::REFRESH,
                "Refresh (Ctrl+R)",
                FmMsg::Refresh { id, side },
            ))
            .child(div().flex_1().min_w_0().child(self.path_bar(p, s, d, side)))
            .child(list("recent", icons::CLOCK, "Folders visited last", recent))
            .child(list("stars", icons::STAR, "Favorites", stars))
    }

    /// The path as its clickable parts, or as a text box after a click beside
    /// them or Ctrl+L.
    fn path_bar(&self, p: &P<'_>, s: &FileSession, d: &FileDraft, side: Side) -> AnyElement {
        let i = at(side);
        let path = &s.pane(side).path;
        if d.edit_path.contains(&side) {
            return Input::new(&self.path[i]).small().into_any_element();
        }
        let t = p.cx.theme();
        let parts = crumbs(s.local_side(side), path);
        // As many of the last parts as fit, with room left to click beside
        // them: the buttons around the path take 230 points.
        let width = |n: &str| 7.4 * n.chars().count() as f32 + 24.0;
        let mut room = self.room[i].0 - 230.0;
        let mut first = parts.len();
        for (name, _) in parts.iter().rev() {
            room -= width(name);
            if room < 0.0 && first < parts.len() {
                break;
            }
            first -= 1;
        }
        let id = self.id;
        let go = |path: &String| {
            fm(FmMsg::Navigate {
                id,
                side,
                path: path.clone(),
            })
        };
        let hidden: Vec<Item> = parts[..first]
            .iter()
            .map(|(n, full)| Item::new(p, icons::FOLDER, n, go(full)))
            .collect();
        let core = p.core.clone();
        let more = (first > 0).then(|| {
            tool(("more", i), icons::CARET_DOWN, "The folders above").on_click(move |e, w, cx| {
                cx.stop_propagation();
                menu::open(&core, &hidden, e.position(), w, cx);
            })
        });
        let shown = parts
            .iter()
            .enumerate()
            .skip(first)
            .flat_map(|(k, (name, full))| {
                let sep = (k > 0).then(|| {
                    icon(icons::CARET_RIGHT)
                        .text_size(px(10.))
                        .text_color(t.muted_foreground)
                        .into_any_element()
                });
                let send = p.send(go(full));
                let crumb = div()
                    .id(("crumb", i * 1000 + k))
                    .role(Role::Link)
                    .aria_label(full.clone())
                    .px_1()
                    .rounded(px(3.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.table_hover))
                    .child(name.clone())
                    .on_click(move |e, w, cx| {
                        cx.stop_propagation();
                        send(e, w, cx);
                    })
                    .into_any_element();
                sep.into_iter().chain([crumb])
            })
            .collect::<Vec<_>>();
        div()
            .id(("path", i))
            .role(Role::Button)
            .aria_label(format!("Edit path {path}"))
            .flex()
            .items_center()
            .h(px(26.))
            .px_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(4.))
            .border_1()
            .border_color(t.border)
            .bg(t.background)
            .font_family(t.mono_font_family.clone())
            .text_size(px(12.5))
            .cursor(CursorStyle::IBeam)
            .children(more)
            .children(shown)
            .on_click(self.click(move |f, w, cx| f.edit_path(side, w, cx)))
            .into_any_element()
    }

    fn toolbar(&self, p: &P<'_>, s: &FileSession, d: &FileDraft, side: Side) -> Div {
        let id = self.id;
        let i = at(side);
        let n = d.selected(side).len();
        let small = |b: Button| b.compact().h(px(24.));
        let ops = ops_for(side).into_iter().enumerate();
        let ops = ops.map(|(k, (op, glyph, text, hint))| {
            let why = op_blocked(s, n, side, op);
            let key = ("op", i * 100 + k);
            let b = match op_act(op) {
                Some(a) => p.act(key, a, glyph, text),
                None => p.button(key, glyph, text),
            };
            small(b)
                .tooltip(why.unwrap_or(hint))
                .disabled(why.is_some())
                .on_click(p.send(fm(FmMsg::Ask { id, side, op })))
        });
        let why = relocate_blocked(s, side);
        let items = self.view_menu(p, s, side);
        let core = p.core.clone();
        wrap()
            .gap_1()
            .children(ops)
            .child(
                small(p.button(("paste", i), icons::IMPORT, "Paste"))
                    .tooltip(why.unwrap_or("Paste copied or cut files into this folder (Ctrl+V)"))
                    .disabled(why.is_some())
                    .on_click(p.send(fm(FmMsg::Paste { id, side }))),
            )
            .child(
                small(p.button(("path-copy", i), icons::COPY, "Path"))
                    .tooltip("Copy the full path of the selection (or of this folder)")
                    .on_click(p.send(fm(FmMsg::CopyPath { id, side }))),
            )
            .child(
                small(p.button(("view", i), icons::SLIDERS, "View"))
                    .tooltip(
                        "Details or icons, groups and columns; remembered for this folder and \
                         those below it",
                    )
                    .on_click(move |e, w, cx| {
                        menu::open(&core, &items, e.position(), w, cx);
                    }),
            )
    }

    /// Over a pane inside an archive (#258): where, and what can be done.
    fn archive_bar(&self, p: &P<'_>, s: &FileSession, side: Side) -> Option<Div> {
        let a = s.pane(side).archive.as_ref()?;
        let id = self.id;
        let inside = if a.inside.is_empty() {
            String::new()
        } else {
            format!(" › {}", a.inside.replace('/', " › "))
        };
        let buttons = extract_to(s, side)
            .into_iter()
            .enumerate()
            .map(|(k, (glyph, text, to))| {
                p.button(("extract", at(side) * 10 + k), glyph, &text)
                    .small()
                    .tooltip("The selected items, or everything shown when nothing is selected")
                    .on_click(p.send(fm(FmMsg::ArchiveExtract { id, side, to })))
            });
        Some(
            wrap()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .bg(p.cx.theme().secondary)
                .child(
                    label(icons::STACK, format!("{}{inside}", a.name))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(p.note(format!(
                    "{} archive, read-only; {} entries",
                    a.index.format.label(),
                    a.index.items.len()
                )))
                .children(buttons)
                .child(
                    p.button(("archive-x", at(side)), icons::X, "Close")
                        .small()
                        .tooltip("Back to the folder (Backspace at the top)")
                        .on_click(p.send(fm(FmMsg::ArchiveClose { id, side }))),
                ),
        )
    }

    fn pane(
        &self,
        p: &P<'_>,
        s: &FileSession,
        d: &FileDraft,
        side: Side,
        scroll: Option<usize>,
    ) -> Div {
        let id = self.id;
        let i = at(side);
        let pane = s.pane(side);
        let t = p.cx.theme();
        let (glyph, title) = match side {
            Side::Remote if !s.host.is_local() => (icons::DISKS, s.host.alias.clone()),
            _ => (icons::DESKTOP, "This computer".to_string()),
        };
        let on = d.active == Some(side);
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        label(glyph, title)
                            .font_weight(FontWeight::SEMIBOLD)
                            // The pane the keys act on.
                            .when(on, |l| l.text_color(rgb(pal(p.cx).blue))),
                    )
                    .when(pane.loading, |h| h.child(Spinner::new())),
            )
            .child(div().w(px(150.)).child(Input::new(&self.filter[i]).small()));
        let list = self.prepared[i].clone();
        let shown = list.as_ref().map_or(0, |l| l.shown.len());
        let body = match (&pane.busy, &list) {
            (Some(b), _) => loading(p, id, b),
            (None, Some(l)) if pane.look.mode == ViewMode::Icons => {
                self.icons_view(side, l, scroll)
            }
            (None, Some(l)) => self.details(p, s, side, l, scroll).into_any_element(),
            (None, None) => div().into_any_element(),
        };
        let sizes = self.me.clone();
        let (down, drop, out, right) = (
            self.me.clone(),
            self.me.clone(),
            self.me.clone(),
            self.me.clone(),
        );
        let accent = t.ring;
        let area = div()
            .id(("list", i))
            .role(Role::List)
            .aria_label(format!("Files {}", pane.path))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(4.))
            .border_1()
            .border_color(if on { t.ring } else { t.border })
            .bg(t.table)
            .track_focus(&self.lists[i])
            .child(
                canvas(
                    move |b, _, cx| {
                        let now = (b.size.width.into(), b.size.height.into());
                        let _ = sizes.update(cx, |f, cx| {
                            if f.room[i] != now {
                                f.room[i] = now;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(body)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                let _ = down.update(cx, |f, cx| {
                    let now = f.core.read(cx).state.drafts.files.get(&f.id);
                    if now.is_some_and(|d| d.active != Some(side)) {
                        f.draft(cx, |d| d.active = Some(side));
                    }
                });
            })
            // Onto the list, not onto a folder in it: the usual copy.
            .can_drop(move |v, _, _| match v.downcast_ref::<Dragged>() {
                Some(g) => g.window == id && g.from != side,
                None => v.is::<ExternalPaths>(),
            })
            .drag_over::<Dragged>(move |s, g, _, _| {
                if g.window == id && g.from != side {
                    s.border_color(accent)
                } else {
                    s
                }
            })
            .on_drop(move |g: &Dragged, w, cx| {
                let _ = drop.update(cx, |f, cx| {
                    f.dropped(g.from, &g.name, side, None, false, w, cx);
                });
            })
            .on_drop(move |g: &ExternalPaths, _, cx| {
                let _ = out.update(cx, |f, cx| f.outside(g, side, None, cx));
            })
            .on_mouse_up(MouseButton::Right, move |_, w, cx| {
                let _ = right.update(cx, |f, cx| f.drop_right(side, None, w, cx));
            });
        let status = div()
            .flex()
            .flex_none()
            .justify_between()
            .gap_2()
            .text_size(px(12.5))
            .text_color(t.muted_foreground)
            .child(
                div()
                    .truncate()
                    .child(pane.status_text(shown, d.selected(side))),
            )
            .children(pane.space.map(|x| {
                div().flex_none().child(format!(
                    "{} free of {}",
                    human_size(x.free),
                    human_size(x.total)
                ))
            }));
        // The mouse's side buttons, over this pane.
        let side_button = |back: bool| p.sends(fm(FmMsg::Go { id, side, back }));
        let (back, forward) = (side_button(true), side_button(false));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                move |_, _, cx| back(cx),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                move |_, _, cx| forward(cx),
            )
            .child(head)
            .children(self.tabs(p, s, side))
            .child(self.navigation(p, s, d, side))
            .child(self.toolbar(p, s, d, side))
            .children(pane.error.as_ref().map(|e| {
                wrap()
                    .child(p.red(e.to_string()))
                    // A favorite that cannot be opened (#249).
                    .children(pane.gone.as_ref().map(|path| {
                        let path = path.clone();
                        p.button(("gone", i), icons::STAR, "Remove from favorites")
                            .small()
                            .on_click(p.send(fm(FmMsg::RemoveFavorite { id, side, path })))
                    }))
            }))
            .children(self.archive_bar(p, s, side))
            .child(area)
            .child(status)
    }

    // ------------------------------------------------------------ the window

    fn top(&self, p: &P<'_>, s: &FileSession, d: &FileDraft) -> Div {
        let id = self.id;
        let state = match (s.status, s.mode) {
            // A failed connect shows its error and Retry below.
            (Status::Connecting, _) if s.error.is_some() => div(),
            (Status::Connecting, _) => wrap().child(Spinner::new()).child("connecting…"),
            (Status::Ready, Mode::Local) => p.note("this computer on both sides"),
            (Status::Ready, Mode::Sftp) => p.note("SFTP"),
            (Status::Ready, Mode::Fallback) => p.amber("no SFTP on the host: copies with scp"),
        };
        let ready = s.status == Status::Ready;
        let check = |name: &'static str, on: bool, set: fn(&mut FileDraft, bool)| {
            Checkbox::new(name)
                .label(name)
                .checked(on)
                .on_click(p.edit(move |d, on: &bool| {
                    if let Some(d) = d.files.get_mut(&id) {
                        set(d, *on);
                    }
                }))
        };
        let toggle = |glyph, name: &'static str, on: bool, set: fn(&mut FileDraft)| {
            p.button(name, glyph, name)
                .small()
                .selected(on)
                .on_click(p.edit(move |d, _: &ClickEvent| {
                    if let Some(d) = d.files.get_mut(&id) {
                        set(d);
                    }
                }))
        };
        let b = |glyph, name: &'static str, tip: &str, m: FmMsg| {
            p.button(name, glyph, name)
                .small()
                .tooltip(tip.to_string())
                .disabled(!ready)
                .on_click(p.send(fm(m)))
        };
        let mut bar = wrap()
            .child(state)
            .child(check("Hidden files", d.show_hidden, |d, on| {
                d.show_hidden = on
            }))
            .child(
                toggle(icons::EYE, "Preview", d.show_preview, |d| {
                    d.show_preview = !d.show_preview;
                })
                .tooltip("A pane showing the selected item; Space: Quick Look"),
            )
            .child(
                toggle(icons::NOT_EQUALS, "Compare", d.compare, |d| {
                    d.compare = !d.compare
                })
                .disabled(!ready)
                .tooltip(
                    "Compare the two folders: mark what is only on one side, newer or of \
                     another size",
                ),
            );
        if d.compare {
            bar = bar.child(check("Hide identical", d.hide_same, |d, on| {
                d.hide_same = on
            }));
        }
        bar = bar
            .child(b(
                icons::SYNC,
                "Synchronize…",
                "Make one folder match the other (or both ways); shows every change first",
                FmMsg::SyncOpen(id),
            ))
            .child(b(
                icons::CODE,
                "Diff",
                "Open a file of each pane side by side in the editor, differing lines marked \
                 (select one file in each pane, or one file whose name is in both)",
                FmMsg::Diff(id),
            ))
            .child(b(
                icons::FUNNEL,
                "Transfer settings…",
                &transfer_summary(&s.opts),
                FmMsg::OptionsOpen(id),
            ));
        bar = self.undo_buttons(p, s, bar);
        match &s.rsync {
            Some(Ok(())) => bar.child(
                check("Use rsync", d.use_rsync, |d, on| d.use_rsync = on)
                    .tooltip("Copies with rsync over this host's SSH login; shows a dry run first"),
            ),
            Some(Err(why)) => bar.child(p.note(format!("rsync: {why}")).text_size(px(12.))),
            None => bar,
        }
    }

    /// Undo and Redo name what they will do (#255).
    fn undo_buttons(&self, p: &P<'_>, s: &FileSession, bar: Div) -> Div {
        let id = self.id;
        if let Some((step, redo)) = &s.undoing {
            let what = if *redo { "Redo" } else { "Undo" };
            return bar
                .child(Spinner::new())
                .child(format!("{what}: {}…", step.label));
        }
        let short = |t: &str| match t.char_indices().nth(31) {
            Some((i, _)) if t.chars().count() > 32 => format!("{}…", &t[..i]),
            _ => t.to_string(),
        };
        let undo = s.undo.last().map(|x| {
            p.button("undo", icons::UNDO, &format!("Undo: {}", short(&x.label)))
                .small()
                .tooltip(format!("Undo: {} (Ctrl+Z)", x.label))
                .on_click(p.send(fm(FmMsg::Undo(id))))
        });
        // Redo only shows after an undo.
        let redo = s.redo.last().map(|x| {
            p.button(
                "redo",
                icons::REFRESH,
                &format!("Redo: {}", short(&x.label)),
            )
            .small()
            .tooltip(format!("Redo: {} (Ctrl+Y)", x.label))
            .on_click(p.send(fm(FmMsg::Redo(id))))
        });
        bar.children(undo).children(redo)
    }

    /// What there is to say above the panes.
    fn notes(&self, p: &P<'_>, s: &FileSession) -> Vec<AnyElement> {
        let id = self.id;
        let mut v = Vec::new();
        let dismiss = |key: &'static str, text: &str| {
            p.button(key, icons::X, text)
                .small()
                .on_click(p.send(fm(FmMsg::DismissErrors(id))))
        };
        if let Some(n) = &s.notice {
            v.push(
                wrap()
                    .child(label(icons::INFO, n.clone()))
                    .child(dismiss("notice-ok", "OK"))
                    .into_any_element(),
            );
        }
        if !s.op_errors.is_empty() {
            v.push(
                wrap()
                    .child(p.red(format!(
                        "{} item(s) could not be changed:",
                        s.op_errors.len()
                    )))
                    .child(dismiss("errors-ok", "Dismiss"))
                    .into_any_element(),
            );
            v.push(
                div()
                    .id("op-errors")
                    .flex_none()
                    .max_h(px(70.))
                    .overflow_y_scroll()
                    .children(
                        s.op_errors
                            .iter()
                            .map(|e| p.mono(e.clone()).text_size(px(12.))),
                    )
                    .into_any_element(),
            );
        }
        v
    }

    /// A line between two parts that is dragged to change their sizes.
    fn handle(&self, edge: Edge) -> Stateful<Div> {
        let me = self.me.clone();
        let base = match edge {
            Edge::Panel => self.panel_h,
            Edge::Preview => self.preview_w,
        };
        let d = div()
            .id(match edge {
                Edge::Panel => "panel-edge",
                Edge::Preview => "preview-edge",
            })
            .flex_none()
            .hover(|s| s.bg(rgb(0x4f86e8)));
        match edge {
            Edge::Panel => d.h(px(5.)).w_full().cursor(CursorStyle::ResizeRow),
            Edge::Preview => d.w(px(5.)).h_full().cursor(CursorStyle::ResizeColumn),
        }
        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
            let from = match edge {
                Edge::Panel => e.position.y,
                Edge::Preview => e.position.x,
            };
            let _ = me.update(cx, |f, cx| {
                f.drag = Some((edge, from, base));
                cx.notify();
            });
        })
    }

    /// Follows a dragged line wherever the mouse goes.
    fn follow(&self) -> impl IntoElement {
        let (me, on) = (self.me.clone(), self.drag.is_some());
        canvas(
            |_, _, _| {},
            move |_, _, w, _| {
                if !on {
                    return;
                }
                let (moving, up) = (me.clone(), me);
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = moving.update(cx, |f, cx| {
                        let Some((edge, from, base)) = f.drag else {
                            return;
                        };
                        match edge {
                            Edge::Panel => {
                                let by: f32 = (from - e.position.y).into();
                                f.panel_h = (base + by).clamp(90.0, 700.0);
                            }
                            Edge::Preview => {
                                let by: f32 = (from - e.position.x).into();
                                f.preview_w = (base + by).clamp(200.0, 900.0);
                            }
                        }
                        cx.notify();
                    });
                });
                w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = up.update(cx, |f, cx| {
                            f.drag = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn preview_pane(&self, p: &P<'_>, s: &FileSession, d: &FileDraft) -> Div {
        let target = d
            .active
            .and_then(|side| Some((side, d.open_target(side).filter(|n| n != PARENT)?)));
        let shown = s.preview.as_ref().filter(|x| {
            target
                .as_ref()
                .is_some_and(|t| t.0 == x.side && t.1 == x.name)
        });
        div()
            .flex_none()
            .w(px(self.preview_w))
            .h_full()
            .pl_1()
            .child(match shown {
                Some(x) => crate::preview::body(p, self, s, x),
                None => p
                    .note("Select a file or folder to see it here.")
                    .into_any_element(),
            })
    }
}

impl Render for Fm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = self.prepare(cx);
        let core = self.core.clone();
        let p = P::new(&core, cx);
        let page = div()
            .id(("files", self.id as usize))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap_1()
            .track_focus(&self.focus);
        let (Some(s), Some(d)) = (session(p.m, self.id), p.d.files.get(&self.id)) else {
            return page;
        };
        let page = page.child(self.follow()).child(self.top(&p, s, d));
        let mid = if let Some(e) = &s.error {
            div().flex_1().child(p.red(e.to_string())).child(
                p.button("retry", icons::REFRESH, "Retry")
                    .on_click(p.send(fm(FmMsg::Retry(self.id)))),
            )
        } else if s.status != Status::Ready {
            div().flex_1().child(Spinner::new())
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap_2()
                .child(self.pane(&p, s, d, Side::Local, scroll[0]))
                .child(self.pane(&p, s, d, Side::Remote, scroll[1]))
                .when(d.show_preview, |m| {
                    m.child(self.handle(Edge::Preview))
                        .child(self.preview_pane(&p, s, d))
                })
        };
        page.children(self.notes(&p, s))
            .child(mid)
            .child(self.handle(Edge::Panel))
            .child(
                div()
                    .flex_none()
                    .h(px(self.panel_h))
                    // In a small window the lists keep most of the height.
                    .max_h(relative(0.45))
                    .child(crate::files_panel::panel(&p, self, s, d)),
            )
    }
}

// ------------------------------------------------------------------- parts

/// How the names of a pane look: hidden and cut ones faded, compared ones in
/// the colour of their mark.
struct NamesLook {
    side: Side,
    ci: bool,
    local: bool,
    path: String,
    cut: BTreeSet<String>,
    marks: Option<Rc<Marks>>,
}

impl NamesLook {
    fn mark(&self, e: &Entry) -> Option<Diff> {
        let m = self.marks.as_ref()?;
        m.get(&compare::key(&e.name, self.ci)).copied()
    }

    fn faded(&self, e: &Entry) -> bool {
        e.hidden
            || (!self.cut.is_empty() && self.cut.contains(&join(self.local, &self.path, &e.name)))
    }

    fn color(&self, p: &P<'_>, e: &Entry) -> Option<Hsla> {
        match self.mark(e) {
            Some(m) => Some(rgb(mark_style(p, m, self.side).1).into()),
            None => self.faded(e).then(|| p.weak()),
        }
    }

    fn name(&self, p: &P<'_>, e: &Entry) -> Stateful<Div> {
        let mark = self.mark(e);
        let dot = mark.map(|m| mark_style(p, m, self.side));
        let l = label(file_list::icon(e), e.name.clone()).min_w_0();
        let color = self.color(p, e);
        div()
            .id("name")
            .flex()
            .items_center()
            .gap_1()
            .when_some(color, |d, c| d.text_color(c))
            .children(dot.map(|(g, _)| icon(g).text_size(px(11.))))
            .child(l)
            .when_some(mark, |d, m| {
                d.tooltip(move |w, cx| Tooltip::new(m.title()).build(w, cx))
            })
    }
}

/// Marker and colour of a compared entry (#131), seen from `side`.
fn mark_style(p: &P<'_>, m: Diff, side: Side) -> (&'static str, u32) {
    let c = pal(p.cx);
    let here = match m {
        Diff::OnlyLeft | Diff::NewerLeft => side == Side::Local,
        Diff::OnlyRight | Diff::NewerRight => side == Side::Remote,
        _ => false,
    };
    match m {
        Diff::Same => (icons::EQUALS, c.grey),
        Diff::OnlyLeft | Diff::OnlyRight if here => (icons::PLUS, c.green),
        Diff::NewerLeft | Diff::NewerRight if here => (icons::CARET_UP, c.blue),
        Diff::Different => (icons::NOT_EQUALS, c.amber),
        _ => (icons::CARET_DOWN, c.grey),
    }
}

fn group_title(g: &file_list::Group) -> Div {
    let caret = if g.folded {
        icons::CARET_RIGHT
    } else {
        icons::CARET_DOWN
    };
    label(caret, format!("{} ({})", g.title, g.count)).font_weight(FontWeight::SEMIBOLD)
}

/// Width and height of a file in the icons view.
fn tile(look: &Look) -> (f32, f32) {
    let n = f32::from(look.icon);
    (n + 24.0, n + 46.0)
}

fn has_up(s: &FileSession, side: Side) -> bool {
    let p = s.pane(side);
    p.archive.is_some()
        || (p.path != "/" && !(side == Side::Local && local_parent(&p.path).is_none()))
}

/// RGBA pixels as a picture of the window (which wants BGRA).
fn picture(w: u32, h: u32, rgba: &[u8]) -> Option<Arc<RenderImage>> {
    let mut px = rgba.to_vec();
    for c in px.as_chunks_mut::<4>().0 {
        c.swap(0, 2);
    }
    let img = image::RgbaImage::from_raw(w, h, px)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

/// Enter or double-click: a folder opens in the pane, a file in the editor.
fn open_entry(s: &FileSession, side: Side, e: &Entry) -> Option<FmMsg> {
    let (id, name) = (s.id, e.name.clone());
    if e.is_dir() {
        Some(FmMsg::Enter { id, side, name })
    } else if s.pane(side).archive.is_some() {
        // Inside an archive files are extracted, not opened.
        None
    } else if e.kind == EntryKind::File && archive::looks_like(&e.name) {
        Some(FmMsg::ArchiveOpen { id, side, name })
    } else if e.kind != EntryKind::Other {
        let msg = EdMsg::Open { side, name };
        Some(FmMsg::Editor { id, msg })
    } else {
        None
    }
}

fn extract_to(s: &FileSession, side: Side) -> [(&'static str, String, ExtractTo); 3] {
    let to = other(side);
    let name = if side == Side::Local { "right" } else { "left" };
    let folder = ExtractTo::Folder(to, s.pane(to).path.clone());
    [
        (
            icons::ARROW_LINE_DOWN,
            "Extract here".into(),
            ExtractTo::Here,
        ),
        (
            icons::ARROW_RIGHT,
            format!("Extract to the {name} pane"),
            folder,
        ),
        (icons::FOLDER_OPEN, "Extract to…".into(), ExtractTo::Pick),
    ]
}

/// Colour of an operation's button (#76); `None` = neutral.
fn op_act(op: OpKind) -> Option<Act> {
    match op {
        OpKind::NewFolder | OpKind::NewFile => Some(Act::Add),
        OpKind::Edit | OpKind::Rename => Some(Act::Edit),
        OpKind::Delete => Some(Act::Danger),
        _ => None,
    }
}

/// The operations of one pane: icon, name, hint.
fn ops_for(side: Side) -> Vec<(OpKind, &'static str, &'static str, &'static str)> {
    let mut v = vec![
        (
            OpKind::Edit,
            icons::CODE,
            "Edit",
            "Open in the editor (F4, or double-click)",
        ),
        (OpKind::NewFolder, icons::PLUS, "Folder", "New folder (F7)"),
        (OpKind::NewFile, icons::PLUS, "File", "New empty file"),
        (
            OpKind::Rename,
            icons::EDIT,
            "Rename",
            "Rename (F2); several items by rule",
        ),
        (
            OpKind::Delete,
            icons::TRASH,
            "Delete",
            "Delete the selected items (Del); Shift+Del: for good",
        ),
        (
            OpKind::Properties,
            icons::INFO,
            "Properties",
            "Size, dates, permissions, owner (Alt+Enter)",
        ),
    ];
    if side == Side::Remote {
        v.push((
            OpKind::Permissions,
            icons::LOCK,
            "Permissions",
            "Change permissions (chmod)",
        ));
    }
    v
}

/// A pane while an archive is worked on (#258).
fn loading(p: &P<'_>, id: u64, b: &telepad_app::files::Busy) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(b.what.clone()),
        )
        .map(|d| match b.total.filter(|t| *t > 0) {
            Some(t) => {
                let text = format!("{} of {}", human_size(b.done), human_size(t));
                let bar = progress(p, b.done as f32 / t as f32, text);
                d.child(div().w(px(280.)).child(bar))
            }
            None => d
                .child(Spinner::new())
                .when(b.done > 0, |d| d.child(p.note(human_size(b.done)))),
        })
        .child(
            p.button("busy-stop", icons::STOP, "Cancel")
                .on_click(p.send(fm(FmMsg::ArchiveCancel { id }))),
        )
        .child(
            p.note("The rest of Telepad can be used meanwhile.")
                .text_size(px(12.)),
        )
        .into_any_element()
}

/// A bar filled to `part`, with a text over it.
pub fn progress(p: &P<'_>, part: f32, text: String) -> Div {
    let t = p.cx.theme();
    div()
        .relative()
        .h(px(20.))
        .w_full()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(t.secondary)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(part.clamp(0.0, 1.0)))
                .bg(rgb(pal(p.cx).bar[3])),
        )
        .child(
            div()
                .relative()
                .size_full()
                .px_2()
                .flex()
                .items_center()
                .text_size(px(12.))
                .child(div().truncate().child(text)),
        )
}

pub fn transfer_summary(o: &TransferOptions) -> String {
    let mut v = vec![format!("Mode: {}", o.mode.title())];
    if o.newer_only {
        v.push("new and updated files only".into());
    }
    if !o.exclude.is_empty() {
        v.push(format!("excluded: {}", o.exclude.join(", ")));
    }
    v.join(" · ")
}
