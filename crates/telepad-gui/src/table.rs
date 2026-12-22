//! The table every page uses (#153): sort by a header click, a filter row
//! with a value list per column (#170), widths that fit the page (#156),
//! pager (#138, #152), row drag, and the right-click menu with Filter by,
//! exports and Copy as JSON.
//!
//! [`Table::new`] takes the cells as text and keeps sort, filters and page in
//! `Drafts::tables`. [`Table::controlled`] is for views that keep their own
//! order (Hosts, file panes, database grid, Log info).

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::grid::{self, Dir, TableMsg, TableState};
use telepad_app::pager::{Go, Pager};
use telepad_app::{Drafts, Msg};
use telepad_core::table_export::{Format, TableData};

use crate::core::Core;
use crate::icons::{self, icon};
use crate::menu::{self, Item};
use crate::theme::{HEAD_LINE, pal};
use crate::ui::P;

const ROW_H: f32 = 26.0;
const FILTER_H: f32 = 32.0;
const PAGER_H: f32 = 36.0;
/// Space left and right of a cell's content.
const CELL_PAD: f32 = 6.0;
const HINT: &str = "Filter: text = contains · =x equal · !x not equal · >x / <x (numbers by \
                    value) · NULL empty · !NULL has a value";

/// Widest a column gets by itself; as `least` it marks a column of names.
const KEEP: f32 = 420.0;

#[derive(Clone)]
pub struct Col {
    title: SharedString,
    /// Name in exports and menus when the title is empty or an icon.
    name: Option<SharedString>,
    /// `None`: as wide as its text.
    width: Option<f32>,
    /// Takes part of the spare room.
    grow: bool,
    /// Narrowest width: `Some(0)` = its title, `None` = the usual one.
    least: Option<f32>,
    sort: bool,
    filter: bool,
    export: bool,
    mono: bool,
    /// Room for icons beside the text.
    beside: f32,
    tip: Option<SharedString>,
}

