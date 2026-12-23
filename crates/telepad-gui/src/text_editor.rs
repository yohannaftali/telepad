//! The text editor (#64, #205): tabs, find / replace / go to line, status
//! bar, side by side compare. One [`Ed`] per editor window; the same view
//! edits a stack's compose file and the configuration's JSON.
//!
//! The drafts hold the text, as everywhere; an `Ed` keeps what only the
//! window knows: cursor, undo history, the find bar, a half typed shortcut.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::input as base;
use gpui_kit::base::input::{
    EditorState, HighlightStyleResolver, InputEdit, InputEvent, InputHighlighter, LineDecoration,
    LineDecorationProvider, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope,
    TabSize,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{GutterStyle, Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::db::{DbId, DbMsg};
use telepad_app::editor::{
    Answer, Bar, EdDraft, EdMsg, EdTab, EdView, OpenMode, TabState, Unsaved, indent_allowed,
};
use telepad_app::files::{FileSession, FmMsg, Side};
use telepad_app::portainer::EditorId;
use telepad_app::workspace::Win;
use telepad_app::{Drafts, Model, Msg, State};
use telepad_core::db::human_size;
use telepad_core::files::markup::{self, Block, has_preview};
use telepad_core::files::syntax::{self, Lang, Tok};
use telepad_core::files::text::{self, Charset, FindOpts, Indent};
use telepad_core::files::{compare, time_text};

use crate::core::Core;
use crate::formula::Formulas;
use crate::icons::{self, label};
use crate::keymap::{self, Cmd, Press, Stroke};
use crate::markup::{Blocks, new_list, sheet, swap};
use crate::menu::{self, Item};
use crate::schemes::{self, Scheme};
use crate::table::{Col, Table};
use crate::theme::{HOVER, Ink, pal, palette};
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, Edge, Framed, P, tool, wrap};

/// Larger texts are shown without colours (fast enough to type in).
const COLOUR_LIMIT: usize = 2 * 1024 * 1024;
/// More matches than this are found and counted, but not marked.
const MARKS_MAX: usize = 5_000;
/// The preview is made again when typing rests this long.
const TYPING_RESTS: Duration = Duration::from_millis(200);
/// Neither half of Side by side gets narrower (logical pixels).
const HALF_MIN: f32 = 240.0;
/// Width of the line between the halves ([`Edge`]).
const EDGE: f32 = 5.0;

/// The text an [`Ed`] works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The editor of a file window.
    Files(u64),
    /// A Portainer stack's compose file.
    Stack(EditorId),
    /// The configuration as JSON.
    Json,
    /// A query of a database window.
    Query(DbId, usize),
}

impl Kind {
    fn text(self, s: &State, tab: u64) -> Option<&String> {
        match self {
            Kind::Files(id) => s.drafts.files.get(&id)?.editor.texts.get(&tab),
            Kind::Stack(id) => Some(&s.drafts.pt.editors.get(&id)?.file),
            Kind::Json => Some(&s.drafts.config.json),
            Kind::Query(id, n) => s.drafts.db.get(&id)?.queries.get(n),
        }
    }

    fn set(self, d: &mut Drafts, tab: u64, text: String) {
        match self {
            Kind::Files(id) => {
                if let Some(f) = d.files.get_mut(&id) {
                    f.editor.texts.insert(tab, text);
                }
            }
            Kind::Stack(id) => {
                if let Some(e) = d.pt.editors.get_mut(&id) {
                    e.file = text;
                }
            }
            Kind::Json => d.config.json = text,
            Kind::Query(id, n) => {
                if let Some(x) = d.db.get_mut(&id) {
                    if x.queries.len() <= n {
                        x.queries.resize(n + 1, String::new());
                    }
                    x.queries[n] = text;
                }
            }
        }
    }

    fn alive(self, m: &Model) -> bool {
        match self {
            Kind::Files(id) => m
                .files
                .iter()
                .any(|s| s.id == id && !s.editor.tabs.is_empty()),
            Kind::Stack(id) => m.pt_editors.iter().any(|e| e.id == id),
            Kind::Json => m.ws.is_open(Win::Config),
            Kind::Query(id, n) => m.db.iter().any(|s| s.id == id && n < s.queries.len()),
        }
    }

    fn win(self) -> Win {
        match self {
            Kind::Files(id) => Win::Editor(id),
            Kind::Stack(id) => Win::PtStack(id),
            Kind::Json => Win::Config,
            Kind::Query(id, _) => Win::Db(id),
        }
    }

    /// The texts to keep: tab, language, indentation (`None` = the view's own).
    fn tabs(self, s: &State) -> Vec<(u64, Lang, Option<Indent>)> {
        match self {
            Kind::Files(id) => session(&s.model, id)
                .into_iter()
                .flat_map(|f| &f.editor.tabs)
                .filter(|t| t.state == TabState::Ready)
                .map(|t| (t.id, t.lang, Some(t.indent)))
                .collect(),
            Kind::Stack(_) => vec![(0, Lang::Yaml, None)],
            Kind::Json => vec![(0, Lang::Json, None)],
            Kind::Query(..) => vec![(0, Lang::Sql, None)],
        }
    }
}

fn session(m: &Model, id: u64) -> Option<&FileSession> {
    m.files.iter().find(|s| s.id == id)
}

fn place(s: &FileSession, side: Side) -> String {
    match side {
        Side::Remote if !s.host.is_local() => s.host.alias.to_string(),
        _ => "this computer".into(),
    }
}

/// First source line on screen in the code and in the preview, and what
/// scrolls the code (tests).
#[cfg(test)]
pub fn places(win: u64, cx: &App) -> (f64, f64) {
    let ed = cx.global::<Eds>().0[&Kind::Files(win)].read(cx);
    let t = ed.tab().expect("a tab");
    let i = t.input.read(cx);
    let h = i.line_height().map_or(1.0, |h| f64::from(f32::from(h)));
    (-i.scroll_y_f64() / h, t.sheet.line())
}

/// Scrolls one half as the mouse does (tests).
#[cfg(test)]
pub fn scroll_half(win: u64, preview: bool, line: usize, cx: &mut App) {
    let ed = cx.global::<Eds>().0[&Kind::Files(win)].clone();
    ed.update(cx, |ed, cx| {
        ed.on_sheet = preview;
        let t = ed.tab().expect("a tab");
        if preview {
            t.sheet.go_to(line as f64);
        } else {
            t.input.update(cx, |i, cx| {
                let h = i.line_height().map_or(1.0, |h| f64::from(f32::from(h)));
                i.set_scroll_y_f64(-(line as f64) * h, cx);
            });
        }
        cx.notify();
    });
}

/// Every open editor. Kept outside the windows: one that is minimized or
/// behind a tab keeps its cursor and undo history.
#[derive(Default)]
struct Eds(HashMap<Kind, Entity<Ed>>);

impl Global for Eds {}

/// The editor window of a file window.
pub fn page(p: &P<'_>, id: u64) -> AnyElement {
    view(p, Kind::Files(id), true)
}

/// The editor of any text; `editable` = false shows it only.
pub fn view(p: &P<'_>, kind: Kind, editable: bool) -> AnyElement {
    Host {
        core: p.core.clone(),
        kind,
        editable,
    }
    .into_any_element()
}

/// Runs the SQL of a query's editor, as its keys do.
pub fn run_sql(kind: Kind, one: bool, cx: &mut App) {
    let ed = cx.try_global::<Eds>().and_then(|e| e.0.get(&kind)).cloned();
    if let Some(ed) = ed {
        ed.update(cx, |e, cx| e.run_sql(one, cx));
    }
}

#[derive(IntoElement)]
struct Host {
    core: Entity<Core>,
    kind: Kind,
    editable: bool,
}

impl RenderOnce for Host {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let known = cx.default_global::<Eds>().0.get(&self.kind).cloned();
        let ed = known.unwrap_or_else(|| {
            let ed = cx.new(|cx| Ed::new(self.core, self.kind, window, cx));
            cx.default_global::<Eds>().0.insert(self.kind, ed.clone());
            ed
        });
        ed.update(cx, |e, _| e.editable = self.editable);
        div().size_full().child(ed)
    }
}

// -------------------------------------------------------------- highlighting

struct Colours {
    lang: Lang,
    spans: Vec<(Range<usize>, Tok)>,
}

impl InputHighlighter for Colours {
    fn language(&self) -> SharedString {
        self.lang.name().into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.spans = if self.lang == Lang::Plain || text.len() > COLOUR_LIMIT {
            Vec::new()
        } else {
            syntax::highlight(self.lang, &text.to_string())
        };
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        // Everything is read again: only the last text matters.
        if let Some((_, text)) = edits.last() {
            self.update(None, text, folding, window, cx);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        colours: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        cover(&self.spans, range)
            .into_iter()
            .map(|(r, t)| {
                let style = t.and_then(|t| colours.style(schemes::tok_name(t)));
                (r, style.unwrap_or_default())
            })
            .collect()
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<base::FoldRange> {
        Vec::new()
    }
}

/// The spans inside `range`, with what no span covers in between.
fn cover(spans: &[(Range<usize>, Tok)], range: &Range<usize>) -> Vec<(Range<usize>, Option<Tok>)> {
    let mut out = Vec::new();
    let mut at = range.start;
    let first = spans.partition_point(|(r, _)| r.end <= range.start);
    for (r, t) in &spans[first..] {
        if r.start >= range.end {
            break;
        }
        let (a, b) = (r.start.max(at), r.end.min(range.end));
        if a >= b {
            continue;
        }
        if a > at {
            out.push((at..a, None));
        }
        out.push((a..b, Some(*t)));
        at = b;
    }
    if at < range.end {
        out.push((at..range.end, None));
    }
    out
}

/// The lines of one side of a compare that the other does not have (#135).
#[derive(Default)]
struct Marks {
    lines: Vec<bool>,
    added: bool,
    /// The editor's colours are dark ones.
    dark: bool,
}

struct LineMarks(Rc<RefCell<Marks>>);

/// Line background and sign of an added or a deleted line.
fn mark_colours(added: bool, dark: bool) -> (Ink, Ink) {
    let c = palette(dark);
    if added {
        (c.added_line, c.added_sign)
    } else {
        (c.removed_line, c.removed_sign)
    }
}

impl LineDecorationProvider for LineMarks {
    fn line_decorations(&self, rows: Range<usize>, _: &App) -> Vec<LineDecoration> {
        let m = self.0.borrow();
        let (bg, sign) = mark_colours(m.added, m.dark);
        let icon = if m.added {
            "mark-added.svg"
        } else {
            "mark-deleted.svg"
        };
        rows.filter(|r| m.lines.get(*r).copied().unwrap_or(false))
            .map(|r| {
                LineDecoration::new(r)
                    .with_background(bg.into())
                    .with_gutter_icon(icon, sign.into())
            })
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        !self.0.borrow().lines.is_empty()
    }
}

// -------------------------------------------------------------------- state

struct Tab {
    input: Entity<EditorState>,
    /// The draft's text as last seen or written.
    last: String,
    version: u64,
    lang: Lang,
    indent: Indent,
    found: RangeDecorationCollection,
    marks: Rc<RefCell<Marks>>,
    /// Selection as last drawn.
    seen: (Range<usize>, usize),
    /// Compare: the last vertical offset, and whether the next change of it
    /// was asked for by the other side.
    offset: f64,
    follows: bool,
    /// Code, Preview or Side by side, as last drawn (#327).
    view: EdView,
    sheet: Sheet,
    _subs: [Subscription; 2],
}

/// The preview of a tab (#327).
struct Sheet {
    list: ListState,
    blocks: Blocks,
    /// The text version it shows, and the one being read.
    shows: Option<u64>,
    reads: Option<(u64, Lang)>,
    /// Lines of the text it shows.
    lines: usize,
    /// Why there is no preview.
    error: Option<String>,
    /// Goes to the place of the code once it is there.
    align: bool,
    /// Where it was scrolled to when last drawn.
    at: (usize, f32),
    task: Option<Task<()>>,
}

impl Sheet {
    fn new() -> Self {
        Sheet {
            list: new_list(),
            blocks: Blocks::default(),
            shows: None,
            reads: None,
            lines: 0,
            error: None,
            align: false,
            at: (0, 0.0),
            task: None,
        }
    }

    fn top(&self) -> (usize, f32) {
        let top = self.list.logical_scroll_top();
        (top.item_ix, top.offset_in_item.into())
    }

    fn height(&self, block: usize) -> f32 {
        let b = self.list.bounds_for_item(block);
        b.map_or(0.0, |b| b.size.height.into())
    }

    /// The source line at the top, with its fraction.
    fn line(&self) -> f64 {
        let (i, y) = self.top();
        let h = self.height(i);
        let part = if h > 0.0 { y / h } else { 0.0 };
        markup::line_at(&self.blocks, i, part, self.lines)
    }

    fn go_to(&self, line: f64) {
        let (i, part) = markup::block_at(&self.blocks, line, self.lines);
        self.list.scroll_to(ListOffset {
            item_ix: i,
            offset_in_item: px(self.height(i) * part),
        });
    }
}

/// Which dialog of the editor itself is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Encoding { save: bool },
    Size,
    Help,
}

/// What the marked matches belong to: tab, version, text, options, the match
/// the cursor is on.
type FindKey = (u64, u64, String, FindOpts, Option<usize>);

pub struct Ed {
    core: Entity<Core>,
    me: WeakEntity<Ed>,
    window: AnyWindowHandle,
    kind: Kind,
    editable: bool,
    focus: FocusHandle,
    tabs: HashMap<u64, Tab>,
    /// The tab shown (the left one of a compare).
    shown: u64,
    bar: Bar,
    find: Entity<InputState>,
    replace: Entity<InputState>,
    goto: Entity<InputState>,
    query: String,
    opts: FindOpts,
    matches: Result<Vec<Range<usize>>, String>,
    counted: Option<FindKey>,
    replaced: Option<usize>,
    pending: Vec<Stroke>,
    /// The end of the selection that stays (Emacs, nano).
    mark: Option<usize>,
    ask: Option<Ask>,
    search: String,
    compared: Option<(u64, u64)>,
    /// Side by side (#327): the code's share of the width, the width there
    /// is, and whether the mouse was last over the preview: the half in use
    /// scrolls the other one.
    share: f32,
    room: f32,
    on_sheet: bool,
    _subs: Vec<Subscription>,
}

impl Ed {
    fn new(core: Entity<Core>, kind: Kind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |hint: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        };
        let (find, replace, goto) = (
            field("Find", cx),
            field("Replace with", cx),
            field("Line", cx),
        );
        let me = cx.weak_entity();
        let keys = cx.intercept_keystrokes({
            let me = me.clone();
            move |e, window, cx| {
                let taken = me.update(cx, |ed, cx| ed.key(&e.keystroke, window, cx));
                if taken.unwrap_or(false) {
                    cx.stop_propagation();
                }
            }
        });
        let subs = vec![
            keys,
            cx.observe_in(&core, window, |ed, _, window, cx| {
                // Drawn again with its page (`desk::PageView`, #296): a
                // notify here would draw it at once even while unfocused.
                ed.sync(window, cx);
            }),
            cx.subscribe_in(&find, window, |ed, input, e, window, cx| match e {
                InputEvent::Change => {
                    ed.query = input.read(cx).value().to_string();
                    ed.replaced = None;
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => ed.step(!shift, window, cx),
                _ => {}
            }),
            cx.subscribe_in(&replace, window, |ed, _, e, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    ed.replace_one(window, cx);
                }
            }),
            cx.subscribe_in(&goto, window, |ed, _, e, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    ed.go(window, cx);
                }
            }),
        ];
        let mut ed = Self {
            core,
            me,
            window: window.window_handle(),
            kind,
            editable: true,
            focus: cx.focus_handle(),
            tabs: HashMap::new(),
            shown: 0,
            bar: Bar::None,
            find,
            replace,
            goto,
            query: String::new(),
            opts: FindOpts::default(),
            matches: Ok(Vec::new()),
            counted: None,
            replaced: None,
            pending: Vec::new(),
            mark: None,
            ask: None,
            search: String::new(),
            compared: None,
            share: 0.5,
            room: 0.0,
            on_sheet: false,
            _subs: subs,
        };
        ed.sync(window, cx);
        ed
    }

    /// The window follows the model: tabs come and go, a text is loaded again
    /// or converted.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let s = &core.read(cx).state;
        if !self.kind.alive(&s.model) {
            let kind = self.kind;
            cx.defer(move |cx| {
                cx.default_global::<Eds>().0.remove(&kind);
            });
            return;
        }
        let want = self.kind.tabs(s);
        let news: Vec<(u64, Lang, Option<Indent>, Option<String>)> = want
            .into_iter()
            .map(|(id, lang, indent)| {
                let text = self.kind.text(s, id);
                let same = self.tabs.get(&id).is_some_and(|t| Some(&t.last) == text);
                let text = (!same).then(|| text.cloned().unwrap_or_default());
                (id, lang, indent, text)
            })
            .collect();
        let mut shown = 0;
        let mut insert = None;
        if let Kind::Files(id) = self.kind
            && let Some(f) = session(&s.model, id)
        {
            let e = &f.editor;
            shown = e.active.or(e.tabs.first().map(|t| t.id)).unwrap_or(0);
            insert = s
                .drafts
                .files
                .get(&id)
                .and_then(|d| d.editor.insert.clone());
        }
        let views: Vec<(u64, EdView)> = match self.kind {
            Kind::Files(id) => session(&s.model, id)
                .into_iter()
                .flat_map(|f| f.editor.tabs.iter().map(|t| (t.id, t.view)))
                .collect(),
            _ => Vec::new(),
        };
        let front = s.model.ws.focused == Some(self.kind.win());
        self.tabs.retain(|id, _| news.iter().any(|n| n.0 == *id));
        for (id, lang, indent, text) in news {
            self.take(id, lang, indent, text, window, cx);
        }
        for (id, view) in views {
            self.look(id, view, window, cx);
        }
        // Insert a file (#205): its text at the cursor.
        if let (Kind::Files(id), Some((tab, text))) = (self.kind, insert)
            && let Some(t) = self.tabs.get(&tab)
        {
            t.input.update(cx, |i, cx| i.replace(text, window, cx));
            core.update(cx, |c, cx| {
                if let Some(d) = c.state.drafts.files.get_mut(&id) {
                    d.editor.insert = None;
                }
                cx.notify();
            });
            self.typed(tab, cx);
        }
        if self.shown != shown || (self.tabs.contains_key(&shown) && self.counted.is_none()) {
            let first = self.counted.is_none();
            self.shown = shown;
            self.mark = None;
            self.counted = None;
            // The tab that comes up takes the keyboard.
            if front
                && matches!(self.kind, Kind::Files(_))
                && (first || self.focus.contains_focused(window, cx))
            {
                self.focus_page(window, cx);
            }
        }
    }

    /// The keyboard to the text, or to the page when only the preview shows.
    fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tab() {
            Some(_) if !self.code_shown() => self.focus.focus(window, cx),
            Some(t) => t.input.read(cx).focus_handle(cx).clone().focus(window, cx),
            None => {}
        }
    }

    // -------------------------------------------------------------- preview

    /// A tab shows its code, its preview or both (#327).
    fn look(&mut self, id: u64, view: EdView, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let was = std::mem::replace(&mut t.view, view);
        if was != view {
            t.sheet.align |= was == EdView::Code;
            if id == self.shown {
                if view == EdView::Preview {
                    self.bar = Bar::None;
                    self.mark = None;
                }
                // The text that had the keyboard may be off the page already.
                let text = self
                    .tab()
                    .map(|t| t.input.read(cx).focus_handle(cx).clone());
                if self.focus.contains_focused(window, cx)
                    || text.is_some_and(|t| t.is_focused(window))
                {
                    self.focus_page(window, cx);
                }
            }
        }
        self.read_sheet(id, cx);
    }

    fn code_shown(&self) -> bool {
        self.compared.is_some() || self.tab().is_none_or(|t| t.view != EdView::Preview)
    }

    /// Makes the preview of a tab again if its text is a newer one: away
    /// from the window's thread, while typing only once it rests.
    fn read_sheet(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let version = t.version;
        if t.view == EdView::Code || t.sheet.reads == Some((version, t.lang)) {
            return;
        }
        let lang = t.lang;
        t.sheet.reads = Some((version, lang));
        let formulas = cx.try_global::<Formulas>().cloned();
        let first = t.sheet.shows.is_none();
        t.sheet.task = Some(cx.spawn(async move |me, cx| {
            if !first {
                cx.background_executor().timer(TYPING_RESTS).await;
            }
            let text = me.read_with(cx, |ed, _| ed.tabs.get(&id).map(|t| t.last.clone()));
            let Ok(Some(text)) = text else { return };
            let read = cx.background_executor().spawn(async move {
                let blocks = telepad_core::caught(|| Ok(markup::blocks(lang, &text)));
                if let (Some(f), Ok(b)) = (formulas, &blocks) {
                    f.ahead(b);
                }
                (blocks, text::line_count(&text))
            });
            let (blocks, lines) = read.await;
            let _ = me.update(cx, |ed, cx| ed.show_sheet(id, version, blocks, lines, cx));
        }));
    }

    fn show_sheet(
        &mut self,
        id: u64,
        version: u64,
        blocks: Result<Vec<Block>, String>,
        lines: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let s = &mut t.sheet;
        let blocks = match blocks {
            Ok(b) => b,
            Err(e) => {
                (s.error, s.shows) = (Some(e), Some(version));
                cx.notify();
                return;
            }
        };
        s.error = None;
        swap(&s.list, &s.blocks, &blocks);
        (s.blocks, s.lines, s.shows) = (Arc::new(blocks), lines, Some(version));
        if std::mem::take(&mut s.align) {
            self.scroll_sheet(id, cx);
        }
        cx.notify();
    }

    /// The preview goes to where the code is.
    fn scroll_sheet(&self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get(&id) else { return };
        let i = t.input.read(cx);
        if let Some(h) = i.line_height() {
            let line = -i.scroll_y_f64() / f64::from(f32::from(h));
            t.sheet.go_to(line);
            cx.notify();
        }
    }

    fn synced(&self, cx: &App) -> bool {
        let Kind::Files(win) = self.kind else {
            return false;
        };
        let d = self.core.read(cx).state.drafts.files.get(&win);
        d.is_some_and(|d| !d.editor.no_sync_scroll)
    }

    /// Both halves were drawn: the one the user scrolled takes the other
    /// one along.
    fn sheet_drawn(&mut self, id: u64, cx: &mut Context<Self>) {
        self.moved(id, cx);
        let leads = self.on_sheet && self.synced(cx);
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let at = t.sheet.top();
        if std::mem::replace(&mut t.sheet.at, at) == at || !leads || t.view != EdView::Split {
            return;
        }
        let line = t.sheet.line();
        t.input.update(cx, |i, cx| {
            if let Some(h) = i.line_height() {
                i.set_scroll_y_f64(-line * f64::from(f32::from(h)), cx);
            }
        });
    }

    /// Keys that move a preview shown alone.
    fn sheet_key(&self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.tab() else { return false };
        let list = &t.sheet.list;
        let page = list.viewport_bounds().size.height;
        match key {
            "up" => list.scroll_by(px(-40.)),
            "down" => list.scroll_by(px(40.)),
            "pageup" => list.scroll_by(-page * 0.9),
            "pagedown" | "space" => list.scroll_by(page * 0.9),
            "home" => list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            }),
            "end" => list.scroll_to_end(),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The text of a tab in the view chosen for it.
    fn halves(&self, p: &P<'_>, win: u64, t: &EdTab) -> Div {
        let page = div().size_full().relative();
        let mine = self.tabs.get(&t.id).filter(|_| t.state == TabState::Ready);
        let Some(mine) = mine.filter(|_| t.view != EdView::Code) else {
            return page.child(self.body(p, win, t));
        };
        let (me, id) = (self.me.clone(), t.id);
        let drawn = canvas(
            |_, _, _| {},
            move |here, _, window, cx| {
                // The wheel says which half is in use, even if the mouse did
                // not move since the last key.
                let ed = me.clone();
                window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        let on = here.contains(&e.position);
                        let _ = ed.update(cx, |ed, _| ed.on_sheet = on);
                    }
                });
                let me = me.clone();
                cx.defer(move |cx| {
                    let _ = me.update(cx, |ed, cx| ed.sheet_drawn(id, cx));
                });
            },
        )
        .absolute()
        .inset_0();
        let sheet = if let Some(e) = &mine.sheet.error {
            p.danger(format!("No preview: {e}"))
                .p_2()
                .into_any_element()
        } else if mine.sheet.shows.is_none() {
            wrap()
                .p_2()
                .child(Spinner::new())
                .child("Making the preview…")
                .into_any_element()
        } else {
            sheet(&self.core, &mine.sheet.list, &mine.sheet.blocks, p.cx)
                .p_2()
                .into_any_element()
        };
        let sheet = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(t.lang == Lang::Latex, |d| {
                d.child(
                    div()
                        .px_2()
                        .pt_1()
                        .child(p.note("Simplified view, not the printed page.")),
                )
            })
            .child(div().flex_1().min_h_0().child(sheet))
            .child(drawn);
        if t.view == EdView::Preview {
            return page.child(sheet);
        }
        let me = self.me.clone();
        let measure = canvas(
            move |b, _, cx| {
                let w: f32 = b.size.width.into();
                let _ = me.update(cx, |ed, cx| {
                    if (ed.room - w).abs() > 0.5 {
                        ed.room = w;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let Some(code_w) = code_width(self.share, self.room) else {
            return page
                .flex()
                .flex_col()
                .child(measure)
                .child(p.note("Too narrow for both: only the code is shown."))
                .child(div().flex_1().min_h_0().child(self.body(p, win, t)));
        };
        let over = |on: bool| {
            let me = self.me.clone();
            move |_: &MouseMoveEvent, _: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |ed, _| ed.on_sheet = on);
            }
        };
        let me = self.me.clone();
        let edge = Edge::new(
            "halves-edge",
            false,
            code_w,
            HALF_MIN..(self.room - HALF_MIN - EDGE).max(HALF_MIN),
            move |w, cx| {
                let _ = me.update(cx, |ed, cx| {
                    ed.share = w / ed.room.max(1.0);
                    cx.notify();
                });
            },
        )
        .before();
        page.flex()
            .child(measure)
            .child(
                div()
                    .id("code-half")
                    .flex_none()
                    .w(px(code_w))
                    .h_full()
                    .on_mouse_move(over(false))
                    .child(self.body(p, win, t)),
            )
            .child(edge)
            .child(
                div()
                    .id("preview-half")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .on_mouse_move(over(true))
                    .child(sheet),
            )
    }

    /// Code, Preview, Side by side: three buttons as one.
    fn view_switch(&self, p: &P<'_>, win: u64, t: &EdTab) -> Div {
        let keys = keymap::keys_of(self.profile(p.cx), Cmd::Preview);
        let one = |id, glyph, name: &str, view: EdView, tip: String| {
            Button::new(id)
                .map(|b| {
                    if t.view == view {
                        b.primary()
                    } else {
                        b.ghost()
                    }
                })
                .small()
                .accessibility_label(format!("View: {name}"))
                .child(label(glyph, name.to_string()))
                .tooltip(tip)
                .selected(t.view == view)
                .on_click(p.send(ed_msg(win, EdMsg::SetView(t.id, view))))
        };
        div()
            .flex()
            .flex_none()
            .framed(4., p.cx.theme())
            .child(one(
                "view-code",
                icons::CODE,
                "Code",
                EdView::Code,
                format!("The text of the file ({keys})"),
            ))
            .child(one(
                "view-preview",
                icons::EYE,
                "Preview",
                EdView::Preview,
                format!("Formatted, with changes not saved yet ({keys}); links are not opened"),
            ))
            .child(one(
                "view-split",
                icons::COLUMNS,
                "Side by side",
                EdView::Split,
                "Code on the left, preview on the right".into(),
            ))
    }

    /// One tab as the model has it now; `text` when it changed elsewhere.
    fn take(
        &mut self,
        id: u64,
        lang: Lang,
        indent: Option<Indent>,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.tabs.get_mut(&id) {
            let files = matches!(self.kind, Kind::Files(_));
            if files && t.lang != lang {
                t.lang = lang;
                t.input
                    .update(cx, |i, cx| i.set_highlighter(lang.name(), cx));
            }
            if let Some(text) = text {
                let indent = (!files).then(|| Indent::detect(&text));
                t.last = text.clone();
                t.version += 1;
                put(&t.input, text, window, cx);
                if let Some(i) = indent {
                    t.set_indent(i, cx);
                }
            }
            if let Some(i) = indent.filter(|i| *i != t.indent) {
                t.set_indent(i, cx);
            }
            return;
        }
        let text = text.unwrap_or_default();
        let indent = indent.unwrap_or_else(|| Indent::detect(&text));
        let marks = Rc::new(RefCell::new(Marks::default()));
        let input = new_input(text.clone(), lang, indent, window, cx);
        let found = input.update(cx, |i, cx| {
            i.create_line_decorations_collection(Rc::new(LineMarks(marks.clone())), cx);
            i.create_range_decorations_collection(Vec::new(), cx)
        });
        let subs = [
            cx.subscribe(&input, move |ed, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    ed.typed(id, cx);
                }
            }),
            cx.observe(&input, move |ed, _, cx| ed.moved(id, cx)),
        ];
        self.tabs.insert(
            id,
            Tab {
                input,
                last: text,
                version: 0,
                lang,
                indent,
                found,
                marks,
                seen: (0..0, 0),
                offset: 0.0,
                follows: false,
                view: EdView::Code,
                sheet: Sheet::new(),
                _subs: subs,
            },
        );
    }

    /// The text of a tab changed here: into the draft.
    fn typed(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let text = t.input.read(cx).text().to_string();
        if text == t.last {
            return;
        }
        t.last = text.clone();
        t.version += 1;
        self.read_sheet(id, cx);
        let kind = self.kind;
        self.core.update(cx, |c, cx| {
            kind.set(&mut c.state.drafts, id, text);
            cx.notify();
        });
    }

    /// The cursor of a tab or its scroll position changed.
    fn moved(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get_mut(&id) else {
            return;
        };
        let i = t.input.read(cx);
        let (sel, cursor, y) = (i.selected_range(), i.cursor(), i.scroll_y_f64());
        if let Some(from) = self.mark
            && self.shown == id
            && sel.is_empty()
            && cursor != from
        {
            let input = t.input.clone();
            cx.defer(move |cx| {
                input.update(cx, |i, cx| {
                    let r = from.min(cursor)..from.max(cursor);
                    i.set_selected_range_with_direction(r, cursor < from, cx);
                });
            });
        }
        if t.seen != (sel.clone(), cursor) {
            t.seen = (sel, cursor);
            self.on_sheet = false;
            cx.notify();
        }
        if (y - t.offset).abs() > 0.5 {
            t.offset = y;
            if t.view == EdView::Split && self.compared.is_none() {
                if !self.on_sheet && self.synced(cx) {
                    self.scroll_sheet(id, cx);
                }
            } else if !std::mem::take(&mut t.follows) {
                self.lead(id, cx);
            }
        }
    }

    /// Compare: the side the user scrolls leads, the other one follows to the
    /// matching line (#135).
    fn lead(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((a, b)) = self.compared else { return };
        if !self.synced(cx) {
            return;
        }
        let (Some(l), Some(r)) = (self.tabs.get(&a), self.tabs.get(&b)) else {
            return;
        };
        let (l2r, r2l) = compare::line_map(&l.marks.borrow().lines, &r.marks.borrow().lines);
        let (from, to, map) = if id == a { (l, b, l2r) } else { (r, a, r2l) };
        let Some(h) = from.input.read(cx).line_height() else {
            return;
        };
        let y = follow(-from.offset, f64::from(f32::from(h)), &map);
        if let Some(t) = self.tabs.get_mut(&to) {
            t.follows = true;
            t.input.update(cx, |i, cx| i.set_scroll_y_f64(-y, cx));
        }
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(&self.shown)
    }

    fn send(&self, m: EdMsg, cx: &mut App) {
        if let Some(m) = self.msg(m) {
            self.core.update(cx, |c, cx| c.send(m, cx));
        }
    }

    fn msg(&self, m: EdMsg) -> Option<Msg> {
        match self.kind {
            Kind::Files(id) => Some(ed_msg(id, m)),
            _ => None,
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        // The dialogs are drawn by the whole window, not by this view.
        self.core.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn open_ask(&mut self, ask: Option<Ask>, cx: &mut Context<Self>) {
        self.ask = ask;
        self.search.clear();
        self.redraw(cx);
    }

    fn profile(&self, cx: &App) -> &'static keymap::Profile {
        keymap::profile(&self.core.read(cx).state.drafts.editor_keymap)
    }

    // ----------------------------------------------------------------- keys

    /// A key press anywhere in Telepad; `true` = taken.
    fn key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let here = self.focus.contains_focused(window, cx);
        if !here {
            // The front window's shortcuts work with nothing focused, too.
            let front = self.core.read(cx).state.model.ws.focused == Some(self.kind.win());
            let files = matches!(self.kind, Kind::Files(_));
            if !(front && files && window.focused(cx).is_none()) {
                return false;
            }
        }
        let Some(t) = self.tab() else { return false };
        let input = t.input.clone();
        // A text behind its preview gets no keys.
        let text = self.code_shown() && input.read(cx).focus_handle(cx).is_focused(window);
        let plain = !k.modifiers.modified();
        if plain
            && self.pending.is_empty()
            && !self.code_shown()
            && self.focus.is_focused(window)
            && self.sheet_key(&k.key, cx)
        {
            return true;
        }
        if k.key == "escape" && plain {
            if !self.pending.is_empty() {
                self.pending.clear();
            } else if self.mark.is_some() {
                self.mark = None;
            } else if self.bar != Bar::None {
                self.close_bar(window, cx);
            } else {
                return false;
            }
            cx.notify();
            return true;
        }
        // While the mark is set, moving selects.
        if self.mark.is_some() && text && plain {
            let action: Option<Box<dyn Action>> = match k.key.as_str() {
                "left" => Some(Box::new(gpui_kit::base::actions::SelectLeft)),
                "right" => Some(Box::new(gpui_kit::base::actions::SelectRight)),
                "up" => Some(Box::new(gpui_kit::base::actions::SelectUp)),
                "down" => Some(Box::new(gpui_kit::base::actions::SelectDown)),
                "home" => Some(Box::new(base::SelectToStartOfLine)),
                "end" => Some(Box::new(base::SelectToEndOfLine)),
                _ => None,
            };
            if let Some(a) = action {
                let handle = input.read(cx).focus_handle(cx).clone();
                window.defer(cx, move |w, cx| handle.dispatch_action(&*a, w, cx));
                return true;
            }
        }
        // Run the query: the selection or all of it, or one statement.
        if matches!(self.kind, Kind::Query(..)) {
            let m = k.modifiers;
            let run = k.key == "f9" || (k.key == "enter" && (m.control || m.platform));
            if run && self.pending.is_empty() {
                self.run_sql(m.shift, cx);
                return true;
            }
        }
        let p = self.profile(cx);
        let waited = !self.pending.is_empty();
        match keymap::press(p, &mut self.pending, Stroke::of(k), text) {
            Press::Run(Cmd::Preview) if !self.can_preview() => false,
            Press::Run(c) => {
                self.run(c, window, cx);
                cx.notify();
                true
            }
            Press::Wait => {
                cx.notify();
                true
            }
            Press::Pass => {
                if waited {
                    cx.notify();
                }
                false
            }
        }
    }

    fn can_preview(&self) -> bool {
        matches!(self.kind, Kind::Files(_)) && self.tab().is_some_and(|t| has_preview(t.lang))
    }

    fn act(&self, a: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.tab() else { return };
        let handle = t.input.read(cx).focus_handle(cx).clone();
        handle.focus(window, cx);
        window.defer(cx, move |w, cx| handle.dispatch_action(&*a, w, cx));
    }

    /// Does what a shortcut, a button or a menu asks for.
    fn run(&mut self, c: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown;
        // What works on the text goes back to it first.
        let on_code = matches!(
            c,
            Cmd::Find
                | Cmd::Replace
                | Cmd::FindNext
                | Cmd::FindPrev
                | Cmd::GotoLine
                | Cmd::InsertFile
        );
        if on_code && !self.code_shown() {
            self.look(shown, EdView::Code, window, cx);
            self.send(EdMsg::SetView(shown, EdView::Code), cx);
        }
        match c {
            Cmd::Preview => {
                let view = if self.code_shown() {
                    EdView::Preview
                } else {
                    EdView::Code
                };
                self.send(EdMsg::SetView(shown, view), cx);
            }
            Cmd::Save => self.send(EdMsg::Save(shown), cx),
            Cmd::SaveAs => self.send(EdMsg::ShowSaveAs, cx),
            Cmd::Open => self.send(EdMsg::ShowOpen, cx),
            Cmd::InsertFile => self.send(EdMsg::ShowInsert, cx),
            Cmd::CloseTab => self.send(EdMsg::Close(shown), cx),
            Cmd::Help => self.open_ask(Some(Ask::Help), cx),
            Cmd::Find | Cmd::Replace => self.open_find(c == Cmd::Replace, window, cx),
            Cmd::GotoLine => {
                self.bar = Bar::Goto;
                self.goto.update(cx, |i, cx| {
                    i.set_value("", window, cx);
                    i.focus(window, cx);
                });
            }
            Cmd::FindNext | Cmd::FindPrev => {
                if self.query.is_empty() {
                    self.open_find(false, window, cx);
                } else {
                    if matches!(self.bar, Bar::None | Bar::Goto) {
                        self.bar = Bar::Find;
                    }
                    self.step(c == Cmd::FindNext, window, cx);
                }
            }
            Cmd::Undo => self.act(Box::new(base::Undo), window, cx),
            Cmd::Redo => self.act(Box::new(base::Redo), window, cx),
            Cmd::Paste => self.act(Box::new(base::Paste), window, cx),
            Cmd::SelectAll => self.act(Box::new(base::SelectAll), window, cx),
            Cmd::LineStart if self.mark.is_some() => {
                self.act(Box::new(base::SelectToStartOfLine), window, cx)
            }
            Cmd::LineEnd if self.mark.is_some() => {
                self.act(Box::new(base::SelectToEndOfLine), window, cx)
            }
            Cmd::LineStart => self.act(Box::new(base::MoveHome), window, cx),
            Cmd::LineEnd => self.act(Box::new(base::MoveEnd), window, cx),
            Cmd::CopyAll => {
                if let Some(t) = self.tab() {
                    cx.write_to_clipboard(ClipboardItem::new_string(t.last.clone()));
                }
            }
            Cmd::Mark => {
                let at = self.tab().map(|t| t.input.read(cx).cursor());
                self.mark = if self.mark.is_some() { None } else { at };
                if let (Some(t), Some(at)) = (self.tab(), at) {
                    t.input.update(cx, |i, cx| i.set_selected_range(at..at, cx));
                }
            }
            Cmd::MatchingBracket => {
                let Some(t) = self.tab() else { return };
                let at = text::byte_to_char(&t.last, t.input.read(cx).cursor());
                if let Some(to) = text::matching_bracket(&t.last, t.lang, at) {
                    let b = text::char_to_byte(&t.last, to);
                    t.input.update(cx, |i, cx| i.set_selected_range(b..b, cx));
                }
            }
            Cmd::CutLine | Cmd::CopyLine | Cmd::DeleteLine => self.lines(c, window, cx),
        }
    }

    /// Cut / copy / delete the selection, or the line without one.
    fn lines(&mut self, c: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.tab() else { return };
        let sel = t.input.read(cx).selected_range();
        let span = if sel.is_empty() || c == Cmd::DeleteLine {
            let r = text::byte_to_char(&t.last, sel.start)..text::byte_to_char(&t.last, sel.end);
            let r = text::line_span(&t.last, r);
            text::char_to_byte(&t.last, r.start)..text::char_to_byte(&t.last, r.end)
        } else {
            sel
        };
        if c != Cmd::DeleteLine {
            let part = t.last[span.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(part));
        }
        if c != Cmd::CopyLine && self.editable {
            t.input.update(cx, |i, cx| {
                i.set_selected_range(span, cx);
                i.replace("", window, cx);
            });
        }
        self.mark = None;
    }

    // ----------------------------------------------------------------- find

    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.bar = if replace && self.editable {
            Bar::Replace
        } else {
            Bar::Find
        };
        // A selection on one line becomes the search text.
        let part = self.tab().and_then(|t| {
            let part = t.last.get(t.input.read(cx).selected_range())?;
            (!part.is_empty() && !part.contains('\n')).then(|| part.to_string())
        });
        if let Some(part) = &part {
            self.query = part.clone();
        }
        self.find.update(cx, |i, cx| {
            if let Some(part) = part {
                i.set_value(part, window, cx);
            }
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn close_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bar = Bar::None;
        self.replaced = None;
        if let Some(t) = self.tab() {
            t.input.read(cx).focus_handle(cx).clone().focus(window, cx);
        }
        cx.notify();
    }

    /// Finds and marks the matches again when something changed.
    fn count(&mut self, cx: &mut Context<Self>) {
        let on = matches!(self.bar, Bar::Find | Bar::Replace);
        let Some(t) = self.tabs.get(&self.shown) else {
            return;
        };
        let sel = t.input.read(cx).selected_range();
        let query = if on {
            self.query.clone()
        } else {
            String::new()
        };
        let same =
            |k: &FindKey| k.0 == self.shown && k.1 == t.version && k.2 == query && k.3 == self.opts;
        let found = self.counted.as_ref().is_some_and(same);
        if !found {
            self.matches = text::find_all(&t.last, &query, self.opts);
        }
        let list = self.matches.as_deref().unwrap_or_default();
        let at = list.binary_search_by_key(&sel.start, |r| r.start).ok();
        let at = at.filter(|i| list[*i] == sel);
        if found && self.counted.as_ref().is_some_and(|k| k.4 == at) {
            return;
        }
        let scheme = self.scheme(cx);
        let (fill, frame): (Hsla, Hsla) = (rgb(scheme.selection).into(), rgb(scheme.text).into());
        let marks = list
            .iter()
            .take(MARKS_MAX)
            .map(|r| {
                RangeDecoration::new(r.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(fill.opacity(0.7))
            })
            .chain(at.map(|i| RangeDecoration::new(list[i].clone()).with_color(frame)))
            .collect();
        t.found.set(marks, cx);
        self.counted = Some((self.shown, t.version, query, self.opts, at));
    }

    /// Selects the next or the previous match.
    fn step(&mut self, forward: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.count(cx);
        let Some(t) = self.tab() else { return };
        let list = self.matches.as_deref().unwrap_or_default();
        let sel = t.input.read(cx).selected_range();
        if let Some(r) = next_match(list, &sel, forward) {
            t.input.update(cx, |i, cx| i.set_selected_range(r, cx));
        }
        cx.notify();
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.count(cx);
        let on_match = self.counted.as_ref().is_some_and(|k| k.4.is_some());
        let with = self.replace.read(cx).value().to_string();
        if let (true, true, Some(t)) = (on_match, self.editable, self.tab()) {
            let at = t.input.read(cx).selected_range().start;
            if let Ok(Some((new, r))) = text::replace_at(&t.last, at, &self.query, &with, self.opts)
            {
                let part = new[r].to_string();
                t.input.update(cx, |i, cx| i.replace(part, window, cx));
                self.typed(self.shown, cx);
            }
        }
        self.step(true, window, cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replace.read(cx).value().to_string();
        let Some(t) = self.tab() else { return };
        if let Ok((new, n)) = text::replace_all(&t.last, &self.query, &with, self.opts)
            && n > 0
            && self.editable
        {
            put(&t.input, new, window, cx);
            self.replaced = Some(n);
            self.typed(self.shown, cx);
        }
        cx.notify();
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.goto.read(cx).value().trim().parse::<usize>();
        if let (Ok(line), Some(t)) = (line, self.tab()) {
            let at = text::char_to_byte(&t.last, text::line_start(&t.last, line.max(1)));
            t.input.update(cx, |i, cx| i.set_selected_range(at..at, cx));
            self.close_bar(window, cx);
        }
    }

    /// The selected SQL or everything; `one`: the statement at the cursor.
    fn run_sql(&self, one: bool, cx: &mut Context<Self>) {
        let (Kind::Query(id, _), Some(t)) = (self.kind, self.tab()) else {
            return;
        };
        let i = t.input.read(cx);
        let (sel, at) = (i.selected_range(), i.cursor());
        let st = &self.core.read(cx).state;
        let Some(s) = st.model.db.iter().find(|s| s.id == id) else {
            return;
        };
        let msg = if one {
            let r = telepad_core::db::sql::statement_at(s.engine(), &t.last, at);
            r.map(|r| DbMsg::QueryRunOne {
                id,
                text: t.last[r].to_string(),
            })
        } else {
            let part = t.last.get(sel).filter(|x| !x.is_empty());
            Some(DbMsg::QueryRun {
                id,
                text: part.unwrap_or(&t.last).to_string(),
            })
        };
        let idle = s.queries.get(s.query_tab).is_some_and(|q| !q.running);
        if let Some(m) = msg.filter(|_| idle) {
            self.core.update(cx, |c, cx| c.send(Msg::Db(m), cx));
        }
    }

    // -------------------------------------------------- language, indentation

    fn set_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        self.send(EdMsg::SetLang(self.shown, lang), cx);
        if !matches!(self.kind, Kind::Files(_))
            && let Some(t) = self.tabs.get_mut(&self.shown)
        {
            t.lang = lang;
            t.input
                .update(cx, |i, cx| i.set_highlighter(lang.name(), cx));
        }
        cx.notify();
    }

    /// What Tab inserts, or (`convert`) the text's own indentation (#182).
    fn set_indent(
        &mut self,
        to: Indent,
        convert: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (files, shown) = (matches!(self.kind, Kind::Files(_)), self.shown);
        let Some(t) = self.tabs.get_mut(&shown) else {
            return;
        };
        let r = t.input.read(cx).selected_range();
        let sel = (!r.is_empty())
            .then(|| text::byte_to_char(&t.last, r.start)..text::byte_to_char(&t.last, r.end));
        if files {
            let msg = if convert {
                EdMsg::ConvertIndent {
                    tab: shown,
                    to,
                    sel,
                }
            } else {
                EdMsg::SetIndent(shown, to)
            };
            self.send(msg, cx);
            return;
        }
        let from = t.indent;
        t.set_indent(to, cx);
        if convert {
            let new = text::convert_indent(&t.last, sel, from, to);
            put(&t.input, new, window, cx);
            self.typed(shown, cx);
        }
        cx.notify();
    }

    // -------------------------------------------------------------- drawing

    fn scheme(&self, cx: &App) -> &'static Scheme {
        let key = &self.core.read(cx).state.drafts.editor_scheme;
        schemes::current(key, cx.theme().is_dark())
    }

    /// Calls `f` from a menu or a button.
    fn on(
        &self,
        f: impl Fn(&mut Ed, &mut Window, &mut Context<Ed>) + 'static,
    ) -> Rc<dyn Fn(&mut App)> {
        let (me, window) = (self.me.clone(), self.window);
        let f = Rc::new(f);
        Rc::new(move |cx| {
            let (me, f) = (me.clone(), f.clone());
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| me.update(cx, |ed, cx| f(ed, w, cx)));
            });
        })
    }

    fn click(
        &self,
        f: impl Fn(&mut Ed, &mut Window, &mut Context<Ed>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let f = self.on(f);
        move |_, _, cx| f(cx)
    }

    fn cmd(&self, c: Cmd) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.click(move |ed, w, cx| ed.run(c, w, cx))
    }

    /// Brings the text areas to be drawn up to date.
    fn prepare(&mut self, shown: &[u64], cx: &mut Context<Self>) {
        self.count(cx);
        let scheme = self.core.read(cx).state.drafts.editor_scheme.clone();
        for id in shown {
            if let Some(t) = self.tabs.get(id) {
                dress(&t.input, &scheme, !self.editable, cx);
            }
        }
    }

    /// The text of a tab, with its right-click menu.
    fn area(&self, p: &P<'_>, id: u64) -> AnyElement {
        let Some(t) = self.tabs.get(&id) else {
            return div().into_any_element();
        };
        let s = self.scheme(p.cx);
        let profile = self.profile(p.cx);
        let item = |glyph, name: &str, c: Cmd, edits: bool| {
            let keys = keymap::keys_of(profile, c);
            Item::run(
                glyph,
                format!("{name}  ({keys})"),
                self.on(move |ed, w, cx| ed.run(c, w, cx)),
            )
            .enabled(self.editable || !edits)
        };
        let items = vec![
            item(icons::ARROW_LEFT, "Undo", Cmd::Undo, true),
            item(icons::ARROW_RIGHT, "Redo", Cmd::Redo, true),
            Item::Sep,
            item(icons::X, "Cut", Cmd::CutLine, true),
            item(icons::COPY, "Copy", Cmd::CopyLine, false),
            item(icons::IMPORT, "Paste", Cmd::Paste, true),
            item(icons::COPY, "Copy all", Cmd::CopyAll, false),
            item(icons::ROWS, "Select all", Cmd::SelectAll, false),
            Item::Sep,
            item(icons::SEARCH, "Find", Cmd::Find, false),
            item(icons::SYNC, "Replace", Cmd::Replace, true),
            item(icons::ROWS, "Go to line", Cmd::GotoLine, false),
        ];
        let core = p.core.clone();
        paper(p, s, &t.input)
            .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                cx.stop_propagation();
                menu::open(&core, &items, e.position, w, cx);
            })
            .into_any_element()
    }

    fn bar(&self, p: &P<'_>) -> Option<Div> {
        let small =
            |id: &'static str, text: &'static str| Button::new(id).outline().small().label(text);
        let close = tool("bar-x", icons::X, "Close (Esc)").on_click(self.click(Ed::close_bar));
        let list = self.matches.as_deref().unwrap_or_default();
        let bar = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_b_1()
            .border_color(p.cx.theme().border)
            .bg(p.cx.theme().secondary);
        if self.bar == Bar::None {
            return None;
        }
        if self.bar == Bar::Goto {
            let n = self.tab().map_or(1, |t| text::line_count(&t.last));
            return Some(
                bar.child(
                    wrap()
                        .child(format!("Go to line (1–{n}):"))
                        .child(div().w(px(110.)).child(Input::new(&self.goto).small()))
                        .child(small("goto", "Go").on_click(self.click(Ed::go)))
                        .child(close),
                ),
            );
        }
        let toggle = |text: &'static str, tip: &'static str, on: bool, f: fn(&mut FindOpts)| {
            Button::new(tip)
                .outline()
                .small()
                .label(text)
                .tooltip(tip)
                .selected(on)
                .on_click(self.click(move |ed, _, cx| {
                    f(&mut ed.opts);
                    cx.notify();
                }))
        };
        let at = self.counted.as_ref().and_then(|k| k.4);
        let count = match (&self.matches, at) {
            (Err(e), _) => p.danger(e.to_string()),
            _ if self.query.is_empty() => div(),
            (Ok(l), _) if l.is_empty() => p.note("No results"),
            (Ok(l), Some(i)) => p.note(format!("{} of {}", i + 1, l.len())),
            (Ok(l), None) => p.note(format!("{} found", l.len())),
        };
        let any = !list.is_empty();
        let first = wrap()
            .child(div().w(px(280.)).child(Input::new(&self.find).small()))
            .child(toggle("Aa", "Match case", self.opts.case, |o| {
                o.case = !o.case
            }))
            .child(toggle("ab", "Whole word", self.opts.whole, |o| {
                o.whole = !o.whole
            }))
            .child(toggle(
                ".*",
                "Regular expression ($1 in the replacement)",
                self.opts.regex,
                |o| o.regex = !o.regex,
            ))
            .child(
                tool("prev", icons::CARET_UP, "Previous (Shift+Enter)")
                    .on_click(self.click(|ed, w, cx| ed.step(false, w, cx))),
            )
            .child(
                tool("next", icons::CARET_DOWN, "Next (Enter)")
                    .on_click(self.click(|ed, w, cx| ed.step(true, w, cx))),
            )
            .child(count)
            .when(self.bar == Bar::Find && self.editable, |b| {
                b.child(
                    small("replace-on", "Replace…").on_click(self.click(|ed, _, cx| {
                        ed.bar = Bar::Replace;
                        cx.notify();
                    })),
                )
            })
            .child(close);
        let second = (self.bar == Bar::Replace).then(|| {
            wrap()
                .child(div().w(px(280.)).child(Input::new(&self.replace).small()))
                .child(
                    small("replace-one", "Replace")
                        .tooltip("Replace this match, go to the next")
                        .disabled(!any)
                        .on_click(self.click(Ed::replace_one)),
                )
                .child(
                    small("replace-all", "Replace all")
                        .disabled(!any)
                        .on_click(self.click(Ed::replace_all)),
                )
                .children(self.replaced.map(|n| p.note(format!("{n} replaced"))))
        });
        Some(bar.child(first).children(second))
    }

    /// One word of the status bar that opens a menu.
    fn choice(
        &self,
        p: &P<'_>,
        id: &'static str,
        text: String,
        tip: &'static str,
        items: Vec<Item>,
    ) -> Button {
        let core = p.core.clone();
        Button::new(id)
            .ghost()
            .xsmall()
            .label(text)
            .tooltip(tip)
            .on_click(move |e, w, cx| menu::open(&core, &items, e.position(), w, cx))
    }

    fn indent_items(&self, p: &P<'_>, t: &Tab) -> Vec<Item> {
        let cur = t.indent;
        let no_tabs = !indent_allowed(t.lang, Indent { tabs: true, ..cur });
        let set =
            |to: Indent, convert: bool| self.on(move |ed, w, cx| ed.set_indent(to, convert, w, cx));
        let check = |text: String, checked: bool, to: Indent| Item::Check {
            text,
            checked,
            run: set(to, false),
        };
        let sel = !t.input.read(p.cx).selected_range().is_empty();
        let mut v = vec![
            Item::Label("Tab inserts".into()),
            check(
                "Indent using spaces".into(),
                !cur.tabs,
                Indent { tabs: false, ..cur },
            ),
        ];
        if no_tabs {
            v.push(
                Item::run(
                    icons::WARNING,
                    "Tabs are not valid YAML indentation",
                    Rc::new(|_| {}),
                )
                .enabled(false),
            );
        } else {
            v.push(check(
                "Indent using tabs".into(),
                cur.tabs,
                Indent { tabs: true, ..cur },
            ));
        }
        v.push(Item::Sep);
        v.extend(Indent::SIZES.into_iter().map(|n| {
            check(
                format!("Size {n}"),
                cur.size == n,
                Indent { size: n, ..cur },
            )
        }));
        v.push(Item::run(
            icons::EDIT,
            format!("Other size… (now {})", cur.size),
            self.on(|ed, _, cx| ed.open_ask(Some(Ask::Size), cx)),
        ));
        if !self.editable {
            return v;
        }
        let what = if sel {
            "the selected lines"
        } else {
            "the file"
        };
        v.push(Item::Sep);
        v.push(Item::Label(format!("Change {what} (not saved until Save)")));
        v.push(
            Item::run(
                icons::SYNC,
                "Convert indentation to spaces",
                set(Indent { tabs: false, ..cur }, true),
            )
            .enabled(cur.tabs),
        );
        v.push(
            Item::run(
                icons::SYNC,
                "Convert indentation to tabs",
                set(Indent { tabs: true, ..cur }, true),
            )
            .enabled(!cur.tabs && !no_tabs),
        );
        v.extend(
            Indent::SIZES
                .into_iter()
                .filter(|n| *n != cur.size)
                .map(|n| {
                    Item::run(
                        icons::ROWS,
                        format!("Re-indent to {n}"),
                        set(Indent { size: n, ..cur }, true),
                    )
                }),
        );
        v
    }

    /// Position, indentation, language, keys, colours; for a file also its
    /// line ending and encoding.
    fn status(&self, p: &P<'_>, file: Option<(&EdTab, &EdDraft)>) -> Div {
        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(26.))
            .px_2()
            .text_size(px(12.))
            .border_t_1()
            .border_color(p.cx.theme().border);
        let mut left = div().flex().gap_2();
        if let Some((t, d)) = file {
            left = left.child(p.note(if t.saving.is_some() {
                "Saving…"
            } else if d.dirty(t) {
                "Not saved"
            } else if t.state == TabState::Ready {
                "Saved"
            } else {
                ""
            }));
        }
        let Some(t) = self.tab() else {
            return row.child(left);
        };
        if !self.pending.is_empty() {
            let keys: Vec<String> = self.pending.iter().map(Stroke::label).collect();
            left = left.child(p.warning(format!("{} –  (Esc cancels)", keys.join(" "))));
        }
        if self.mark.is_some() {
            left = left.child(p.warning("Mark set"));
        }
        if file.is_none() {
            left = left.child(
                Button::new("find")
                    .ghost()
                    .xsmall()
                    .accessibility_label("Find")
                    .child(label(icons::SEARCH, "Find"))
                    .on_click(self.cmd(Cmd::Find)),
            );
        }
        if !self.editable {
            left = left.child(p.note("read-only"));
        }
        let i = t.input.read(p.cx);
        let (at, sel) = (i.cursor_position(), i.selected_range());
        let sel = match t.last.get(sel) {
            Some(s) if !s.is_empty() => format!(" ({} selected)", s.chars().count()),
            _ => String::new(),
        };
        let place = format!("Ln {}, Col {}{sel}", at.line + 1, at.character + 1);
        let (path, first) = match file {
            Some((f, _)) => (f.path.as_str(), t.last.lines().next().unwrap_or("")),
            None => ("", ""),
        };
        let detected = Lang::detect(path, first);
        let mut langs = Vec::new();
        if file.is_some() {
            langs.push(Item::run(
                icons::SEARCH,
                format!("Auto detect ({})", detected.name()),
                self.on(move |ed, _, cx| ed.set_lang(detected, cx)),
            ));
            langs.push(Item::Sep);
        }
        langs.extend(Lang::ALL.into_iter().map(|l| Item::Check {
            text: l.name().into(),
            checked: l == t.lang,
            run: self.on(move |ed, _, cx| ed.set_lang(l, cx)),
        }));
        let profile = self.profile(p.cx);
        let mut keys: Vec<Item> = profile_items(p);
        keys.push(Item::Sep);
        keys.push(Item::run(
            icons::KEY,
            format!(
                "Show all shortcuts  ({})",
                keymap::keys_of(profile, Cmd::Help)
            ),
            self.on(|ed, w, cx| ed.run(Cmd::Help, w, cx)),
        ));
        let right = div()
            .flex()
            .items_center()
            .gap_1()
            .child(place)
            .child(self.choice(
                p,
                "indent",
                t.indent.label(),
                "Indentation: tabs or spaces, size, convert, re-indent",
                self.indent_items(p, t),
            ))
            .child(self.choice(
                p,
                "language",
                t.lang.name().into(),
                "Syntax highlighting: the language of this text (the file is not changed)",
                langs,
            ))
            .child(self.choice(
                p,
                "keys",
                profile.name.into(),
                "Keyboard shortcut style of the editor",
                keys,
            ))
            .child(self.choice(
                p,
                "scheme",
                schemes::name_of(&p.d.editor_scheme).into(),
                "Editor colour scheme",
                scheme_items(p),
            ))
            .children(file.map(|(f, _)| self.eol(p, f)))
            .children(file.map(|(f, _)| {
                let open = |save| {
                    self.on(move |ed, _, cx| {
                        ed.open_ask(Some(Ask::Encoding { save }), cx);
                    })
                };
                self.choice(
                    p,
                    "encoding",
                    f.format().encoding_label(),
                    "Encoding: click to reopen or save the file in another encoding",
                    vec![
                        Item::run(icons::REFRESH, "Reopen with Encoding…", open(false)),
                        Item::run(icons::SAVE, "Save with Encoding…", open(true)),
                    ],
                )
            }));
        row.child(left).child(right)
    }

    /// LF (suggested) or CRLF (#203).
    fn eol(&self, p: &P<'_>, t: &EdTab) -> Button {
        let id = t.id;
        let item = |text: &str, crlf: bool| {
            let msg = self.msg(EdMsg::SetEol(id, crlf));
            Item::check(p, text, t.crlf == crlf, msg.unwrap_or(Msg::CancelDelete))
        };
        self.choice(
            p,
            "eol",
            if t.crlf { "CRLF" } else { "LF" }.into(),
            if t.mixed {
                "The file had both line endings; it is saved with the one shown. Click to choose."
            } else {
                "Line ending the file is saved with: click to change (LF suggested)"
            },
            vec![
                Item::Label("Select End of Line Sequence".into()),
                item("LF  (suggested)", false),
                item("CRLF", true),
            ],
        )
    }

    /// The tabs, the file's path and what there is to say about it.
    fn head(&self, p: &P<'_>, s: &FileSession, t: &EdTab, d: &EdDraft) -> Div {
        let ready = t.state == TabState::Ready;
        let profile = self.profile(p.cx);
        let k = |c| keymap::keys_of(profile, c);
        let v = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .child(self.tab_row(p, s, d));
        // Editing who may log in (#85): the lockout risk is said up front.
        let v = v.when(
            t.side == Side::Remote && t.path.ends_with("/.ssh/authorized_keys"),
            |v| {
                v.child(p.warning(
                    "authorized_keys: removing or breaking the key Telepad logs in with locks \
                     Telepad (and you) out of this host. Saved only when you click Save.",
                ))
            },
        );
        let full = format!("{}: {}", place(s, t.side), t.path);
        v.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.))
                        .child(p.mono(full).truncate().text_color(p.weak())),
                )
                .when(ready && t.view == EdView::Split, |v| {
                    v.child(sync_box(
                        p,
                        s.id,
                        d,
                        "Scrolling one half moves the other one",
                    ))
                })
                .when(ready && has_preview(t.lang), |v| {
                    v.child(self.view_switch(p, s.id, t))
                })
                .child(
                    p.button("open", icons::FOLDER, "Open…")
                        .small()
                        .tooltip(format!(
                            "Open another file of {} ({}); insert a file: {}",
                            place(s, t.side),
                            k(Cmd::Open),
                            k(Cmd::InsertFile)
                        ))
                        .on_click(self.cmd(Cmd::Open)),
                )
                .child(
                    p.act("save", Act::Edit, icons::SAVE, "Save")
                        .small()
                        .tooltip(format!(
                            "Save ({}); Save as: {}",
                            k(Cmd::Save),
                            k(Cmd::SaveAs)
                        ))
                        .disabled(!d.dirty(t) || t.saving.is_some())
                        .on_click(self.cmd(Cmd::Save)),
                )
                .child(
                    p.button("find", icons::SEARCH, "Find")
                        .small()
                        .tooltip(format!(
                            "Find ({}), replace ({}), go to line ({})",
                            k(Cmd::Find),
                            k(Cmd::Replace),
                            k(Cmd::GotoLine)
                        ))
                        .disabled(!ready)
                        .on_click(self.cmd(Cmd::Find)),
                ),
        )
        .children(t.error.as_ref().map(|e| p.danger(e.to_string())))
        .when(t.guessed && ready, |v| {
            v.child(p.warning(format!(
                "Not UTF-8: opened as {}. If characters look wrong, click the encoding in the \
                 status bar ▸ Reopen with Encoding.",
                t.charset.name()
            )))
        })
        .children(conflict(p, s, t))
        .when(ready, |v| v.children(self.bar(p)))
    }

    fn tab_row(&self, p: &P<'_>, s: &FileSession, d: &EdDraft) -> Stateful<Div> {
        let e = &s.editor;
        let id = s.id;
        let tabs = e.tabs.iter().map(|t| {
            let on = match self.compared {
                Some((a, b)) => t.id == a || t.id == b,
                None => t.id == self.shown,
            };
            let glyph = match t.side {
                Side::Local => icons::DESKTOP,
                Side::Remote => icons::DISKS,
            };
            let close = p.send(ed_msg(id, EdMsg::Close(t.id)));
            let middle = p.sends(ed_msg(id, EdMsg::Close(t.id)));
            let failed = matches!(t.state, TabState::Failed(_));
            p.tab(glyph, t.name.clone(), on)
                .flex_none()
                .when(failed, |b| b.text_color(pal(p.cx).danger))
                .map(|b| {
                    if t.saving.is_some() {
                        b.child(Spinner::new())
                    } else if d.dirty(t) {
                        b.child("●")
                    } else {
                        b
                    }
                })
                .child(
                    div()
                        .id(("tab-x", t.id as usize))
                        .role(Role::Button)
                        .aria_label(format!("Close {}", t.name))
                        .px_1()
                        .rounded(px(3.))
                        .hover(|s| s.bg(HOVER))
                        .child("×")
                        .on_click(move |e, w, cx| {
                            cx.stop_propagation();
                            close(e, w, cx);
                        }),
                )
                .on_mouse_down(MouseButton::Middle, move |_, _, cx| middle(cx))
                .on_click(p.send(ed_msg(id, EdMsg::Activate(t.id))))
        });
        div()
            .id("tabs")
            .flex()
            .gap_1()
            .overflow_x_scroll()
            .children(tabs)
    }

    /// Two files side by side, each edited and saved on its own (#131).
    fn compare(&self, p: &P<'_>, s: &FileSession, a: &EdTab, b: &EdTab, d: &EdDraft) -> Div {
        let id = s.id;
        let c = pal(p.cx);
        let count = |t: &EdTab| {
            let t = self.tabs.get(&t.id);
            t.map_or(0, |t| t.marks.borrow().lines.iter().filter(|x| **x).count())
        };
        let ready = a.state == TabState::Ready && b.state == TabState::Ready;
        let (deleted, added) = (count(a), count(b));
        let bar = wrap()
            .child(label(icons::NOT_EQUALS, "Compare").font_weight(FontWeight::SEMIBOLD))
            .map(|r| {
                if !ready {
                    r
                } else if deleted + added == 0 {
                    r.child("the files are the same")
                } else {
                    r.child(p.color(c.success, format!("{added} added")))
                        .child(p.color(c.danger, format!("{deleted} deleted")))
                }
            })
            .child(sync_box(
                p,
                id,
                d,
                "Scrolling one side scrolls the other to the matching line",
            ))
            .child(
                p.button("end-compare", icons::X, "Close compare")
                    .small()
                    .tooltip("Back to one file at a time; both tabs stay open")
                    .on_click(p.send(ed_msg(id, EdMsg::EndCompare))),
            );
        let side = |t: &EdTab| {
            let full = format!("{}: {}", place(s, t.side), t.path);
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            p.act(("save", t.id as usize), Act::Edit, icons::SAVE, "Save")
                                .small()
                                .disabled(!d.dirty(t) || t.saving.is_some())
                                .on_click(p.send(ed_msg(id, EdMsg::Save(t.id)))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(p.mono(full).truncate().text_color(p.weak())),
                        ),
                )
                .children(t.error.as_ref().map(|e| p.danger(e.to_string())))
                .children(conflict(p, s, t))
                .child(div().flex_1().min_h_0().child(self.body(p, id, t)))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.tab_row(p, s, d))
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap_1()
                    .child(side(a))
                    .child(side(b)),
            )
    }

    fn body(&self, p: &P<'_>, win: u64, t: &EdTab) -> AnyElement {
        match &t.state {
            TabState::Ready => self.area(p, t.id),
            TabState::Loading => wrap()
                .p_4()
                .child(Spinner::new())
                .child("Loading…")
                .into_any_element(),
            TabState::Failed(why) => div()
                .p_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(p.danger(why.to_string()))
                .child(
                    p.button("close-tab", icons::X, "Close tab")
                        .on_click(p.send(ed_msg(win, EdMsg::Close(t.id)))),
                )
                .into_any_element(),
        }
    }

    /// Which lines of the compared files differ, when a text changed.
    fn mark(&mut self, pair: Option<(u64, u64)>, cx: &App) {
        let dark = self.scheme(cx).dark;
        if self.compared != pair {
            for t in self.tabs.values() {
                *t.marks.borrow_mut() = Marks::default();
            }
            self.compared = pair;
        }
        let Some((a, b)) = pair else { return };
        let (Some(l), Some(r)) = (self.tabs.get(&a), self.tabs.get(&b)) else {
            return;
        };
        let (ma, mb) = compare::line_marks(&l.last, &r.last);
        *l.marks.borrow_mut() = Marks {
            lines: ma,
            added: false,
            dark,
        };
        *r.marks.borrow_mut() = Marks {
            lines: mb,
            added: true,
            dark,
        };
    }

    // -------------------------------------------------------------- dialogs

    fn dialog(&self, p: &P<'_>) -> Option<Dialog> {
        let close = self.on(|ed, _, cx| ed.open_ask(None, cx));
        let t = self.tab()?;
        let me = self.me.clone();
        let search = |id: &'static str, hint: &'static str| {
            let me = me.clone();
            p.field_of(
                id,
                &self.search,
                Rc::new(move |text, cx| {
                    let _ = me.update(cx, |ed, cx| {
                        ed.search = text;
                        ed.redraw(cx);
                    });
                }),
            )
            .placeholder(hint)
            .focused()
        };
        let needle = self.search.to_lowercase();
        match self.ask? {
            Ask::Help => {
                let profile = self.profile(p.cx);
                let rows: Vec<Vec<String>> = keymap::help_rows(profile)
                    .into_iter()
                    .map(|(c, k)| vec![c.name().to_string(), k])
                    .filter(|r| r.iter().any(|c| c.to_lowercase().contains(&needle)))
                    .collect();
                let title = format!("Keyboard shortcuts — {}", profile.name);
                let cols = vec![Col::new("Command").grow(), Col::new("Keys").grow()];
                Some(
                    Dialog::closing(p, "ed-help", icons::KEY, title, close)
                        .width(620.)
                        .child(
                            wrap()
                                .child(
                                    div()
                                        .w(px(260.))
                                        .child(search("keys-search", "Search commands and keys")),
                                )
                                .child(p.note("Style:"))
                                .child(p.choice("keys-style", profile.name, profile_items(p))),
                        )
                        .child(
                            div().h(px(380.)).child(
                                Table::new(
                                    p,
                                    "editor-keymap-help",
                                    format!("Keyboard shortcuts ({})", profile.name),
                                    cols,
                                    rows,
                                )
                                .kind(crate::table::Kind::Fill),
                            ),
                        )
                        .child(p.note(
                            "(Telepad) = that editor has no default for it. Keys that are not \
                             listed type as usual.",
                        )),
                )
            }
            Ask::Size => {
                let size = Indent::parse_size(&self.search);
                let cur = t.indent;
                let run = self.on(move |ed, w, cx| {
                    if let Some(size) = size {
                        ed.set_indent(Indent { size, ..cur }, false, w, cx);
                        ed.open_ask(None, cx);
                    }
                });
                let enter = run.clone();
                Some(
                    Dialog::closing(p, "ed-size", icons::ROWS, "Indentation size", close)
                        .width(320.)
                        .child(format!(
                            "Columns per level, {} to {}:",
                            Indent::MIN,
                            Indent::MAX
                        ))
                        .child(search("size", "4").on_enter(move |cx| enter(cx)))
                        .child(
                            wrap().child(
                                p.button("set", icons::CHECK, "Set")
                                    .disabled(size.is_none())
                                    .on_click(move |_, _, cx| run(cx)),
                            ),
                        ),
                )
            }
            Ask::Encoding { save } => {
                let Kind::Files(id) = self.kind else {
                    return None;
                };
                let tab = session(p.m, id)?.editor.tab(self.shown)?;
                let title = if save {
                    "Save with Encoding"
                } else {
                    "Reopen with Encoding"
                };
                let rows = encodings(save)
                    .into_iter()
                    .filter(|(_, _, name)| name.to_lowercase().contains(&needle))
                    .enumerate()
                    .map(|(n, (c, bom, name))| {
                        let msg = if save {
                            EdMsg::SaveWithEncoding(tab.id, c, bom)
                        } else {
                            EdMsg::ReopenWithEncoding(tab.id, c)
                        };
                        let now =
                            c == tab.charset && (!save || c != Charset::Utf8 || bom == tab.bom);
                        Button::new(("enc", n))
                            .ghost()
                            .small()
                            .label(name)
                            .selected(now)
                            .on_click(self.click(move |ed, _, cx| {
                                ed.send(msg.clone(), cx);
                                ed.open_ask(None, cx);
                            }))
                    });
                Some(
                    Dialog::closing(p, "ed-encoding", icons::CODE, title, close)
                        .width(380.)
                        .child(p.note(if save {
                            "The encoding the next Save writes."
                        } else {
                            "Read the file again from disk as another encoding."
                        }))
                        .child(search("encodings", "Search encodings"))
                        .child(
                            div()
                                .id("encoding-list")
                                .max_h(px(340.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .items_start()
                                .children(rows),
                        ),
                )
            }
        }
    }
}

impl Render for Ed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let core = self.core.clone();
        let page = match self.kind {
            Kind::Files(id) => {
                let s = session(&core.read(cx).state.model, id);
                let pair = s.and_then(|s| s.editor.compare).filter(|(a, b)| {
                    (self.shown == *a || self.shown == *b)
                        && s.is_some_and(|s| {
                            s.editor.tab(*a).is_some() && s.editor.tab(*b).is_some()
                        })
                });
                self.mark(pair, cx);
                match pair {
                    Some((a, b)) => self.prepare(&[a, b], cx),
                    None => self.prepare(&[self.shown], cx),
                }
                let p = P::new(&core, cx);
                let s = session(p.m, id);
                let d = p.d.files.get(&id).map(|d| &d.editor);
                let shown = s.and_then(|s| s.editor.tab(self.shown));
                let (Some(s), Some(d), Some(t)) = (s, d, shown) else {
                    return div().track_focus(&self.focus);
                };
                let both = pair.and_then(|(a, b)| Some((s.editor.tab(a)?, s.editor.tab(b)?)));
                match both {
                    Some((a, b)) => self.compare(&p, s, a, b, d),
                    None => div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .child(self.head(&p, s, t, d))
                        .child(div().flex_1().min_h_0().child(self.halves(&p, id, t)))
                        .child(self.status(&p, Some((t, d)))),
                }
            }
            _ => {
                self.prepare(&[0], cx);
                let p = P::new(&core, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .framed(4., cx.theme())
                    .children(self.bar(&p))
                    .child(div().flex_1().min_h_0().child(self.area(&p, 0)))
                    .child(self.status(&p, None))
            }
        };
        page.track_focus(&self.focus)
    }
}