impl Col {
    /// As wide as its text, sortable, filterable, exported.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            name: None,
            width: None,
            grow: false,
            least: None,
            sort: true,
            filter: true,
            export: true,
            mono: false,
            beside: 0.0,
            tip: None,
        }
    }

    /// Buttons or icons: a fixed width, no sort, filter or export.
    pub fn action(title: impl Into<SharedString>, width: f32) -> Self {
        Self {
            width: Some(width),
            sort: false,
            filter: false,
            export: false,
            ..Self::new(title)
        }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Long text: this column takes the spare room before others.
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    /// Its text is never cut to make room for others (names).
    pub fn keep(mut self) -> Self {
        self.least = Some(KEEP);
        self
    }

    /// A column of fixed width that may shrink to `least` (bars).
    pub fn least(mut self, least: f32) -> Self {
        self.least = Some(least);
        self
    }

    /// Room for icons drawn beside the text.
    pub fn beside(mut self, w: f32) -> Self {
        self.beside = w;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn named(mut self, n: impl Into<SharedString>) -> Self {
        self.name = Some(n.into());
        self
    }

    pub fn tip(mut self, t: impl Into<SharedString>) -> Self {
        self.tip = Some(t.into());
        self
    }

    fn label(&self) -> &str {
        self.name.as_ref().unwrap_or(&self.title)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// As tall as its rows, inside the page's own scrolling.
    Simple,
    /// Takes the height that is left and scrolls itself.
    Fill,
}

/// A click on a row (source row, column).
pub struct RowClick {
    pub row: usize,
    pub col: usize,
    pub count: usize,
    pub modifiers: Modifiers,
}

type TextFn = Rc<dyn Fn(usize, usize, &App) -> String>;
type CellFn = Rc<dyn Fn(usize, usize, &P<'_>) -> Option<AnyElement>>;
type MenuFn = Rc<dyn Fn(usize, usize, &P<'_>) -> Vec<Item>>;
/// Adds to a row what only its page knows (dragging, an outline).
type RowFn = Rc<dyn Fn(Stateful<Div>, usize, &P<'_>) -> Stateful<Div>>;
type ClickFn = Rc<dyn Fn(&RowClick, &mut Window, &mut App)>;
type SetFilter = Rc<dyn Fn(&mut Drafts, usize, String)>;
/// Runs a change on the pager wherever the view keeps it.
type PagerEdit = Rc<dyn Fn(&mut Drafts, &mut dyn FnMut(&mut Pager))>;

/// The view's own order.
pub struct Controlled {
    pub sort: Option<(usize, Dir)>,
    pub on_sort: Rc<dyn Fn(usize, &mut App)>,
    /// One per column; `None`: no filter row.
    pub filters: Option<Vec<String>>,
    pub set_filter: SetFilter,
    /// Source row of each drawn row.
    pub rows: Rc<Vec<usize>>,
    /// Every source row before the filter boxes (value lists).
    pub all: Option<Rc<Vec<usize>>>,
    /// Text of (source row, column).
    pub text: TextFn,
}

/// For rows that are also dragged with the right button: `down` when it is
/// pressed on a row; the menu opens when it is let go and `menu` agrees.
#[derive(Clone)]
struct Right {
    down: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)>,
    menu: Rc<dyn Fn(usize, &App) -> bool>,
}

struct Paging {
    pager: Pager,
    total: Option<usize>,
    edit: PagerEdit,
    /// Sent after a change (the server reads the page).
    changed: Option<Msg>,
    /// Continuous mode: asks the server for the rows after these.
    load: Option<Msg>,
}

/// What a view does itself with the filter boxes and exports.
#[derive(Clone)]
struct Own {
    /// Sent when a filter counts: Enter, a value picked, Clear All Filters.
    filter: Msg,
    cleared: Rc<dyn Fn(&mut Drafts)>,
    /// `true`: the view has taken this export.
    export: Rc<dyn Fn(Format, &mut App) -> bool>,
}

#[derive(IntoElement)]
pub struct Table {
    core: Entity<Core>,
    key: SharedString,
    title: String,
    cols: Rc<Vec<Col>>,
    kind: Kind,
    row_h: f32,
    ctl: Controlled,
    /// Every filtered row, for exports, when `ctl.rows` is one page of them.
    export_rows: Option<Rc<Vec<usize>>>,
    cell: Option<CellFn>,
    menu: Option<MenuFn>,
    right: Option<Right>,
    decorate: Option<RowFn>,
    click: Option<ClickFn>,
    selected: Option<Rc<dyn Fn(usize, &App) -> bool>>,
    reorder: Option<Rc<dyn Fn(usize, usize, bool) -> Option<Msg>>>,
    paging: Option<Paging>,
    scroll_to: Option<usize>,
    own: Option<Own>,
}

fn table_state<'a>(d: &'a mut Drafts, key: &str) -> &'a mut TableState {
    d.tables.entry(key.to_string()).or_default()
}

impl Table {
    /// Rows in memory: `cells[row][column]`.
    pub fn new(
        p: &P<'_>,
        key: impl Into<SharedString>,
        title: impl Into<String>,
        cols: Vec<Col>,
        cells: Vec<Vec<String>>,
    ) -> Self {
        let key = key.into();
        let st = p.d.tables.get(key.as_ref()).cloned().unwrap_or_default();
        let rows = grid::view(&cells, &st);
        let cells = Rc::new(cells);
        let (core, sort_key, filter_key) = (p.core.clone(), key.clone(), key.clone());
        let mut filters = st.filters;
        filters.resize(cols.len(), String::new());
        let all = Rc::new((0..cells.len()).collect());
        Self::controlled(
            p,
            key,
            title,
            cols,
            Controlled {
                sort: st.sort,
                on_sort: Rc::new(move |c, cx| {
                    core.update(cx, |core, cx| {
                        table_state(&mut core.state.drafts, &sort_key).click(c);
                        cx.notify();
                    });
                }),
                filters: Some(filters),
                set_filter: Rc::new(move |d, c, text| {
                    let st = table_state(d, &filter_key);
                    *st.filter_mut(c) = text;
                    st.pager.reset();
                }),
                rows: Rc::new(rows),
                all: Some(all),
                text: Rc::new(move |r, c, _| {
                    cells
                        .get(r)
                        .and_then(|row| row.get(c))
                        .cloned()
                        .unwrap_or_default()
                }),
            },
        )
    }

    pub fn controlled(
        p: &P<'_>,
        key: impl Into<SharedString>,
        title: impl Into<String>,
        cols: Vec<Col>,
        ctl: Controlled,
    ) -> Self {
        Self {
            core: p.core.clone(),
            key: key.into(),
            title: title.into(),
            cols: Rc::new(cols),
            kind: Kind::Simple,
            row_h: ROW_H,
            ctl,
            export_rows: None,
            cell: None,
            menu: None,
            right: None,
            decorate: None,
            click: None,
            selected: None,
            reorder: None,
            paging: None,
            scroll_to: None,
            own: None,
        }
    }

    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }

    /// Scrolls no more than needed to show this drawn row.
    pub fn scroll_to(mut self, drawn: Option<usize>) -> Self {
        self.scroll_to = drawn;
        self
    }

    pub fn row_h(mut self, h: f32) -> Self {
        self.row_h = h;
        self
    }

    /// Fills the height left above a pager, over the rows of [`Table::new`].
    pub fn paged(self, p: &P<'_>) -> Self {
        let st = p.d.tables.get(self.key.as_ref()).cloned();
        let pager = st.unwrap_or_default().pager;
        let key = self.key.clone();
        self.paged_by(&pager, move |d, f| f(&mut table_state(d, &key).pager))
    }

    /// The same with a pager the view keeps (`edit` finds it).
    pub fn paged_by(
        mut self,
        pager: &Pager,
        edit: impl Fn(&mut Drafts, &mut dyn FnMut(&mut Pager)) + 'static,
    ) -> Self {
        let total = self.ctl.rows.len();
        let (a, b, _) = pager.range(total);
        let all = self.ctl.rows.clone();
        self.ctl.rows = Rc::new(all[a.min(total)..b.min(total)].to_vec());
        self.export_rows = Some(all);
        self.kind = Kind::Fill;
        self.paging = Some(Paging {
            pager: pager.clone(),
            total: Some(total),
            edit: Rc::new(edit),
            changed: None,
            load: None,
        });
        self
    }

    /// The rows are one page a server sent: `changed` asks for another one,
    /// `load` for the rows after these (`None`: there are no more).
    pub fn served(
        mut self,
        pager: &Pager,
        total: Option<usize>,
        edit: impl Fn(&mut Drafts, &mut dyn FnMut(&mut Pager)) + 'static,
        changed: Msg,
        load: Option<Msg>,
    ) -> Self {
        let mut pager = pager.clone();
        pager.loaded = self.ctl.rows.len();
        self.kind = Kind::Fill;
        self.paging = Some(Paging {
            pager,
            total,
            edit: Rc::new(edit),
            changed: Some(changed),
            load,
        });
        self
    }

    /// The filters count only when `filter` is sent (Enter, a value picked);
    /// `cleared` runs with Clear All Filters; `export` may take an export.
    pub fn filters_sent(
        mut self,
        filter: Msg,
        cleared: impl Fn(&mut Drafts) + 'static,
        export: impl Fn(Format, &mut App) -> bool + 'static,
    ) -> Self {
        self.own = Some(Own {
            filter,
            cleared: Rc::new(cleared),
            export: Rc::new(export),
        });
        self
    }

    /// Draws a cell; `None`: its text.
    pub fn cell(
        mut self,
        f: impl Fn(usize, usize, &P<'_>) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.cell = Some(Rc::new(f));
        self
    }

    /// The page's own menu items of a row, before the table's.
    pub fn menu(mut self, f: impl Fn(usize, usize, &P<'_>) -> Vec<Item> + 'static) -> Self {
        self.menu = Some(Rc::new(f));
        self
    }

    /// Adds to the element of each row.
    pub fn rows_with(
        mut self,
        f: impl Fn(Stateful<Div>, usize, &P<'_>) -> Stateful<Div> + 'static,
    ) -> Self {
        self.decorate = Some(Rc::new(f));
        self
    }

    /// The menu opens when the right button is let go, so that rows can be
    /// dragged with it.
    pub fn right_drag(
        mut self,
        down: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
        menu: impl Fn(usize, &App) -> bool + 'static,
    ) -> Self {
        self.right = Some(Right {
            down: Rc::new(down),
            menu: Rc::new(menu),
        });
        self
    }

    /// The rows exports write (others are drawn that are no data).
    pub fn export(mut self, rows: Rc<Vec<usize>>) -> Self {
        self.export_rows = Some(rows);
        self
    }

    pub fn on_row(mut self, f: impl Fn(&RowClick, &mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(f));
        self
    }

    /// A single click on a cell.
    pub fn on_click(self, f: impl Fn(usize, usize, &P<'_>) -> Option<Msg> + 'static) -> Self {
        let core = self.core.clone();
        self.on_row(move |e, _, cx| {
            if e.count == 1
                && let Some(msg) = f(e.row, e.col, &P::new(&core, cx))
            {
                core.update(cx, |c, cx| c.send(msg, cx));
            }
        })
    }

    pub fn selected(mut self, f: impl Fn(usize, &App) -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// A double-click on a row.
    pub fn on_double(self, f: impl Fn(usize, usize, &P<'_>) -> Option<Msg> + 'static) -> Self {
        let core = self.core.clone();
        self.on_row(move |e, _, cx| {
            if e.count == 2
                && let Some(msg) = f(e.row, e.col, &P::new(&core, cx))
            {
                core.update(cx, |c, cx| c.send(msg, cx));
            }
        })
    }

    /// Rows are dragged to another place: (from, onto, below its middle).
    pub fn reorder(mut self, f: impl Fn(usize, usize, bool) -> Option<Msg> + 'static) -> Self {
        self.reorder = Some(Rc::new(f));
        self
    }
}

/// Widths of the columns for `room` points (#156): each wants its text, a
/// column sized by hand keeps that width; spare room goes to the columns that
/// grow, too little room shrinks the text columns toward their titles (then
/// the table scrolls sideways).
pub fn fill_widths(
    want: &[f32],
    least: &[f32],
    manual: &[Option<f32>],
    grow: &[bool],
    room: f32,
) -> Vec<f32> {
    let n = want.len();
    let by_hand = |i: usize| manual.get(i).copied().flatten();
    let mut w: Vec<f32> = (0..n)
        .map(|i| by_hand(i).unwrap_or(want[i]).max(least[i]))
        .collect();
    let free: Vec<usize> = (0..n).filter(|&i| by_hand(i).is_none()).collect();
    let total: f32 = w.iter().sum();
    if total < room {
        let mut wide: Vec<usize> = free.iter().copied().filter(|&i| grow[i]).collect();
        if wide.is_empty() {
            // No column asks for it: those with long text.
            wide = free.iter().copied().filter(|&i| want[i] >= 100.0).collect();
        }
        let weight: f32 = wide.iter().map(|&i| w[i]).sum();
        if weight > 0.0 {
            let spare = room - total;
            for i in wide {
                w[i] += spare * w[i] / weight;
            }
        }
    } else {
        let give: f32 = free.iter().map(|&i| w[i] - least[i]).sum();
        if give > 0.0 {
            let k = ((total - room) / give).min(1.0);
            for i in free {
                w[i] -= (w[i] - least[i]) * k;
            }
        }
    }
    w.iter().map(|w| w.floor()).collect()
}

/// The open value list of a filter box (#170).
struct Values {
    col: usize,
    query: Entity<InputState>,
    /// 0 = Clear, then the shown values.
    at: usize,
    values: Vec<String>,
}

struct Grid {
    /// Width the page gives the table.
    room: f32,
    manual: Vec<Option<f32>>,
    /// Border being dragged: column, mouse and width when it began.
    drag: Option<(usize, Pixels, f32)>,
    list: UniformListScrollHandle,
    across: ScrollHandle,
    values: Option<Values>,
    /// Text widths already measured.
    measured: HashMap<(String, bool, bool), f32>,
}

/// A row being dragged to another place.
struct RowDrag {
    table: SharedString,
    row: usize,
}

struct DragHint(SharedString);

impl Render for DragHint {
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

/// What the rows need while the list draws them.
struct Rows {
    core: Entity<Core>,
    key: SharedString,
    title: String,
    cols: Rc<Vec<Col>>,
    widths: Vec<f32>,
    row_h: f32,
    rows: Rc<Vec<usize>>,
    export: Option<Rc<Vec<usize>>>,
    text: TextFn,
    cell: Option<CellFn>,
    menu: Option<MenuFn>,
    right: Option<Right>,
    decorate: Option<RowFn>,
    click: Option<ClickFn>,
    selected: Option<Rc<dyn Fn(usize, &App) -> bool>>,
    reorder: Option<Rc<dyn Fn(usize, usize, bool) -> Option<Msg>>>,
    filters: Option<Vec<String>>,
    set_filter: SetFilter,
    own: Option<Own>,
}

impl Rows {
    /// The filters changed for good.
    fn filter_done(&self, cx: &mut App) {
        let msg = self.own.as_ref().map(|o| o.filter.clone());
        self.core.update(cx, |c, cx| match msg {
            Some(m) => c.send(m, cx),
            None => cx.notify(),
        });
    }

    fn filtered(&self) -> bool {
        self.filters
            .as_ref()
            .is_some_and(|f| f.iter().any(|f| !f.trim().is_empty()))
    }

    /// The whole filtered and sorted list, not only the page on screen.
    fn data(&self, cx: &App) -> TableData {
        let keep: Vec<usize> = (0..self.cols.len())
            .filter(|&c| self.cols[c].export)
            .collect();
        let rows = self.export.as_ref().unwrap_or(&self.rows);
        TableData {
            title: self.title.clone(),
            columns: keep
                .iter()
                .map(|&c| self.cols[c].label().to_string())
                .collect(),
            rows: rows
                .iter()
                .map(|&r| keep.iter().map(|&c| (self.text)(r, c, cx)).collect())
                .collect(),
        }
    }

    /// The table's own items: Filter by, Clear All Filters, exports.
    fn default_items(self: &Rc<Self>, cell: Option<(usize, usize)>, cx: &App) -> Vec<Item> {
        let mut items = Vec::new();
        if self.filters.is_some() {
            let by = cell
                .filter(|&(_, c)| self.cols[c].filter)
                .map(|(r, c)| (c, (self.text)(r, c, cx)))
                .filter(|(_, v)| !v.trim().is_empty());
            let text = match &by {
                Some((c, v)) => {
                    let name = match self.cols[*c].label() {
                        "" => "this column",
                        name => name,
                    };
                    format!("Filter by {name}: {}", short(v))
                }
                None => "Filter by".into(),
            };
            let (me, set) = (self.clone(), self.set_filter.clone());
            let on = by.is_some();
            let filter = Item::run(
                icons::FUNNEL,
                text,
                Rc::new(move |cx| {
                    if let Some((c, v)) = &by {
                        let v = grid::filter_value(v);
                        me.core
                            .update(cx, |core, _| set(&mut core.state.drafts, *c, v));
                        me.filter_done(cx);
                    }
                }),
            );
            let (me, set, n) = (self.clone(), self.set_filter.clone(), self.cols.len());
            items.push(filter.enabled(on));
            items.push(
                Item::run(
                    icons::ERASER,
                    "Clear All Filters",
                    Rc::new(move |cx| {
                        me.core.update(cx, |core, _| {
                            for c in 0..n {
                                set(&mut core.state.drafts, c, String::new());
                            }
                            if let Some(o) = &me.own {
                                (o.cleared)(&mut core.state.drafts);
                            }
                        });
                        me.filter_done(cx);
                    }),
                )
                .enabled(self.filtered()),
            );
            items.push(Item::Sep);
        }
        let export = |glyph, text: &str, format: Format| {
            let me = self.clone();
            Item::run(
                glyph,
                text,
                Rc::new(move |cx| {
                    if me.own.as_ref().is_some_and(|o| (o.export)(format, cx)) {
                        return;
                    }
                    let data = me.data(cx);
                    let msg = Msg::Table(TableMsg::Export { data, format });
                    me.core.update(cx, |c, cx| c.send(msg, cx));
                }),
            )
        };
        items.push(export(icons::FILE_CSV, "Export as CSV…", Format::Csv));
        items.push(export(
            icons::FILE_XLS,
            "Export as Excel (.xlsx)…",
            Format::Xlsx,
        ));
        items.push(export(icons::FILE_PDF, "Export as PDF…", Format::Pdf));
        items.push(Item::Sep);
        items.push(export(icons::BRACES, "Copy as JSON", Format::Json));
        items
    }

    fn row(self: &Rc<Self>, drawn: usize, cx: &App) -> AnyElement {
        let Some(&src) = self.rows.get(drawn) else {
            return div().into_any_element();
        };
        let p = P::new(&self.core, cx);
        let t = cx.theme();
        let on = self.selected.as_ref().is_some_and(|f| f(src, cx));
        let accent = t.ring;
        div()
            .id(("row", src))
            .flex()
            .flex_none()
            .h(px(self.row_h))
            .w_full()
            .map(|d| {
                if on {
                    d.bg(t.table_active)
                } else {
                    d.when(drawn % 2 == 1, |d| d.bg(t.table_even))
                        .hover(|s| s.bg(t.table_hover))
                }
            })
            .children(self.cols.iter().enumerate().map(|(c, col)| {
                let text = (self.text)(src, c, cx);
                let content = self
                    .cell
                    .as_ref()
                    .and_then(|f| f(src, c, &p))
                    .unwrap_or_else(|| {
                        div()
                            .truncate()
                            .when(col.mono, |d| d.font_family(t.mono_font_family.clone()))
                            .child(text.replace(['\n', '\r'], " "))
                            .into_any_element()
                    });
                let (click, me) = (self.click.clone(), self.clone());
                let open = move |at: Point<Pixels>, w: &mut Window, cx: &mut App| {
                    let p = P::new(&me.core, cx);
                    let mut items = me.menu.as_ref().map(|f| f(src, c, &p)).unwrap_or_default();
                    if !items.is_empty() {
                        items.push(Item::Sep);
                    }
                    items.extend(me.default_items(Some((src, c)), cx));
                    menu::open(&me.core, &items, at, w, cx);
                    cx.stop_propagation();
                };
                div()
                    .id(("cell", c))
                    .role(Role::Cell)
                    .test_support()
                    .aria_label(text)
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(self.widths[c]))
                    .h_full()
                    .px(px(CELL_PAD))
                    .overflow_hidden()
                    .child(div().w_full().min_w_0().whitespace_nowrap().child(content))
                    .when_some(click, |d, f| {
                        d.on_click(move |e, w, cx| {
                            let click = RowClick {
                                row: src,
                                col: c,
                                count: e.click_count(),
                                modifiers: e.modifiers(),
                            };
                            f(&click, w, cx);
                        })
                    })
                    .map(|d| match self.right.clone() {
                        None => d.on_mouse_down(MouseButton::Right, move |e, w, cx| {
                            open(e.position, w, cx);
                        }),
                        Some(right) => d
                            .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                                (right.down)(src, e, w, cx);
                            })
                            .on_mouse_up(MouseButton::Right, move |e, w, cx| {
                                if (right.menu)(src, cx) {
                                    open(e.position, w, cx);
                                }
                            }),
                    })
            }))
            .when_some(self.reorder.clone(), |d, f| {
                let drag = RowDrag {
                    table: self.key.clone(),
                    row: src,
                };
                let name: SharedString = (self.text)(src, 1.min(self.cols.len() - 1), cx).into();
                let (key, me) = (self.key.clone(), self.clone());
                d.on_drag(drag, move |_, _, _, cx| cx.new(|_| DragHint(name.clone())))
                    .can_drop({
                        let key = key.clone();
                        move |d, _, _| d.downcast_ref::<RowDrag>().is_some_and(|d| d.table == key)
                    })
                    .drag_over::<RowDrag>(move |s, _, _, _| s.border_t_2().border_color(accent))
                    .on_drop(move |d: &RowDrag, _, cx| {
                        // Dropped on a row: it takes that row's place.
                        let below = d.row < src;
                        if let Some(msg) = f(d.row, src, below) {
                            me.core.update(cx, |c, cx| c.send(msg, cx));
                        }
                    })
            })
            .map(|d| match &self.decorate {
                Some(f) => f(d, src, &p),
                None => d,
            })
            .into_any_element()
    }
}

/// Shortened for the menu label (30 characters).
fn short(s: &str) -> String {
    let s = s.replace(['\n', '\r', '\t'], " ");
    if s.chars().count() > 30 {
        format!("{}...", s.chars().take(30).collect::<String>())
    } else {
        s
    }
}

impl Grid {
    fn measure(
        &mut self,
        text: &str,
        bold: bool,
        mono: Option<&SharedString>,
        window: &Window,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        if self.measured.len() > 20_000 {
            self.measured.clear();
        }
        let key = (text.to_string(), bold, mono.is_some());
        if let Some(w) = self.measured.get(&key) {
            return *w;
        }
        let mut style = window.text_style();
        if bold {
            style.font_weight = FontWeight::SEMIBOLD;
        }
        if let Some(font) = mono {
            style.font_family = font.clone();
        }
        let size = style.font_size.to_pixels(window.rem_size());
        let line: SharedString = text.replace(['\n', '\r'], " ").into();
        let run = style.to_run(line.len());
        let w: f32 = window
            .text_system()
            .layout_line(line, size, &[run], None)
            .width
            .into();
        self.measured.insert(key, w);
        w
    }
}

impl RenderOnce for Table {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let st = window.use_keyed_state(self.key.clone(), cx, |_, _| Grid {
            room: 0.0,
            manual: Vec::new(),
            drag: None,
            list: UniformListScrollHandle::new(),
            across: ScrollHandle::new(),
            values: None,
            measured: HashMap::new(),
        });
        let n = self.cols.len();
        let ctl = self.ctl;
        let sample: Vec<Vec<String>> = ctl
            .rows
            .iter()
            .take(300)
            .map(|&r| {
                (0..n)
                    .map(|c| match self.cols[c].width {
                        Some(_) => String::new(),
                        None => (ctl.text)(r, c, cx),
                    })
                    .collect()
            })
            .collect();
        let filter_row = ctl.filters.is_some() && self.cols.iter().any(|c| c.filter);
        let mono = cx.theme().mono_font_family.clone();
        let widths = st.update(cx, |s, _| {
            s.manual.resize(n, None);
            let (mut want, mut least) = (Vec::new(), Vec::new());
            for (c, col) in self.cols.iter().enumerate() {
                let caret = if col.sort { 18.0 } else { 2.0 };
                let head = s.measure(&col.title, true, None, window) + caret + 2.0 * CELL_PAD;
                match col.width {
                    Some(w) => {
                        want.push(w);
                        least.push(match col.least {
                            Some(l) => l.max(head).min(w),
                            None if col.grow => head.min(w),
                            None => w,
                        });
                    }
                    None => {
                        let font = col.mono.then_some(&mono);
                        // Names are drawn bold.
                        let bold = col.least == Some(KEEP);
                        let body = sample
                            .iter()
                            .map(|r| s.measure(&r[c], bold, font, window))
                            .fold(0.0, f32::max)
                            * if col.mono { 1.0 } else { 1.05 }
                            + col.beside
                            + 2.0 * CELL_PAD
                            + 2.0;
                        let w = head.max(body).clamp(40.0, 420.0);
                        want.push(w);
                        least.push(head.max(col.least.unwrap_or(0.0)).clamp(30.0, w));
                    }
                }
            }
            let mut grow: Vec<bool> = self.cols.iter().map(|c| c.grow).collect();
            // Short texts only: every text column takes its part, buttons do not.
            if !grow.contains(&true) && (0..n).all(|i| want[i] < 100.0) {
                grow = self.cols.iter().map(|c| c.width.is_none()).collect();
            }
            // The bar of a table that scrolls itself.
            let bar = if self.kind == Kind::Fill { 12.0 } else { 0.0 };
            fill_widths(&want, &least, &s.manual, &grow, s.room - bar)
        });
        let total: f32 = widths.iter().sum();
        let (room, list, across, dragging) = {
            let s = st.read(cx);
            (s.room, s.list.clone(), s.across.clone(), s.drag.is_some())
        };
        // A narrow table starts in continuous mode (#152), once.
        if let Some(g) = &self.paging
            && !g.pager.mode_set
            && room > 0.0
        {
            let (core, edit) = (self.core.clone(), g.edit.clone());
            window.defer(cx, move |_, cx| {
                core.update(cx, |c, cx| {
                    edit(&mut c.state.drafts, &mut |p| p.start_mode(room));
                    cx.notify();
                });
            });
        }
        if let Some(i) = self.scroll_to {
            list.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        let kind = self.kind;
        let rows = Rc::new(Rows {
            core: self.core.clone(),
            key: self.key.clone(),
            title: self.title,
            cols: self.cols.clone(),
            widths: widths.clone(),
            row_h: self.row_h,
            rows: ctl.rows,
            export: self.export_rows,
            text: ctl.text,
            cell: self.cell,
            menu: self.menu,
            right: self.right,
            decorate: self.decorate,
            click: self.click,
            selected: self.selected,
            reorder: self.reorder,
            filters: ctl.filters,
            set_filter: ctl.set_filter,
            own: self.own,
        });
        let head = header(
            &rows,
            &st,
            ctl.sort,
            ctl.on_sort,
            ctl.all.as_ref(),
            filter_row,
            cx,
        );
        let count = rows.rows.len();
        let more = self.paging.as_ref().and_then(|g| {
            if let Some(load) = &g.load {
                let known = g.total.unwrap_or(usize::MAX / 2);
                let more = g.pager.wants_more(known, true, true);
                return more.then(|| (None, Some(load.clone()), known));
            }
            let total = g.total.filter(|_| g.changed.is_none())?;
            g.pager
                .wants_more(total, true, true)
                .then(|| (Some(g.edit.clone()), g.changed.clone(), total))
        });
        let body = match kind {
            Kind::Simple => div()
                .flex()
                .flex_col()
                .children((0..count).map(|i| rows.row(i, cx)))
                .into_any_element(),
            Kind::Fill => {
                let rows = rows.clone();
                uniform_list("rows", count, move |range, w, cx| {
                    // Continuous mode (#152): the end is near, load more.
                    if let Some((edit, changed, total)) = more.clone()
                        && range.end + 3 >= count
                    {
                        let core = rows.core.clone();
                        w.defer(cx, move |_, cx| {
                            core.update(cx, |c, cx| {
                                if let Some(edit) = edit {
                                    edit(&mut c.state.drafts, &mut |p| {
                                        p.more(total);
                                    });
                                }
                                match changed {
                                    Some(msg) => c.send(msg, cx),
                                    None => cx.notify(),
                                }
                            });
                        });
                    }
                    range.map(|i| rows.row(i, cx)).collect()
                })
                .track_scroll(&list)
                .flex_1()
                .min_h_0()
                .into_any_element()
            }
        };
        let t = cx.theme();
        let empty = (count == 0 && rows.filtered()).then(|| {
            div()
                .p_2()
                .text_color(t.muted_foreground)
                .child("No rows match the filters.")
        });
        let grid = div()
            .id("across")
            .track_scroll(&across)
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .w_full()
            .when(kind == Kind::Fill, |d| d.flex_1().min_h_0())
            .child(
                div()
                    .w(px(total.max(room)))
                    .when(kind == Kind::Fill, |d| d.h_full())
                    .flex()
                    .flex_col()
                    .child(head)
                    .children(empty)
                    .child(body),
            );
        div()
            .id(self.key.clone())
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .map(|d| match kind {
                Kind::Fill => d.size_full().min_h_0(),
                // Never squeezed by the page it scrolls with.
                Kind::Simple => d.flex_none(),
            })
            .rounded(px(4.))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .bg(t.table)
            .child(tracker(st.clone(), dragging))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .when(kind == Kind::Fill, |d| d.flex_1().min_h_0())
                    .child(grid)
                    .when(kind == Kind::Fill, |d| d.vertical_scrollbar(&list))
                    .when(total > room + 1.0, |d| d.horizontal_scrollbar(&across)),
            )
            .children(self.paging.map(|g| pager_bar(&self.core, g, room, cx)))
    }
}

/// Measures the room, and follows a column border that is dragged.
fn tracker(st: Entity<Grid>, dragging: bool) -> impl IntoElement {
    let paint = st.clone();
    canvas(
        move |b, _, cx| {
            st.update(cx, |s, cx| {
                let w: f32 = b.size.width.into();
                if (s.room - w).abs() > 0.5 {
                    s.room = w;
                    cx.notify();
                }
            });
        },
        move |_, _, w, _| {
            if !dragging {
                return;
            }
            let (moving, up) = (paint.clone(), paint);
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    moving.update(cx, |s, cx| {
                        if let Some((c, from, base)) = s.drag {
                            let by: f32 = (e.position.x - from).into();
                            s.manual[c] = Some((base + by).clamp(30.0, 2000.0));
                            cx.notify();
                        }
                    });
                }
            });
            w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    up.update(cx, |s, cx| {
                        s.drag = None;
                        cx.notify();
                    });
                }
            });
        },
    )
    .absolute()
    .size_full()
}