impl Tab {
    fn set_indent(&mut self, to: Indent, cx: &mut App) {
        self.indent = to;
        self.input
            .update(cx, |i, cx| i.set_tab_size(tab_size(to), cx));
    }
}

/// Do the two halves scroll together (compare, Side by side)?
fn sync_box(p: &P<'_>, id: u64, d: &EdDraft, tip: &'static str) -> Checkbox {
    Checkbox::new("sync-scroll")
        .label("Sync scroll")
        .tooltip(tip)
        .checked(!d.no_sync_scroll)
        .on_click(p.edit(move |d, on: &bool| {
            on_ed(d, id, |e| e.no_sync_scroll = !*on);
        }))
}

/// Width of the code in Side by side with `room` for both (0 = not measured
/// yet); `None`: too narrow for two halves.
fn code_width(share: f32, room: f32) -> Option<f32> {
    if room <= 0.0 {
        return Some(HALF_MIN);
    }
    let most = room - EDGE - HALF_MIN;
    (most >= HALF_MIN).then(|| (room * share).clamp(HALF_MIN, most))
}

fn tab_size(i: Indent) -> TabSize {
    TabSize {
        tab_size: i.size,
        hard_tabs: i.tabs,
    }
}

fn new_input(
    text: String,
    lang: Lang,
    indent: Indent,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    cx.new(|cx| {
        let mut i = EditorState::new(window, cx)
            .language(lang.name())
            .soft_wrap(false)
            .folding(false)
            .searchable(false)
            .auto_close(false)
            .tab_size(tab_size(indent))
            .default_value(text);
        i.set_highlighter_factory(
            Rc::new(|name| {
                let lang = Lang::ALL.into_iter().find(|l| l.name() == name)?;
                Some(Box::new(Colours {
                    lang,
                    spans: Vec::new(),
                }))
            }),
            cx,
        );
        i
    })
}

/// A text to read, select and copy (the previews).
pub fn reader(text: String, lang: Lang, window: &mut Window, cx: &mut App) -> Entity<EditorState> {
    new_input(text, lang, Indent::default(), window, cx)
}

/// The colours of the chosen scheme, before the text is drawn.
pub fn dress(input: &Entity<EditorState>, scheme: &str, locked: bool, cx: &mut App) {
    let style = schemes::current(scheme, cx.theme().is_dark()).style();
    input.update(cx, |i, cx| {
        i.set_editor_style(style);
        i.set_editor_paddings(Edges {
            top: px(4.),
            right: px(8.),
            bottom: px(4.),
            left: px(6.),
        });
        i.set_readonly(locked, cx);
    });
}

/// Draws a [`reader`].
pub fn show(p: &P<'_>, input: &Entity<EditorState>) -> AnyElement {
    paper(
        p,
        schemes::current(&p.d.editor_scheme, p.cx.theme().is_dark()),
        input,
    )
    .into_any_element()
}

/// The text area on the background of its scheme.
fn paper(p: &P<'_>, s: &'static Scheme, input: &Entity<EditorState>) -> Stateful<Div> {
    let gutter = GutterStyle::default()
        .with_line_number_color(rgb(s.line_no).into())
        .with_active_line_number_color(rgb(s.line_no_current).into());
    div()
        .id(("text", input.entity_id()))
        .size_full()
        .bg(rgb(s.bg))
        .text_color(rgb(s.text))
        .font_family(p.cx.theme().mono_font_family.clone())
        .text_size(px(13.))
        .line_height(relative(1.5))
        .child(base::Editor::new(input).with_line_number_renderer(gutter))
}