#[allow(clippy::too_many_arguments)]
fn header(
    rows: &Rc<Rows>,
    st: &Entity<Grid>,
    sort: Option<(usize, Dir)>,
    on_sort: Rc<dyn Fn(usize, &mut App)>,
    all: Option<&Rc<Vec<usize>>>,
    filter_row: bool,
    cx: &mut App,
) -> Div {
    let cells: Vec<AnyElement> = (0..rows.cols.len())
        .map(|c| {
            let boxed = filter_row.then(|| filter_box(rows, st, c, all, cx));
            let title = title_cell(rows, st, c, sort, on_sort.clone(), cx);
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(rows.widths[c]))
                .children(boxed)
                .child(title)
                .into_any_element()
        })
        .collect();
    let t = cx.theme();
    let (filter_bg, line) = (pal(cx).filter_row, t.ring);
    div()
        .relative()
        .flex()
        .flex_none()
        .w_full()
        .bg(t.table_head)
        .text_color(t.table_head_foreground)
        .border_b_1()
        .border_color(line)
        .when(filter_row, |d| {
            // The filter row's own blue above the navy titles (#223).
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(FILTER_H))
                    .bg(filter_bg),
            )
        })
        .children(cells)
}

fn title_cell(
    rows: &Rc<Rows>,
    st: &Entity<Grid>,
    c: usize,
    sort: Option<(usize, Dir)>,
    on_sort: Rc<dyn Fn(usize, &mut App)>,
    cx: &App,
) -> Div {
    let col = &rows.cols[c];
    let (over, over_text) = (cx.theme().primary_hover, cx.theme().primary_foreground);
    let caret = sort.filter(|(s, _)| *s == c).map(|(_, d)| match d {
        Dir::Asc => icons::CARET_UP,
        Dir::Desc => icons::CARET_DOWN,
    });
    let tip = col.tip.clone().or_else(|| {
        col.sort
            .then(|| "Click to sort (again to reverse, a third time for the original order)".into())
    });
    let me = rows.clone();
    let (grab, fit) = (st.clone(), st.clone());
    let width = rows.widths[c];
    let title = div()
        .id(("head", c))
        .role(Role::ColumnHeader)
        .test_support()
        .aria_label(format!("Sort by {}", col.label()))
        .size_full()
        .flex()
        .items_center()
        .justify_between()
        .px(px(CELL_PAD))
        .overflow_hidden()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().truncate().child(col.title.clone()))
        .children(caret.map(|g| icon(g).text_size(px(11.))))
        .when(col.sort, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(over).text_color(over_text))
                .on_click(move |_, _, cx| on_sort(c, cx))
        })
        .when_some(tip, |d, tip| {
            d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        })
        .on_mouse_down(MouseButton::Right, move |e, w, cx| {
            let auto = fit.clone();
            let mut items = vec![
                Item::run(
                    icons::COLUMNS,
                    "Auto-fit columns",
                    Rc::new(move |cx| {
                        auto.update(cx, |s, cx| {
                            s.manual.fill(None);
                            cx.notify();
                        });
                    }),
                ),
                Item::Sep,
            ];
            items.extend(me.default_items(None, cx));
            menu::open(&me.core, &items, e.position, w, cx);
            cx.stop_propagation();
        });
    div().relative().h(px(rows.row_h)).child(title).child(
        // The border: drag for a width, double-click for automatic.
        div()
            .id(("border", c))
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(6.))
            .cursor(CursorStyle::ResizeColumn)
            .border_r_1()
            .border_color(HEAD_LINE)
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                grab.update(cx, |s, cx| {
                    if e.click_count == 2 {
                        s.manual[c] = None;
                    } else {
                        s.drag = Some((c, e.position.x, width));
                    }
                    cx.notify();
                });
            }),
    )
}