/// A whole new text, as one step to undo; cursor and scroll position stay.
fn put(input: &Entity<EditorState>, text: String, window: &mut Window, cx: &mut App) {
    input.update(cx, |i, cx| {
        let (sel, at, n) = (i.selected_range(), i.scroll_offset(), text.len());
        i.replace_all(text, window, cx);
        i.set_selected_range(sel.start.min(n)..sel.end.min(n), cx);
        i.set_scroll_offset(at, cx);
    });
}

/// Where the other side of a compare scrolls to: `y` pixels down here, rows
/// `h` high, `map` = the matching line of the other side.
fn follow(y: f64, h: f64, map: &[usize]) -> f64 {
    let line = (y / h).floor().max(0.0);
    let to = map.get(line as usize).copied().unwrap_or(line as usize);
    to as f64 * h + (y - line * h)
}

/// The match after (or before) the selection, round the end.
fn next_match(list: &[Range<usize>], sel: &Range<usize>, forward: bool) -> Option<Range<usize>> {
    if forward {
        let next = list.iter().find(|r| r.start >= sel.end && *r != sel);
        next.or(list.first())
    } else {
        let before = list.iter().rev().find(|r| r.end <= sel.start && *r != sel);
        before.or(list.last())
    }
    .cloned()
}

fn encodings(save: bool) -> Vec<(Charset, bool, String)> {
    let mut v = Vec::new();
    for c in Charset::all() {
        // UTF-16 is always written with its byte order mark.
        let bom = save && c.bom().is_some() && c != Charset::Utf8;
        v.push((c, bom, c.name()));
        if save && c == Charset::Utf8 {
            v.push((c, true, "UTF-8 with BOM".into()));
        }
    }
    v
}