fn filter_box(
    rows: &Rc<Rows>,
    st: &Entity<Grid>,
    c: usize,
    all: Option<&Rc<Vec<usize>>>,
    cx: &mut App,
) -> Div {
    let slot = div().relative().h(px(FILTER_H)).p(px(4.));
    if !rows.cols[c].filter {
        return slot;
    }
    let filters = rows.filters.as_deref().unwrap_or_default();
    let now = filters.get(c).cloned().unwrap_or_default();
    let set = rows.set_filter.clone();
    let on = !now.trim().is_empty();
    // The values the other boxes let through, read when the list opens.
    let src = all.unwrap_or(&rows.rows).clone();
    let (me, state) = (rows.clone(), st.clone());
    let field = {
        let p = P::new(&rows.core, cx);
        let done = rows.clone();
        p.field(("filter", c), &now, move |d, text| set(d, c, text))
            .small()
            .on_enter(move |cx| done.filter_done(cx))
    };
    let color = if on {
        pal(cx).accent.into()
    } else {
        cx.theme().muted_foreground
    };
    let open = st.read(cx).values.as_ref().is_some_and(|v| v.col == c);
    let list = open.then(|| value_list(rows, st, c, on, cx));
    let t = cx.theme();
    slot.child(
        div()
            .id(("filter-tip", c))
            .flex()
            .items_center()
            .size_full()
            .rounded(px(4.))
            .bg(t.background)
            .text_color(t.foreground)
            .border_1()
            .border_color(t.border)
            .child(div().flex_1().min_w_0().child(field))
            .child(
                div()
                    .id(("values", c))
                    .role(Role::Button)
                    .test_support()
                    .aria_label(format!("Values of {}", rows.cols[c].label()))
                    .flex_none()
                    .px_0p5()
                    .cursor_pointer()
                    .text_color(color)
                    .child(icon(icons::FUNNEL).text_size(px(12.)))
                    .on_click(move |_, w, cx| {
                        let was = state.read(cx).values.as_ref().map(|v| v.col);
                        if was == Some(c) {
                            state.update(cx, |s, cx| {
                                s.values = None;
                                cx.notify();
                            });
                            return;
                        }
                        let filters = me.filters.clone().unwrap_or_default();
                        let cells: Vec<String> = src
                            .iter()
                            .filter(|&&r| {
                                grid::row_matches_except(&|k| (me.text)(r, k, cx), &filters, c)
                            })
                            .map(|&r| (me.text)(r, c, cx))
                            .collect();
                        let values = grid::distinct_values(
                            cells.iter().map(String::as_str),
                            grid::VALUES_CAP,
                        );
                        open_values(&state, c, values, w, cx);
                    }),
            )
            .tooltip(|w, cx| Tooltip::new(HINT).build(w, cx)),
    )
    .children(list)
}

fn open_values(
    st: &Entity<Grid>,
    col: usize,
    values: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
    query.update(cx, |q, cx| q.focus(window, cx));
    st.update(cx, |s, cx| {
        cx.subscribe(&query, |s: &mut Grid, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                if let Some(v) = &mut s.values {
                    v.at = 0;
                }
                cx.notify();
            }
        })
        .detach();
        s.values = Some(Values {
            col,
            query,
            at: 0,
            values,
        });
        cx.notify();
    });
}

/// The value list under a filter box: a search field and the column's values.
fn value_list(
    rows: &Rc<Rows>,
    st: &Entity<Grid>,
    c: usize,
    filtered: bool,
    cx: &mut App,
) -> AnyElement {
    let Some(v) = st.read(cx).values.as_ref() else {
        return div().into_any_element();
    };
    let (query, at, capped) = (v.query.clone(), v.at, v.values.len() >= grid::VALUES_CAP);
    let typed = query.read(cx).value();
    let shown: Vec<String> = grid::search_values(&v.values, &typed)
        .into_iter()
        .map(String::from)
        .collect();
    let last = shown.len();
    // A value (exact), or `None` = clear.
    let pick: Rc<dyn Fn(Option<String>, &mut App)> = {
        let (rows, set, st) = (rows.clone(), rows.set_filter.clone(), st.clone());
        Rc::new(move |value, cx| {
            let text = value.map(|v| grid::exact_filter(&v)).unwrap_or_default();
            rows.core
                .update(cx, |core, _| set(&mut core.state.drafts, c, text));
            rows.filter_done(cx);
            st.update(cx, |s, cx| {
                s.values = None;
                cx.notify();
            });
        })
    };
    let t = cx.theme();
    let row = |n: usize, name: String, text: AnyElement| {
        div()
            .id(("value", n))
            .role(Role::ListBoxOption)
            .test_support()
            .aria_label(name)
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.))
            .px_1p5()
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|s| s.bg(t.accent))
            .when(n == at, |d| d.bg(t.primary.opacity(0.45)))
            .child(div().truncate().child(text))
    };
    let clear = pick.clone();
    let list = div()
        .id("value-list")
        .max_h(px(24. * 5.5))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(
            row(
                0,
                "Clear filter".into(),
                icons::label(icons::X, "Clear filter").into_any_element(),
            )
            .when(!filtered, |d| d.opacity(0.5))
            .on_click(move |_, _, cx| clear(None, cx)),
        )
        .when(shown.is_empty(), |d| {
            d.child(
                div()
                    .text_color(t.muted_foreground)
                    .child("No values match"),
            )
        })
        .children(shown.iter().enumerate().map(|(k, v)| {
            let (pick, value) = (pick.clone(), v.clone());
            let text = if v.is_empty() {
                div()
                    .italic()
                    .text_color(t.muted_foreground)
                    .child("(empty)")
                    .into_any_element()
            } else {
                v.replace(['\n', '\r'], " ").into_any_element()
            };
            row(k + 1, v.clone(), text).on_click(move |_, _, cx| pick(Some(value.clone()), cx))
        }));
    let (keys, out) = (st.clone(), st.clone());
    let width = rows.widths[c].max(220.0);
    deferred(
        anchored().snap_to_window_with_margin(px(8.)).child(
            div()
                .id("values")
                .occlude()
                .mt(px(FILTER_H))
                .w(px(width))
                .p_1()
                .flex()
                .flex_col()
                .gap_1()
                .rounded(px(6.))
                .border_1()
                .border_color(t.border)
                .bg(t.popover)
                .text_color(t.popover_foreground)
                .shadow_lg()
                .capture_key_down(move |e, _, cx| {
                    let to = match e.keystroke.key.as_str() {
                        "down" => (at + 1).min(last),
                        "up" => at.saturating_sub(1),
                        "enter" => {
                            cx.stop_propagation();
                            match at {
                                0 if filtered => pick(None, cx),
                                0 => {}
                                n => pick(shown.get(n - 1).cloned(), cx),
                            }
                            return;
                        }
                        "escape" => {
                            cx.stop_propagation();
                            keys.update(cx, |s, cx| {
                                s.values = None;
                                cx.notify();
                            });
                            return;
                        }
                        _ => return,
                    };
                    cx.stop_propagation();
                    keys.update(cx, |s, cx| {
                        if let Some(v) = &mut s.values {
                            v.at = to;
                        }
                        cx.notify();
                    });
                })
                .on_mouse_down_out(move |_, _, cx| {
                    out.update(cx, |s, cx| {
                        s.values = None;
                        cx.notify();
                    });
                })
                .child(Input::new(&query))
                .child(list)
                .when(capped, |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.muted_foreground)
                            .child(format!(
                                "First {} values; type in the filter box for others",
                                grid::VALUES_CAP
                            )),
                    )
                }),
        ),
    )
    .with_priority(5)
    .into_any_element()
}