fn ed_msg(id: u64, msg: EdMsg) -> Msg {
    Msg::Files(FmMsg::Editor { id, msg })
}

fn on_ed(d: &mut Drafts, id: u64, f: impl FnOnce(&mut EdDraft)) {
    if let Some(x) = d.files.get_mut(&id) {
        f(&mut x.editor);
    }
}

/// The colour schemes (#183), also in the settings menu.
pub fn scheme_items(p: &P<'_>) -> Vec<Item> {
    let cur = &p.d.editor_scheme;
    let item = |key: &str, name: &str| {
        Item::check(p, name, cur == key, Msg::SetEditorScheme(key.to_string()))
    };
    let mut v = vec![
        item("", "Follow app theme (Dark / Light Modern)"),
        Item::Sep,
    ];
    v.extend(schemes::SCHEMES.iter().map(|s| item(s.key, s.name)));
    v
}

/// The keyboard shortcut styles (#205).
pub fn profile_items(p: &P<'_>) -> Vec<Item> {
    let cur = keymap::profile(&p.d.editor_keymap).key;
    keymap::PROFILES
        .iter()
        .map(|x| {
            let key = if x.key == "vscode" { "" } else { x.key };
            Item::check(
                p,
                x.name,
                x.key == cur,
                Msg::SetEditorKeymap(key.to_string()),
            )
        })
        .collect()
}

/// The file changed on disk after it was opened (#64).
fn conflict(p: &P<'_>, s: &FileSession, t: &EdTab) -> Option<Div> {
    let c = t.conflict.as_ref()?;
    let send = |m| p.send(ed_msg(s.id, m));
    let now = match c.now {
        Some(st) => format!(
            "it is now {}, modified {} UTC",
            human_size(st.size),
            time_text(st.mtime)
        ),
        None => "it was deleted".into(),
    };
    let warning = pal(p.cx).warning;
    let diff = match &c.diff {
        Some(Err(e)) => Some(p.danger(e.to_string()).into_any_element()),
        Some(Ok(lines)) => Some(diff_view(p, lines).into_any_element()),
        None => None,
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_1()
            .border_color(warning)
            .rounded(px(6.))
            .child(p.warning(format!(
                "{} changed on {} after you opened it: {now}.",
                t.name,
                place(s, t.side)
            )))
            .child(
                wrap()
                    .child(
                        p.act("overwrite", Act::Danger, icons::SAVE, "Overwrite")
                            .tooltip("Save your text over the file as it is now")
                            .on_click(send(EdMsg::Overwrite(t.id))),
                    )
                    .child(
                        p.button("reload", icons::REFRESH, "Reload")
                            .tooltip("Discard your changes and load the file as it is now")
                            .on_click(send(EdMsg::Reload(t.id))),
                    )
                    .child(
                        p.button("diff", icons::NOT_EQUALS, "Show diff")
                            .disabled(c.diff_loading || c.now.is_none())
                            .on_click(send(EdMsg::ShowDiff(t.id))),
                    )
                    .child(
                        p.button("keep", icons::EDIT, "Keep editing")
                            .tooltip("Close this question; Save asks again")
                            .on_click(send(EdMsg::KeepEditing(t.id))),
                    )
                    .when(c.diff_loading, |b| b.child(Spinner::new())),
            )
            .children(diff),
    )
}