/// Record info left; rows per page, page buttons and the mode right.
fn pager_bar(core: &Entity<Core>, g: Paging, room: f32, cx: &App) -> Div {
    let p = P::new(core, cx);
    let pg = &g.pager;
    let known = g.total.unwrap_or(usize::MAX / 2);
    let info = match g.total {
        Some(t) => pg.record_info(t),
        None => {
            let (s, e, _) = pg.range(known);
            format!("Record [{} - {e}] of many", s + 1)
        }
    };
    // Runs a change of the pager; `true` = the rows changed.
    let run = |f: Rc<dyn Fn(&mut Pager) -> bool>| {
        let (core, edit, changed) = (core.clone(), g.edit.clone(), g.changed.clone());
        move |cx: &mut App| {
            core.update(cx, |c, cx| {
                let mut moved = false;
                edit(&mut c.state.drafts, &mut |p| moved = f(p));
                match &changed {
                    Some(msg) if moved => c.send(msg.clone(), cx),
                    _ => cx.notify(),
                }
            });
        }
    };
    let pages = pg.pages(known);
    let first = pg.page.min(pages - 1) == 0;
    let last = g.total.is_some() && pg.page + 1 >= pages;
    let over = cx.theme().primary_hover;
    let nav = |id: &'static str, glyph: &'static str, two: bool, tip: &'static str, on: bool, f| {
        let go = run(f);
        div()
            .id(id)
            .role(Role::Button)
            .test_support()
            .aria_label(tip)
            .flex()
            .items_center()
            .px_1p5()
            .h(px(22.))
            .rounded(px(4.))
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .child(icon(glyph))
            .when(two, |d| d.child(icon(glyph)))
            .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
            .map(|d| {
                if on {
                    d.cursor_pointer()
                        .hover(|s| s.bg(over))
                        .on_click(move |_, _, cx| go(cx))
                } else {
                    d.opacity(0.45)
                }
            })
            .into_any_element()
    };
    let to = |go: Go| -> Rc<dyn Fn(&mut Pager) -> bool> { Rc::new(move |p| p.go(go, known)) };
    let (size, page) = (g.edit.clone(), g.edit.clone());
    let mut controls = vec![
        pg.size_label().into_any_element(),
        div()
            .w(px(56.))
            .child(
                p.field("rows-per-page", &pg.per_page_text, move |d, t| {
                    size(d, &mut |p| p.per_page_text = t.clone())
                })
                .placeholder("100")
                .small()
                .on_commit(run(Rc::new(Pager::apply_per_page))),
            )
            .into_any_element(),
    ];
    if !pg.continuous {
        controls.extend([
            nav(
                "first",
                icons::CARET_LEFT,
                true,
                "First page",
                !first,
                to(Go::First),
            ),
            nav(
                "prev",
                icons::CARET_LEFT,
                false,
                "Previous page",
                !first,
                to(Go::Prev),
            ),
            "Page".into_any_element(),
            div()
                .w(px(48.))
                .child(
                    p.field("page", &pg.page_text, move |d, t| {
                        page(d, &mut |p| p.page_text = t.clone());
                    })
                    .small()
                    .on_commit(run(Rc::new(move |p| p.apply_page(known)))),
                )
                .into_any_element(),
            match g.total {
                Some(_) => format!("of {pages}"),
                None => "of many".into(),
            }
            .into_any_element(),
            nav(
                "next",
                icons::CARET_RIGHT,
                false,
                "Next page",
                !last,
                to(Go::Next),
            ),
            nav(
                "last",
                icons::CARET_RIGHT,
                true,
                "Last page",
                !last && g.total.is_some(),
                to(Go::Last),
            ),
        ]);
    }
    let toggle: Rc<dyn Fn(&mut Pager) -> bool> = Rc::new(|p| {
        p.toggle();
        true
    });
    controls.push(if pg.continuous {
        nav(
            "mode",
            icons::LIST_NUMBERS,
            false,
            "Switch to pages",
            true,
            toggle,
        )
    } else {
        nav(
            "mode",
            icons::INFINITY,
            false,
            "Switch to continuous (load more rows on scroll)",
            true,
            toggle,
        )
    });
    let ask = pg.ask.map(|n| {
        let (yes, no) = (
            run(Rc::new(|p| p.answer(true))),
            run(Rc::new(|p| p.answer(false))),
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(pal(cx).warning)
            .child(format!("{n} rows per page makes the list slow. Continue?"))
            .child(p.link("size-yes", "Yes").on_click(move |_, _, cx| yes(cx)))
            .child(p.link("size-no", "No").on_click(move |_, _, cx| no(cx)))
    });
    let wide = room >= 560.0;
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(PAGER_H))
        .px_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(p.note(info))
        .children(ask)
        .when(wide, |d| d.child(div().flex_1()))
        .children(controls)
}

#[cfg(test)]
mod tests {
    use super::fill_widths;

    #[test]
    fn spare_room_goes_to_the_columns_that_grow() {
        let w = fill_widths(
            &[50.0, 100.0],
            &[40.0, 40.0],
            &[None, None],
            &[false, true],
            300.0,
        );
        assert_eq!(w, [50.0, 250.0]);
    }

    #[test]
    fn a_width_set_by_hand_stays_and_others_shrink_to_their_titles() {
        let w = fill_widths(
            &[200.0, 200.0],
            &[50.0, 50.0],
            &[Some(120.0), None],
            &[false, false],
            100.0,
        );
        assert_eq!(w, [120.0, 50.0], "then the table scrolls sideways");
    }

    #[test]
    fn without_a_growing_column_long_text_takes_the_room() {
        let none = [None, None, None];
        let w = fill_widths(
            &[40.0, 150.0, 60.0],
            &[40.0, 60.0, 60.0],
            &none,
            &[false; 3],
            400.0,
        );
        assert_eq!(w, [40.0, 300.0, 60.0]);
    }
}