/// Changed lines with two lines around them; longer unchanged runs fold.
fn diff_view(p: &P<'_>, lines: &[(char, String)]) -> Stateful<Div> {
    let c = pal(p.cx);
    let folded = |n: usize| {
        p.note(format!("  … {n} unchanged line(s)"))
            .text_size(px(12.))
    };
    let near = |i: usize| {
        let (lo, hi) = (i.saturating_sub(2), (i + 3).min(lines.len()));
        lines[lo..hi].iter().any(|(k, _)| *k != ' ')
    };
    let mut rows = Vec::new();
    let mut skipped = 0;
    for (i, (k, l)) in lines.iter().enumerate() {
        if !near(i) {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            rows.push(folded(std::mem::take(&mut skipped)));
        }
        let row = p.mono(format!("{k} {l}")).whitespace_nowrap();
        rows.push(match k {
            '-' => row.text_color(c.danger),
            '+' => row.text_color(c.success),
            _ => row.text_color(p.weak()),
        });
    }
    if skipped > 0 {
        rows.push(folded(skipped));
    }
    if lines.iter().all(|(k, _)| *k == ' ') {
        rows = vec![
            div().child("No differences in the text (only the time or line endings changed)."),
        ];
    }
    div()
        .id("diff-lines")
        .max_h(px(240.))
        .overflow_scroll()
        .child(
            p.note("− in the file now    + your text")
                .text_size(px(12.)),
        )
        .children(rows)
}

/// Every dialog an editor asks for now.
pub fn dialogs(p: &P<'_>) -> Vec<Dialog> {
    let mut v = Vec::new();
    for s in &p.m.files {
        if let Some(d) = p.d.files.get(&s.id) {
            v.extend(unsaved(p, s, &d.editor));
            v.extend(reopen(p, s));
            v.extend(open(p, s, &d.editor));
        }
    }
    if let Some(eds) = p.cx.try_global::<Eds>() {
        v.extend(eds.0.values().filter_map(|e| e.read(p.cx).dialog(p)));
    }
    v
}

/// Save / Don't save / Cancel for unsaved tabs.
fn unsaved(p: &P<'_>, s: &FileSession, d: &EdDraft) -> Option<Dialog> {
    let q = s.editor.ask?;
    let send = |a| p.send(ed_msg(s.id, EdMsg::Answer(a)));
    let names: Vec<&str> = match q {
        Unsaved::Tab(t) => s.editor.tab(t).iter().map(|t| t.name.as_str()).collect(),
        Unsaved::All { .. } => {
            let tabs = s.editor.tabs.iter().filter(|t| d.dirty(t));
            tabs.map(|t| t.name.as_str()).collect()
        }
    };
    let (text, list) = match q {
        Unsaved::Tab(_) => (
            format!("{} has changes that are not saved.", names.join(", ")),
            Vec::new(),
        ),
        Unsaved::All { window } => {
            let start = if window {
                format!("The file window of {} closes. ", s.host.alias)
            } else {
                String::new()
            };
            let text = format!(
                "{start}{} file(s) have changes that are not saved:",
                names.len()
            );
            (text, names.clone())
        }
    };
    Some(
        Dialog::new(
            p,
            "ed-unsaved",
            icons::WARNING,
            "Save changes?",
            ed_msg(s.id, EdMsg::Answer(Answer::Cancel)),
        )
        .child(text)
        .children(list.into_iter().map(|n| p.mono(format!("  {n}"))))
        .child(
            wrap()
                .child(
                    p.act("save", Act::Edit, icons::SAVE, "Save")
                        .on_click(send(Answer::Save)),
                )
                .child(
                    p.act("discard", Act::Danger, icons::TRASH, "Don't save")
                        .on_click(send(Answer::Discard)),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(send(Answer::Cancel)),
                ),
        ),
    )
}

/// Reopen with Encoding of a tab with unsaved changes (#203).
fn reopen(p: &P<'_>, s: &FileSession) -> Option<Dialog> {
    let (tab, charset) = s.editor.reopen_ask?;
    let name = s.editor.tab(tab).map_or("", |t| t.name.as_str());
    let answer = |yes| ed_msg(s.id, EdMsg::ReopenAnswer(yes));
    Some(
        Dialog::new(
            p,
            "ed-reopen",
            icons::WARNING,
            "Reopen with Encoding?",
            answer(false),
        )
        .child(format!(
            "{name} has changes that are not saved. Reopening it as {} replaces them with the \
             file's text.",
            charset.name()
        ))
        .child(
            wrap()
                .child(
                    p.act("discard", Act::Danger, icons::REFRESH, "Discard and reopen")
                        .on_click(p.send(answer(true))),
                )
                .child(
                    p.button("keep", icons::EDIT, "Keep editing")
                        .on_click(p.send(answer(false))),
                ),
        ),
    )
}

/// Open… (#204), Save as and Insert a file (#205): a folder of the same side.
fn open(p: &P<'_>, s: &FileSession, d: &EdDraft) -> Option<Dialog> {
    let id = s.id;
    let o = s.editor.open.as_ref()?;
    let msg = move |m| ed_msg(id, m);
    let (what, word) = match o.mode {
        OpenMode::Open => ("Open a file", "Open"),
        OpenMode::SaveAs(_) => ("Save as", "Save"),
        OpenMode::Insert(_) => ("Insert a file", "Insert"),
    };
    let save = matches!(o.mode, OpenMode::SaveAs(_));
    // A typed file name of the folder shown opens it.
    let typed = d.open_path.trim();
    let name = typed.rsplit(['/', '\\']).next().unwrap_or("");
    let folder = typed[..typed.len() - name.len()].trim_end_matches(['/', '\\']);
    let known = o.entries.iter().any(|e| e.name == name && !e.is_dir());
    let go = if known && !folder.is_empty() && folder == o.dir.trim_end_matches(['/', '\\']) {
        EdMsg::PickOpen(name.to_string())
    } else {
        EdMsg::Browse(typed.to_string())
    };
    let enter = p.sends(msg(go.clone()));
    let needle = d.open_filter.to_lowercase();
    let rows: Rc<Vec<(String, bool, String)>> = Rc::new(
        o.entries
            .iter()
            .filter(|e| e.name.to_lowercase().contains(&needle))
            .map(|e| {
                let size = if e.is_dir() {
                    String::new()
                } else {
                    human_size(e.size)
                };
                (e.name.clone(), e.is_dir(), size)
            })
            .collect(),
    );
    let core = p.core.clone();
    let list = uniform_list("open-list", rows.len(), move |range, _, cx| {
        let p = P::new(&core, cx);
        let sel = p.d.files.get(&id).and_then(|d| d.editor.open_sel.as_ref());
        range
            .map(|n| {
                let (name, dir, size) = &rows[n];
                let glyph = if *dir { icons::FOLDER } else { icons::CODE };
                let core = core.clone();
                let (pick, is_dir) = (name.clone(), *dir);
                div()
                    .id(n)
                    .flex()
                    .justify_between()
                    .h(px(26.))
                    .px_2()
                    .items_center()
                    .cursor_pointer()
                    .when(sel == Some(name), |r| r.bg(cx.theme().list_active))
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .child(label(glyph, name.clone()))
                    .child(p.note(size.clone()))
                    .on_click(move |e, _, cx| {
                        let pick = pick.clone();
                        core.update(cx, |c, cx| {
                            if e.click_count() == 2 {
                                c.send(ed_msg(id, EdMsg::PickOpen(pick)), cx);
                                return;
                            }
                            on_ed(&mut c.state.drafts, id, |d| {
                                if save && !is_dir {
                                    d.save_name = pick.clone();
                                }
                                d.open_sel = Some(pick);
                            });
                            cx.notify();
                        });
                    })
            })
            .collect::<Vec<_>>()
    });
    let save_as = msg(EdMsg::SaveAsPath(d.save_name.clone()));
    let save_enter = p.sends(save_as.clone());
    let button = if let (true, Some(_)) = (save, &o.replace) {
        p.act("replace", Act::Danger, icons::SAVE, "Replace")
            .on_click(p.send(msg(EdMsg::SaveAsReplace)))
    } else if save {
        p.act("save", Act::Edit, icons::SAVE, word)
            .disabled(d.save_name.trim().is_empty() || o.loading)
            .on_click(p.send(save_as))
    } else {
        let pick = d.open_sel.clone();
        p.button("pick", icons::FOLDER, word)
            .disabled(pick.is_none() || o.loading)
            .on_click(p.send(msg(EdMsg::PickOpen(pick.unwrap_or_default()))))
    };
    Some(
        Dialog::new(
            p,
            "ed-open",
            icons::FOLDER,
            format!("{what} — {}", place(s, o.side)),
            msg(EdMsg::CloseOpen),
        )
        .width(580.)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    tool("up", icons::ARROW_LINE_UP, "Parent folder")
                        .on_click(p.send(msg(EdMsg::PickOpen("..".into())))),
                )
                .child(
                    div().flex_1().child(
                        p.field("open-path", &d.open_path, move |d, t| {
                            on_ed(d, id, |e| e.open_path = t);
                        })
                        .placeholder("Folder or file path, then Enter")
                        .on_enter(move |cx| enter(cx)),
                    ),
                )
                .child(
                    p.button("go", icons::ARROW_RIGHT, "Go")
                        .on_click(p.send(msg(go))),
                ),
        )
        .child(
            p.field("open-filter", &d.open_filter, move |d, t| {
                on_ed(d, id, |e| e.open_filter = t);
            })
            .placeholder("Filter names"),
        )
        .when(o.loading, |d| {
            d.child(
                wrap()
                    .child(Spinner::new())
                    .child(p.note("Reading the folder…")),
            )
        })
        .children(o.error.as_ref().map(|e| p.danger(e.to_string())))
        .child(
            div()
                .h(px(340.))
                .framed(4., p.cx.theme())
                .child(list.size_full()),
        )
        .when(save, |b| {
            b.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("File name")
                    .child(
                        div().flex_1().child(
                            p.field("save-name", &d.save_name, move |d, t| {
                                on_ed(d, id, |e| e.save_name = t);
                            })
                            .placeholder("name, or a full path")
                            .on_enter(move |cx| save_enter(cx)),
                        ),
                    ),
            )
        })
        .children(
            o.replace
                .as_ref()
                .map(|x| p.warning(format!("{x} exists. Replace it?"))),
        )
        .child(
            wrap()
                .child(button)
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(msg(EdMsg::CloseOpen))),
                )
                .child(p.note("Double-click a folder to enter it")),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{HALF_MIN, Range, Tok, code_width, cover, follow, next_match};

    #[test]
    fn both_halves_keep_a_usable_width() {
        assert_eq!(code_width(0.5, 1000.0), Some(500.0));
        assert_eq!(code_width(0.01, 1000.0), Some(HALF_MIN));
        assert_eq!(code_width(0.99, 1000.0), Some(1000.0 - 5.0 - HALF_MIN));
        assert_eq!(code_width(0.5, 400.0), None, "one of them only");
    }

    #[test]
    fn colours_cover_every_byte() {
        let spans = [(2..4, Tok::Str), (6..9, Tok::Num)];
        let c = cover(&spans, &(0..10));
        let want = [
            (0..2, None),
            (2..4, Some(Tok::Str)),
            (4..6, None),
            (6..9, Some(Tok::Num)),
            (9..10, None),
        ];
        assert_eq!(c, want);
        assert_eq!(cover(&spans, &(3..7)).len(), 3, "cut at both ends");
        assert_eq!(cover(&[], &(0..0)), []);
    }

    #[test]
    fn find_goes_round() {
        let l = [0..2, 5..7, 9..11];
        let next = |sel: Range<usize>, f| next_match(&l, &sel, f);
        assert_eq!(next(0..0, true), Some(0..2));
        assert_eq!(next(0..2, true), Some(5..7));
        assert_eq!(next(9..11, true), Some(0..2));
        assert_eq!(next(5..7, false), Some(0..2));
        assert_eq!(next(0..2, false), Some(9..11));
        assert_eq!(next_match(&[], &(0..0), true), None);
    }

    /// The other side scrolls to the matching line, not to the same number.
    #[test]
    fn a_compare_scrolls_by_line() {
        let map = [0, 1, 5, 6];
        assert_eq!(follow(45.0, 20.0, &map), 105.0);
        assert_eq!(follow(400.0, 20.0, &map), 400.0, "past the end");
    }
}
