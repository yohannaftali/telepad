//! Database windows (#52–#54), HeidiSQL style: the login, then a tree of
//! databases, schemas and tables on the left and Host / Database / Table /
//! Data / Query on the right, the SQL log below. The dialogs are in
//! `database_dialogs.rs`, the structure editor in `database_structure.rs`.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use gpui_kit::base::input::Escape;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::db::{
    DbDraft, DbId, DbMsg, DbSession, DbStatus, DbTab, ExportForm, RowRef, SchemaNode, log_matches,
};
use telepad_app::grid::{Dir, Format as TableFormat};
use telepad_app::{Drafts, Model, Msg};
use telepad_core::config::LOCAL_ALIAS;
use telepad_core::db::compress::Compression;
use telepad_core::db::io::{Format, Scope};
use telepad_core::db::{
    Cell, ColumnDefault, Engine, Grid, TableInfo, TableKind, TableRef, human_size,
};

use crate::core::Core;
use crate::files_panel::{outcome, when};
use crate::icons::{self, icon, label};
use crate::menu::{self, Item};
use crate::table::{Col, Controlled, Kind, Table};
use crate::text_editor::{self, Kind as Text};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Edge, Fold, P, copies, tool, wrap};

const ROW_H: f32 = 24.0;
/// Characters of a value shown in a grid cell.
const SHOWN: usize = 200;

pub fn db(m: DbMsg) -> Msg {
    Msg::Db(m)
}

pub fn on(d: &mut Drafts, id: DbId, f: impl FnOnce(&mut DbDraft)) {
    if let Some(d) = d.db.get_mut(&id) {
        f(d);
    }
}

fn session(m: &Model, id: DbId) -> Option<&DbSession> {
    m.db.iter().find(|s| s.id == id)
}

/// Every open database window: which nodes of its tree are open, the sizes of
/// its parts.
#[derive(Default)]
pub struct Dbs(HashMap<DbId, Entity<Browser>>);

impl Global for Dbs {}

pub fn page(p: &P<'_>, id: DbId) -> AnyElement {
    Host {
        core: p.core.clone(),
        id,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Host {
    core: Entity<Core>,
    id: DbId,
}

impl RenderOnce for Host {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let known = cx.default_global::<Dbs>().0.get(&self.id).cloned();
        let view = known.unwrap_or_else(|| {
            let v = cx.new(|cx| Browser::new(self.core, self.id, cx));
            cx.default_global::<Dbs>().0.insert(self.id, v.clone());
            v
        });
        div().size_full().child(view)
    }
}

/// A node of the tree: database, schema (empty: the database itself).
type Node = (String, String);

pub struct Browser {
    core: Entity<Core>,
    me: WeakEntity<Browser>,
    id: DbId,
    open: BTreeSet<Node>,
    /// The database opened by itself when it became the current one.
    current: Option<String>,
    tree_w: f32,
    log_h: f32,
    query_h: f32,
    log: ListState,
    /// What the log list was made for: lines, filter.
    logged: (usize, String),
    /// The list of columns to show is open.
    pub columns: bool,
    _sub: Subscription,
}

impl Browser {
    fn new(core: Entity<Core>, id: DbId, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&core, move |_, core, cx| {
            if session(&core.read(cx).state.model, id).is_none() {
                cx.defer(move |cx| {
                    cx.default_global::<Dbs>().0.remove(&id);
                });
            }
            // Drawn again with its page (`desk::PageView`, #296).
        });
        Self {
            core,
            me: cx.weak_entity(),
            id,
            open: BTreeSet::new(),
            current: None,
            tree_w: 270.0,
            log_h: 180.0,
            query_h: 240.0,
            log: ListState::new(0, ListAlignment::Bottom, px(300.)),
            logged: (0, String::new()),
            columns: false,
            _sub: sub,
        }
    }

    /// A click that changes this view.
    fn click(
        &self,
        f: impl Fn(&mut Browser, &mut Context<Browser>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let me = self.me.clone();
        move |_, _, cx| {
            let _ = me.update(cx, |b, cx| {
                f(b, cx);
                cx.notify();
            });
        }
    }

    fn edge(&self, id: &'static str, rows: bool, size: f32, most: f32) -> Edge {
        let me = self.me.clone();
        Edge::new(id, rows, size, 60.0..most, move |v, cx| {
            let _ = me.update(cx, |b, cx| {
                match id {
                    "tree-edge" => b.tree_w = v,
                    "log-edge" => b.log_h = v,
                    _ => b.query_h = v,
                }
                cx.notify();
            });
        })
    }

    // ---------------------------------------------------------------- login

    fn login(&self, p: &P<'_>, s: &DbSession, d: &DbDraft) -> Div {
        let id = self.id;
        let busy = s.status == DbStatus::Connecting;
        let t = &s.target;
        let local = t.host == LOCAL_ALIAS;
        let place = match (t.container.is_empty(), local) {
            (true, true) => "installed on this computer".to_string(),
            (true, false) => "installed on the host".to_string(),
            (false, _) => format!("container {}", t.container),
        };
        let how = if local {
            format!(
                "{}:{} directly on this computer (no SSH)",
                t.address, t.port
            )
        } else {
            format!(
                "{}:{} through the SSH login of {} — no port is opened",
                t.address, t.port, t.host
            )
        };
        let row = |name: &'static str, e: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(90.)).flex_none().child(name))
                .child(div().flex_1().child(e))
        };
        let connect = p.sends(db(DbMsg::Connect(id)));
        let store = match &s.store {
            Some(Ok(())) => {
                "Windows Credential Manager / macOS Keychain / Secret Service (GNOME Keyring, \
                 KWallet). Never written to telepad.db."
                    .to_string()
            }
            Some(Err(e)) => format!("{e} — the password is asked each time"),
            None => "Checking the password store…".into(),
        };
        let saved = s.saved_password && d.save_password;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt_6()
            .child(
                div()
                    .w(px(520.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        label(icons::DATABASE, t.title())
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(p.note(format!("{} · {place} · {how}", t.engine.title())))
                    .child(row(
                        "User",
                        p.field("db-user", &d.user, move |d, t| on(d, id, |d| d.user = t))
                            .read_only(busy)
                            .into_any_element(),
                    ))
                    .child(row(
                        "Password",
                        p.field("db-pass", d.password.expose(), move |d, t| {
                            on(d, id, |d| d.password.set(t));
                        })
                        .masked()
                        .focused()
                        .placeholder(if saved { "(saved — leave empty)" } else { "" })
                        .read_only(busy)
                        .on_enter(move |cx| connect(cx))
                        .into_any_element(),
                    ))
                    .child(row(
                        "Database",
                        p.field("db-name", &d.database, move |d, t| {
                            on(d, id, |d| d.database = t);
                        })
                        .placeholder(match t.engine {
                            Engine::MySql => "optional",
                            Engine::Postgres => "optional (postgres)",
                        })
                        .read_only(busy)
                        .into_any_element(),
                    ))
                    .child(row(
                        "",
                        Checkbox::new("db-save")
                            .label("Save password in the system password store")
                            .tooltip(store)
                            .checked(d.save_password)
                            .disabled(busy || !matches!(s.store, Some(Ok(()))))
                            .on_click(p.edit(move |d, yes: &bool| {
                                on(d, id, |d| d.save_password = *yes);
                            }))
                            .into_any_element(),
                    ))
                    .child(row("", read_only(p, s, "Read-only").into_any_element()))
                    .children(match &s.store {
                        Some(Err(e)) => Some(p.note(e.to_string()).text_size(px(12.))),
                        _ => None,
                    })
                    .child(
                        wrap()
                            .child(
                                p.act("db-connect", Act::Add, icons::PLUGS, "Connect")
                                    .disabled(busy)
                                    .on_click(p.send(db(DbMsg::Connect(id)))),
                            )
                            .map(|w| {
                                if busy {
                                    return w
                                        .child(Spinner::new())
                                        .child("Opening the SSH tunnel and logging in…");
                                }
                                w.child(
                                    p.act(
                                        "db-forget",
                                        Act::Danger,
                                        icons::TRASH,
                                        "Forget saved connection",
                                    )
                                    .tooltip("Delete the saved user, database and password")
                                    .on_click(p.send(db(DbMsg::Forget(id)))),
                                )
                            }),
                    )
                    .children(s.error.as_ref().map(|e| p.red(e.to_string())))
                    .children(s.notice.as_ref().map(|n| p.note(n.to_string()))),
            )
    }

    // ----------------------------------------------------------------- tree

    fn tree(&self, p: &P<'_>, s: &DbSession, d: &DbDraft) -> Div {
        let id = self.id;
        let filter = d.tree_filter.trim().to_lowercase();
        let hit = |n: &str| filter.is_empty() || n.to_lowercase().contains(&filter);
        let mut rows = Vec::new();
        for n in &s.databases {
            let name = &n.info.name;
            let inside = n
                .schemas
                .iter()
                .flatten()
                .any(|x| x.tables.iter().flatten().any(|t| hit(&t.name)));
            if !hit(name) && !inside {
                continue;
            }
            let found = !filter.is_empty() && inside;
            let node = (name.clone(), String::new());
            let open = found || self.open.contains(&node);
            let current = s.current.as_ref().is_some_and(|(c, _)| c == name);
            rows.push(self.node(p, s, node, open, current, n.info.size));
            if !open {
                continue;
            }
            if n.loading && n.schemas.is_none() {
                rows.push(wrap().pl_6().child(Spinner::new()).into_any_element());
            }
            for x in n.schemas.iter().flatten() {
                if !s.engine().has_schemas() {
                    self.tables(p, s, name, x, 1, &hit, &mut rows);
                    continue;
                }
                let node = (name.clone(), x.name.clone());
                let open = found || self.open.contains(&node);
                let on = s.current.as_ref() == Some(&node);
                rows.push(self.node(p, s, node, open, on, None));
                if open {
                    self.tables(p, s, name, x, 2, &hit, &mut rows);
                }
            }
        }
        div()
            .flex_none()
            .w(px(self.tree_w))
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                p.field("tree-filter", &d.tree_filter, move |d, t| {
                    on(d, id, |d| d.tree_filter = t);
                })
                .placeholder("Filter databases and tables"),
            )
            .child(
                div()
                    .id("tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    /// A database or a schema: a click opens or closes it and makes it the
    /// current one.
    fn node(
        &self,
        p: &P<'_>,
        s: &DbSession,
        node: Node,
        open: bool,
        current: bool,
        size: Option<u64>,
    ) -> AnyElement {
        let id = self.id;
        let (database, schema) = node.clone();
        let is_schema = !schema.is_empty();
        let (name, glyph) = if is_schema {
            (schema.clone(), icons::FOLDER)
        } else {
            (database.clone(), icons::DATABASE)
        };
        let select = if is_schema {
            DbMsg::SelectSchema {
                id,
                database: database.clone(),
                schema: schema.clone(),
            }
        } else {
            DbMsg::SelectDatabase {
                id,
                database: database.clone(),
            }
        };
        let (me, core) = (self.me.clone(), p.core.clone());
        let (menu_core, select2) = (p.core.clone(), select.clone());
        // PostgreSQL: tables, dumps and files belong to a schema.
        let whole = is_schema || !s.engine().has_schemas();
        let read_only = s.read_only;
        let caret = if open {
            icons::CARET_DOWN
        } else {
            icons::CARET_RIGHT
        };
        let t = p.cx.theme();
        div()
            .id(SharedString::from(format!("node:{database}:{schema}")))
            .role(Role::TreeItem)
            .test_support()
            .aria_label(name.clone())
            .flex()
            .items_center()
            .gap_1()
            .h(px(25.))
            .pl(px(if is_schema { 18.0 } else { 2.0 }))
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|s| s.bg(t.table_hover))
            .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(icon(caret).text_size(px(11.)))
            .child(label(glyph, name).min_w_0())
            .when_some(size, |d, n| {
                d.tooltip(move |w, cx| Tooltip::new(human_size(n)).build(w, cx))
            })
            .on_click(move |_, _, cx| {
                let _ = me.update(cx, |b, cx| {
                    if !b.open.remove(&node) {
                        b.open.insert(node.clone());
                    }
                    cx.notify();
                });
                core.update(cx, |c, cx| c.send(db(select.clone()), cx));
            })
            .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                cx.stop_propagation();
                let p = P::new(&menu_core, cx);
                let c = pal(p.cx);
                let mut items = Vec::new();
                let at = || (database.clone(), schema.clone());
                if whole {
                    let (database, schema) = at();
                    items.push(
                        Item::new(
                            &p,
                            icons::PLUS,
                            "New table…",
                            db(DbMsg::NewTable {
                                id,
                                database,
                                schema,
                            }),
                        )
                        .color(c.green)
                        .enabled(!read_only),
                    );
                    let (database, schema) = at();
                    items.push(Item::new(
                        &p,
                        icons::EXPORT,
                        "Export database…",
                        db(DbMsg::DumpOpen {
                            id,
                            database,
                            schema,
                        }),
                    ));
                    let (database, schema) = at();
                    items.push(
                        Item::new(
                            &p,
                            icons::PLAY,
                            "Run SQL file…",
                            db(DbMsg::RunFileOpen {
                                id,
                                database,
                                schema,
                            }),
                        )
                        .color(c.amber)
                        .enabled(!read_only),
                    );
                }
                let text = if whole { "Refresh" } else { "Open" };
                items.push(Item::new(&p, icons::REFRESH, text, db(select2.clone())));
                menu::open(&menu_core, &items, e.position, w, cx);
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn tables(
        &self,
        p: &P<'_>,
        s: &DbSession,
        database: &str,
        x: &SchemaNode,
        depth: u8,
        hit: &dyn Fn(&str) -> bool,
        rows: &mut Vec<AnyElement>,
    ) {
        let id = self.id;
        let pad = px(18.0 * f32::from(depth) + 6.0);
        let Some(list) = &x.tables else {
            if x.loading {
                rows.push(wrap().pl(pad).child(Spinner::new()).into_any_element());
            }
            return;
        };
        if list.is_empty() {
            rows.push(p.note("(no tables)").pl(pad).into_any_element());
        }
        let t = p.cx.theme();
        for x2 in list.iter().filter(|t| hit(&t.name)) {
            let table = TableRef {
                database: database.to_string(),
                schema: x.name.clone(),
                table: x2.name.clone(),
            };
            let open = s.data.table.as_ref() == Some(&table);
            let tip = x2.size.map(|n| {
                format!(
                    "{} · ~{} rows · {}",
                    x2.engine,
                    x2.rows.unwrap_or(0),
                    human_size(n)
                )
            });
            let (core, kind, menu_table) = (p.core.clone(), x2.kind, table.clone());
            rows.push(
                div()
                    .id(SharedString::from(format!(
                        "table:{database}:{}:{}",
                        x.name, x2.name
                    )))
                    .role(Role::TreeItem)
                    .test_support()
                    .aria_label(x2.name.clone())
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .pl(pad)
                    .rounded(px(3.))
                    .cursor_pointer()
                    .map(|d| {
                        if open {
                            d.bg(t.table_active)
                        } else {
                            d.hover(|s| s.bg(t.table_hover))
                        }
                    })
                    .child(label(kind_icon(kind), x2.name.clone()).min_w_0())
                    .when_some(tip, |d, tip| {
                        d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    })
                    .on_click(p.send(db(DbMsg::SelectTable { id, table })))
                    .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                        cx.stop_propagation();
                        let p = P::new(&core, cx);
                        let items = table_menu(&p, id, &menu_table, kind);
                        menu::open(&core, &items, e.position, w, cx);
                    })
                    .into_any_element(),
            );
        }
    }

    // ----------------------------------------------------------------- data

    fn data(&self, p: &P<'_>, s: &DbSession, d: &DbDraft) -> Vec<AnyElement> {
        let id = self.id;
        if s.data.table.is_none() {
            return choose_table(p);
        }
        let blocked = s.edit_blocked();
        let pending = !s.data.edits.is_empty();
        let send = |m: DbMsg| p.send(db(m));
        let apply = p.sends(db(DbMsg::DataApplyFilter(id)));
        let filtered = !s.data.filter.is_empty() || !s.data.cols.is_empty();
        let clear = {
            let core = p.core.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                core.update(cx, |c, cx| {
                    on(&mut c.state.drafts, id, |d| {
                        d.data_filter.clear();
                        d.col_filters.clear();
                    });
                    c.send(db(DbMsg::DataApplyFilter(id)), cx);
                });
            }
        };
        let mut bar = wrap()
            .gap_1()
            .child(
                div().w(px(280.)).child(
                    p.field("where", &d.data_filter, move |d, t| {
                        on(d, id, |d| d.data_filter = t);
                    })
                    .placeholder("Custom WHERE …  e.g. id > 100")
                    .on_enter(move |cx| apply(cx)),
                ),
            )
            .child(
                p.button("filter", icons::FUNNEL, "Filter")
                    .tooltip(
                        "Your own SQL condition, applied together with the filter boxes above \
                         the column titles",
                    )
                    .on_click(send(DbMsg::DataApplyFilter(id))),
            )
            .when(filtered, |b| {
                b.child(
                    p.button("unfilter", icons::ERASER, "Clear filters")
                        .on_click(clear),
                )
            });
        if let Some(g) = &s.data.grid {
            let n = g
                .columns
                .iter()
                .filter(|c| s.data.hidden.contains(*c))
                .count();
            let text = match n {
                0 => "Columns".to_string(),
                n => format!("Columns ({n} hidden)"),
            };
            let core = p.core.clone();
            bar = bar.child(
                p.button("columns", icons::TABLE, &text)
                    .tooltip("Show or hide columns of the grid; kept for this table")
                    .on_click(self.click(move |b, cx| {
                        b.columns = true;
                        // The dialogs are drawn by the whole window.
                        core.update(cx, |_, cx| cx.notify());
                    })),
            );
        }
        bar = match s.exporting {
            Some(n) => bar
                .child(Spinner::new())
                .child(format!("exporting… {n} row(s)"))
                .child(
                    p.button("export-stop", icons::STOP, "Cancel")
                        .on_click(send(DbMsg::Cancel(id))),
                ),
            None => bar.child(
                p.button("export", icons::EXPORT, "Export…")
                    .tooltip("SQL, CSV or Excel: the filtered rows, the whole table or this page")
                    .disabled(s.data.grid.is_none())
                    .on_click(send(DbMsg::ExportOpen(id))),
            ),
        };
        bar = bar
            .child(
                p.button("import", icons::IMPORT, "Import…")
                    .tooltip(if s.read_only {
                        "Read-only connection"
                    } else {
                        "Rows from a CSV, Excel or SQL file, after a preview"
                    })
                    .disabled(s.read_only || s.info.is_none())
                    .on_click(send(DbMsg::ImportOpen(id))),
            )
            .child(tool("reload", icons::REFRESH, "Reload").on_click(send(DbMsg::DataReload(id))));
        if s.data.loading {
            bar = bar.child(Spinner::new()).child(
                p.button("data-stop", icons::STOP, "Cancel")
                    .on_click(send(DbMsg::Cancel(id))),
            );
        }
        let editable = blocked.is_none() && s.data.grid.is_some();
        let post = if pending {
            format!("Post ({})", s.data.edits.count())
        } else {
            "Post".into()
        };
        bar = bar
            .child(
                p.act("row-add", Act::Add, icons::ROW_PLUS, "Insert row")
                    .disabled(!editable)
                    .on_click(send(DbMsg::InsertRow(id))),
            )
            .child({
                let b = p
                    .act("row-delete", Act::Danger, icons::TRASH, "Delete row")
                    .tooltip("Marks the selected row; again to unmark")
                    .disabled(!editable || d.selected_row.is_none());
                match d.selected_row {
                    Some(row) => b.on_click(send(DbMsg::DeleteRow { id, row })),
                    None => b,
                }
            })
            .child(
                p.act("post", Act::Edit, icons::SAVE, &post)
                    .tooltip("Shows the SQL, then saves all changes in one transaction")
                    .disabled(!pending)
                    .on_click(send(DbMsg::Post(id))),
            )
            .child(
                p.button("discard", icons::UNDO, "Discard")
                    .disabled(!pending)
                    .on_click(send(DbMsg::Discard(id))),
            );
        let mut v = vec![bar.into_any_element()];
        v.extend(blocked.as_ref().map(|why| {
            label(icons::LOCK, why.clone())
                .text_size(px(12.))
                .text_color(p.weak())
                .into_any_element()
        }));
        v.extend(
            s.data
                .error
                .as_ref()
                .map(|e| p.red(e.to_string()).into_any_element()),
        );
        match &s.data.grid {
            Some(g) => v.push(fill(data_grid(p, s, d, g))),
            None if s.data.loading => v.push(Spinner::new().into_any_element()),
            None => {}
        }
        v
    }

    // ---------------------------------------------------------------- query

    fn query(&self, p: &P<'_>, s: &DbSession) -> Vec<AnyElement> {
        let id = self.id;
        let tab = s.query_tab.min(s.queries.len().saturating_sub(1));
        let Some(q) = s.queries.get(tab) else {
            return Vec::new();
        };
        let tabs = s.queries.iter().enumerate().map(|(i, q)| {
            let busy = if q.running { " …" } else { "" };
            p.tab(icons::CODE, format!("Query {}{busy}", i + 1), i == tab)
                .on_click(p.send(db(DbMsg::QuerySelect { id, tab: i })))
        });
        let bar = wrap()
            .gap_1()
            .children(tabs)
            .child(
                tool("query-new", icons::PLUS, "New query tab")
                    .on_click(p.send(db(DbMsg::QueryNew(id)))),
            )
            .when(s.queries.len() > 1, |b| {
                b.child(
                    tool("query-close", icons::X_CIRCLE, "Close this query tab")
                        .on_click(p.send(db(DbMsg::QueryClose { id, tab }))),
                )
            });
        let kind = Text::Query(id, tab);
        let context = match &s.current {
            Some((d, x)) if !x.is_empty() => format!("runs in {d}, schema {x}"),
            Some((d, _)) => format!("runs in {d}"),
            None => "no database chosen (choose one on the left)".into(),
        };
        let run = |key: &'static str, text: &str, tip: &'static str, one: bool| {
            p.button(key, icons::PLAY, text)
                .small()
                .tooltip(tip)
                .disabled(q.running)
                .on_click(move |_, _, cx| text_editor::run_sql(kind, one, cx))
        };
        let actions = wrap()
            .child(run(
                "run",
                "Run",
                "The selection, else everything (F9, Ctrl+Enter)",
                false,
            ))
            .child(run(
                "run-one",
                "Run current statement",
                "The statement at the cursor (Shift+F9, Ctrl+Shift+Enter)",
                true,
            ))
            .when(q.running, |b| {
                b.child(Spinner::new()).child(
                    p.button("query-stop", icons::STOP, "Cancel")
                        .small()
                        .on_click(p.send(db(DbMsg::Cancel(id)))),
                )
            })
            .child(p.note(context))
            .when(s.read_only, |b| {
                b.child(label(icons::LOCK, "read-only").text_color(p.weak()))
            });
        let mut v = vec![
            bar.into_any_element(),
            div()
                .flex_none()
                .h(px(self.query_h))
                .max_h(relative(0.6))
                .child(text_editor::view(p, kind, true))
                .into_any_element(),
            self.edge("query-edge", true, self.query_h, 900.0)
                .before()
                .into_any_element(),
            actions.into_any_element(),
        ];
        if q.results.is_empty() {
            return v;
        }
        let shown = q.shown.min(q.results.len() - 1);
        let tabs = q.results.iter().enumerate().map(|(i, r)| {
            let (glyph, text) = match (&r.error, &r.grid, r.affected) {
                (Some(_), _, _) => (icons::X_CIRCLE, format!("Error {}", i + 1)),
                (None, Some(g), _) => {
                    let text = format!("Result {} ({} rows)", i + 1, g.rows.len());
                    (icons::ROWS, text)
                }
                (None, None, Some(n)) => (icons::CHECK, format!("Result {} ({n} affected)", i + 1)),
                _ => (icons::CHECK, format!("Result {}", i + 1)),
            };
            p.tab(glyph, text, i == shown)
                .on_click(p.send(db(DbMsg::QueryResultTab { id, shown: i })))
        });
        v.push(wrap().gap_1().children(tabs).into_any_element());
        let r = &q.results[shown];
        let first = r.statement.lines().next().unwrap_or("");
        v.push(
            p.mono(first.to_string())
                .truncate()
                .text_color(p.weak())
                .into_any_element(),
        );
        if let Some(e) = &r.error {
            v.push(p.red(e.to_string()).into_any_element());
            return v;
        }
        let what = match (&r.grid, r.affected) {
            (Some(g), _) => {
                let cut = if g.truncated {
                    " shown (more were cut)"
                } else {
                    ""
                };
                format!("{} row(s){cut} · {} ms", g.rows.len(), r.millis)
            }
            (None, Some(n)) => format!("{n} row(s) affected · {} ms", r.millis),
            _ => format!("{} ms", r.millis),
        };
        let Some(g) = &r.grid else {
            v.push(div().child(what).into_any_element());
            return v;
        };
        let formats = Format::ALL
            .into_iter()
            .flat_map(|f| Compression::ALL.map(|c| (f, c)))
            .filter(|(f, c)| *c == Compression::None || f.compressible())
            .map(|(f, c)| {
                let text = match c {
                    Compression::None => f.title().to_string(),
                    c => format!("{}, {}", f.title(), c.title()),
                };
                let msg = DbMsg::ExportResult {
                    id,
                    format: f,
                    compression: c,
                };
                Item::new(p, icons::EXPORT, text, db(msg))
            })
            .collect();
        v.push(
            wrap()
                .child(what)
                .child(p.choice("export-result", "Export result", formats).small())
                .into_any_element(),
        );
        v.push(fill(result_grid(p, id, tab, shown, g)));
        v
    }

    // ------------------------------------------------------------------ log

    /// SQL log (#100, HeidiSQL style): what this connection changed, newest
    /// last, also from earlier sessions.
    fn sql_log(&self, p: &P<'_>, s: &DbSession, d: &DbDraft) -> Div {
        let id = self.id;
        let shown = |s: &DbSession, filter: &str| -> Vec<usize> {
            let hit = |(i, e)| log_matches(e, filter).then_some(i);
            s.log.iter().enumerate().filter_map(hit).collect()
        };
        let core = p.core.clone();
        let copy_all = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let st = &core.read(cx).state;
            let (Some(s), Some(d)) = (session(&st.model, id), st.drafts.db.get(&id)) else {
                return;
            };
            let lines = shown(s, &d.log_filter).into_iter().map(|i| {
                let e = &s.log[i];
                format!("-- {} {}\n{};", when(e.at), e.title, e.detail)
            });
            let text = lines.collect::<Vec<_>>().join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        };
        let ask = |yes: bool| {
            p.edit(move |d: &mut Drafts, _: &ClickEvent| on(d, id, |d| d.log_clear = yes))
        };
        let mut bar = wrap()
            .gap_1()
            .child(
                label(icons::CODE, format!("SQL log ({})", s.log.len()))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div().w(px(170.)).child(
                    p.field("log-filter", &d.log_filter, move |d, t| {
                        on(d, id, |d| d.log_filter = t);
                    })
                    .placeholder("Filter"),
                ),
            )
            .child(
                Checkbox::new("log-select")
                    .label("Log SELECT too")
                    .tooltip("Also log read-only statements of the Query tab from now on")
                    .checked(d.log_select)
                    .on_click(p.edit(move |d, yes: &bool| {
                        on(d, id, |d| d.log_select = *yes);
                    })),
            )
            .child(
                p.button("log-copy", icons::COPY, "Copy all")
                    .small()
                    .tooltip("The SQL of the lines shown")
                    .on_click(copy_all),
            )
            .child(
                p.button("log-export", icons::EXPORT, "Export…")
                    .small()
                    .on_click(p.send(db(DbMsg::LogExport(id)))),
            );
        bar = if d.log_clear {
            bar.child("Clear this connection's log?")
                .child(
                    p.act("log-yes", Act::Danger, icons::TRASH, "Clear")
                        .small()
                        .on_click(p.send(db(DbMsg::LogClear(id)))),
                )
                .child(
                    p.button("log-no", icons::X, "Cancel")
                        .small()
                        .on_click(ask(false)),
                )
        } else {
            bar.child(
                p.act("log-clear", Act::Danger, icons::TRASH, "Clear…")
                    .small()
                    .disabled(s.log.is_empty())
                    .on_click(ask(true)),
            )
        };
        let rows = Rc::new(shown(s, &d.log_filter));
        let empty = rows.is_empty();
        let core = p.core.clone();
        let lines = list(self.log.clone(), move |n, _, cx| {
            let p = P::new(&core, cx);
            let e = session(p.m, id).and_then(|s| s.log.get(*rows.get(n)?));
            match e {
                Some(e) => log_line(&p, n, e),
                None => div().into_any_element(),
            }
        });
        div()
            .flex_none()
            .h(px(self.log_h))
            .max_h(relative(0.5))
            .flex()
            .flex_col()
            .gap_1()
            .child(bar)
            .map(|b| {
                if empty {
                    b.child(p.note(
                        "Nothing logged yet: grid posts, structure changes and statements of the \
                         Query tab that change data show here.",
                    ))
                } else {
                    b.child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(lines.size_full())
                            .vertical_scrollbar(&self.log),
                    )
                }
            })
    }

    /// The tree and the log follow the model before they are drawn.
    fn prepare(&mut self, cx: &mut Context<Self>) {
        let st = &self.core.read(cx).state;
        let (Some(s), Some(d)) = (session(&st.model, self.id), st.drafts.db.get(&self.id)) else {
            return;
        };
        // The current database opens once, also when chosen elsewhere: the
        // Host tab, the saved default database.
        let now = s.current.as_ref().map(|(d, _)| d.clone());
        if now != self.current {
            if let Some(d) = &now {
                self.open.insert((d.clone(), String::new()));
            }
            self.current = now;
        }
        if self.logged.0 != s.log.len() || self.logged.1 != d.log_filter {
            let hits = |e: &&_| log_matches(e, &d.log_filter);
            self.log.reset(s.log.iter().filter(hits).count());
            self.logged = (s.log.len(), d.log_filter.clone());
        }
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(cx);
        let core = self.core.clone();
        let p = P::new(&core, cx);
        let id = self.id;
        let page = div().size_full().flex().flex_col().gap_1();
        let (Some(s), Some(d)) = (session(p.m, id), p.d.db.get(&id)) else {
            return page;
        };
        if s.status != DbStatus::Ready {
            return page.child(self.login(&p, s, d));
        }
        let top = wrap()
            .child(p.note(s.version.clone()).text_size(px(12.)))
            .child(
                p.button("refresh", icons::REFRESH, "Refresh")
                    .small()
                    .on_click(p.send(db(DbMsg::Refresh(id)))),
            )
            .child(read_only(&p, s, "Read-only"))
            .child(
                p.button("reconnect", icons::PLUGS, "Reconnect")
                    .small()
                    .tooltip("Close this connection and log in again")
                    .on_click(p.send(db(DbMsg::Reconnect(id)))),
            )
            .children(dump_buttons(&p, s));
        let tabs = DbTab::ALL.map(|t| {
            let text = match (t, &s.data.table, &s.current) {
                (DbTab::Table | DbTab::Data, Some(x), _) => {
                    format!("{}: {}", t.title(), x.table)
                }
                (DbTab::Database, _, Some((d, x))) if !x.is_empty() => {
                    format!("Database: {d}.{x}")
                }
                (DbTab::Database, _, Some((d, _))) => format!("Database: {d}"),
                _ => t.title().to_string(),
            };
            let glyph = match t {
                DbTab::Host => icons::DISKS,
                DbTab::Database => icons::DATABASE,
                DbTab::Table => icons::TABLE,
                DbTab::Data => icons::ROWS,
                DbTab::Query => icons::CODE,
            };
            p.tab(glyph, text, s.tab == t)
                .on_click(p.send(db(DbMsg::Tab(id, t))))
        });
        let body = match s.tab {
            DbTab::Host => host_tab(&p, s),
            DbTab::Database => database_tab(&p, s),
            DbTab::Table => table_tab(&p, s, d),
            DbTab::Data => self.data(&p, s, d),
            DbTab::Query => self.query(&p, s),
        };
        let status = if let Some(e) = &s.error {
            let first = e.lines().next().unwrap_or(e).to_string();
            let tip: SharedString = e.clone().into();
            p.red(first)
                .id("status")
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .into_any_element()
        } else if let Some(n) = &s.notice {
            p.color(pal(p.cx).green, n.to_string()).into_any_element()
        } else {
            let how = if s.target.host == LOCAL_ALIAS {
                "on this computer (no SSH)".to_string()
            } else {
                format!("via SSH {}", s.target.host)
            };
            p.note(format!("{}:{} {how}", s.target.address, s.target.port))
                .into_any_element()
        };
        page.child(top)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.tree(&p, s, d))
                    .child(self.edge("tree-edge", false, self.tree_w, 700.0).before())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(wrap().gap_1().children(tabs))
                            .children(body),
                    ),
            )
            .child(self.edge("log-edge", true, self.log_h, 600.0))
            .child(self.sql_log(&p, s, d))
            .child(div().flex_none().text_size(px(12.5)).child(status))
    }
}

// ------------------------------------------------------------------- parts

fn fill(t: Table) -> AnyElement {
    div().flex_1().min_h_0().child(t).into_any_element()
}

fn choose_table(p: &P<'_>) -> Vec<AnyElement> {
    vec![p.note("Choose a table on the left").into_any_element()]
}

fn kind_icon(k: TableKind) -> &'static str {
    if k == TableKind::View {
        icons::EYE
    } else {
        icons::TABLE
    }
}

/// "shop" or "crm.public".
pub fn place(database: &str, schema: &str) -> String {
    if schema.is_empty() {
        database.to_string()
    } else {
        format!("{database}.{schema}")
    }
}

fn read_only(p: &P<'_>, s: &DbSession, text: &'static str) -> Checkbox {
    let (id, core) = (s.id, p.core.clone());
    Checkbox::new("read-only")
        .label(text)
        .tooltip("On: the server refuses changes from this window; only reading queries run")
        .checked(s.read_only)
        .on_click(move |yes, _, cx| {
            let msg = db(DbMsg::SetReadOnly(id, *yes));
            core.update(cx, |c, cx| c.send(msg, cx));
        })
}

/// Export database… / Run SQL file… for the current database (#244), or how
/// far the running export is.
fn dump_buttons(p: &P<'_>, s: &DbSession) -> Vec<AnyElement> {
    let id = s.id;
    if let Some(x) = &s.dumping {
        let what = if x.what.is_empty() {
            "starting"
        } else {
            &x.what
        };
        let text = format!(
            "exporting database… {what} ({}/{} tables) · {} row(s) · {}",
            x.done.min(x.tables),
            x.tables,
            x.rows,
            human_size(x.bytes)
        );
        return vec![
            Spinner::new().into_any_element(),
            div().child(text).into_any_element(),
            p.button("dump-stop", icons::STOP, "Cancel")
                .small()
                .on_click(p.send(db(DbMsg::Cancel(id))))
                .into_any_element(),
        ];
    }
    let now = s
        .current
        .clone()
        .filter(|(d, x)| !d.is_empty() && (s.engine() == Engine::MySql || !x.is_empty()));
    let hint = |what: &str| match &now {
        Some((d, x)) => format!("{what} {}", place(d, x)),
        None if s.engine() == Engine::Postgres => "Choose a schema in the tree first".into(),
        None => "Choose a database in the tree first".into(),
    };
    let (database, schema) = now.clone().unwrap_or_default();
    let (d2, s2) = (database.clone(), schema.clone());
    vec![
        p.button("dump", icons::EXPORT, "Export database…")
            .small()
            .tooltip(hint("Write a .sql / .sql.gz / .sql.zip dump of"))
            .disabled(now.is_none())
            .on_click(p.send(db(DbMsg::DumpOpen {
                id,
                database,
                schema,
            })))
            .into_any_element(),
        p.act("run-file", Act::Caution, icons::PLAY, "Run SQL file…")
            .small()
            .tooltip(if s.read_only {
                "Switch Read-only off to run a SQL file".to_string()
            } else {
                hint("Restore a .sql / .sql.gz / .sql.zip file into")
            })
            .disabled(now.is_none() || s.read_only)
            .on_click(p.send(db(DbMsg::RunFileOpen {
                id,
                database: d2,
                schema: s2,
            })))
            .into_any_element(),
    ]
}

fn table_menu(p: &P<'_>, id: DbId, t: &TableRef, kind: TableKind) -> Vec<Item> {
    let c = pal(p.cx);
    let writable = session(p.m, id).is_some_and(|s| !s.read_only);
    let open = |glyph, text: &str, tab: DbTab| {
        let (core, table) = (p.core.clone(), t.clone());
        Item::run(
            glyph,
            text,
            Rc::new(move |cx| {
                core.update(cx, |c, cx| {
                    let table = table.clone();
                    c.send(db(DbMsg::SelectTable { id, table }), cx);
                    c.send(db(DbMsg::Tab(id, tab)), cx);
                });
            }),
        )
    };
    let mut v = vec![
        Item::Label(t.table.clone()),
        open(icons::ROWS, "Open data", DbTab::Data),
        open(icons::TABLE, "Structure", DbTab::Table),
        Item::Sep,
    ];
    let table = || t.clone();
    if kind == TableKind::Table {
        let m = db(DbMsg::TruncateTable { id, table: table() });
        v.push(
            Item::new(p, icons::MINUS, "Empty (TRUNCATE)…", m)
                .color(c.red)
                .enabled(writable),
        );
    }
    let m = db(DbMsg::DropTable { id, table: table() });
    v.push(
        Item::new(p, icons::TRASH, "Drop…", m)
            .color(c.red)
            .enabled(writable),
    );
    v
}

fn host_tab(p: &P<'_>, s: &DbSession) -> Vec<AnyElement> {
    let id = s.id;
    let cells = s
        .databases
        .iter()
        .map(|n| {
            vec![
                n.info.name.clone(),
                n.info.size.map(human_size).unwrap_or_default(),
            ]
        })
        .collect();
    let names: Vec<String> = s.databases.iter().map(|n| n.info.name.clone()).collect();
    let table = Table::new(
        p,
        format!("db-host:{id}"),
        format!("Databases of {}", s.target.address),
        vec![Col::new("Database").keep(), Col::new("Size")],
        cells,
    )
    .kind(Kind::Fill)
    .cell(move |row, col, p| {
        let database = names.get(row).filter(|_| col == 0)?.clone();
        Some(
            p.link(("db", row), database.clone())
                .on_click(p.send(db(DbMsg::SelectDatabase { id, database })))
                .into_any_element(),
        )
    });
    vec![
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!("{} · {}", s.target.engine.title(), s.version))
            .into_any_element(),
        p.note(format!("{} database(s)", s.databases.len()))
            .into_any_element(),
        fill(table),
    ]
}

fn database_tab(p: &P<'_>, s: &DbSession) -> Vec<AnyElement> {
    let id = s.id;
    let Some((database, schema)) = s.current.clone() else {
        return vec![p.note("Choose a database on the left").into_any_element()];
    };
    let name = place(&database, &schema);
    let head = wrap().child(
        div()
            .text_size(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name.clone()),
    );
    if s.engine().has_schemas() && schema.is_empty() {
        return vec![
            head.child(p.note("choose a schema on the left"))
                .into_any_element(),
        ];
    }
    let mut v = vec![
        head.child(
            p.act("table-new", Act::Add, icons::PLUS, "New table…")
                .small()
                .disabled(s.read_only)
                .on_click(p.send(db(DbMsg::NewTable {
                    id,
                    database: database.clone(),
                    schema: schema.clone(),
                }))),
        )
        .into_any_element(),
    ];
    let Some(list) = s.current_tables() else {
        v.push(Spinner::new().into_any_element());
        return v;
    };
    let cells = list
        .iter()
        .map(|t| {
            vec![
                t.name.clone(),
                t.rows.map(|n| n.to_string()).unwrap_or_default(),
                t.size.map(human_size).unwrap_or_default(),
                t.engine.clone(),
                t.comment.clone(),
            ]
        })
        .collect();
    let refs: Rc<Vec<(TableRef, TableKind)>> = Rc::new(
        list.iter()
            .map(|t| {
                let r = TableRef {
                    database: database.clone(),
                    schema: schema.clone(),
                    table: t.name.clone(),
                };
                (r, t.kind)
            })
            .collect(),
    );
    let menu = refs.clone();
    let table = Table::new(
        p,
        format!("db-tables:{id}"),
        format!("Tables of {name}"),
        vec![
            Col::new("Name").beside(24.).keep(),
            Col::new("Rows (est.)"),
            Col::new("Size"),
            Col::new("Engine / kind"),
            Col::new("Comment").grow(),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .cell(move |row, col, p| {
        let (table, kind) = refs.get(row).filter(|_| col == 0)?.clone();
        Some(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon(kind_icon(kind)))
                .child(
                    p.link(("db-table", row), table.table.clone())
                        .on_click(p.send(db(DbMsg::SelectTable { id, table }))),
                )
                .into_any_element(),
        )
    })
    .menu(move |row, _, p| match menu.get(row) {
        Some((t, kind)) => table_menu(p, id, t, *kind),
        None => Vec::new(),
    });
    v.push(fill(table));
    v
}

fn default_text(d: &ColumnDefault) -> String {
    match d {
        ColumnDefault::None => String::new(),
        ColumnDefault::Null => "NULL".into(),
        ColumnDefault::Text(t) => format!("'{t}'"),
        ColumnDefault::Expression(e) => e.clone(),
    }
}

/// The structure of the open table (#54): shown, or edited.
fn table_tab(p: &P<'_>, s: &DbSession, d: &DbDraft) -> Vec<AnyElement> {
    let id = s.id;
    if let Some(n) = &d.new_table {
        return crate::database_structure::new_table(p, s, n);
    }
    let Some(info) = &s.info else {
        if s.data.table.is_some() {
            return vec![Spinner::new().into_any_element()];
        }
        return choose_table(p);
    };
    let t = &info.table;
    let writable = !s.read_only && !s.ddl_running;
    let table = info.kind == TableKind::Table;
    let send = |m: DbMsg| p.send(db(m));
    let mut head = wrap()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t.table.clone()),
        )
        .when(!table, |h| h.child(p.note("view")))
        .when(table && d.structure.is_none(), |h| {
            h.child(
                p.act("structure", Act::Edit, icons::EDIT, "Edit structure")
                    .small()
                    .disabled(!writable)
                    .on_click(send(DbMsg::StructureEdit(id))),
            )
        });
    head = match &d.rename {
        Some(name) => {
            let save = p.sends(db(DbMsg::RenameSave(id)));
            head.child(
                div().w(px(200.)).child(
                    p.field("rename", name, move |d, t| {
                        on(d, id, |d| d.rename = Some(t));
                    })
                    .selected()
                    .on_enter(move |cx| save(cx)),
                ),
            )
            .child(
                p.act("rename-yes", Act::Edit, icons::CHECK, "Rename")
                    .small()
                    .on_click(send(DbMsg::RenameSave(id))),
            )
            .child(
                p.button("rename-no", icons::X, "Cancel")
                    .small()
                    .on_click(send(DbMsg::RenameCancel(id))),
            )
        }
        None => head.child(
            p.act("rename-open", Act::Edit, icons::EDIT, "Rename…")
                .small()
                .disabled(!writable)
                .on_click(send(DbMsg::RenameTable(id))),
        ),
    };
    head = head
        .when(table, |h| {
            h.child(
                p.act("empty", Act::Danger, icons::MINUS, "Empty…")
                    .small()
                    .disabled(!writable)
                    .on_click(send(DbMsg::TruncateTable {
                        id,
                        table: t.clone(),
                    })),
            )
        })
        .child(
            p.act("drop", Act::Danger, icons::TRASH, "Drop…")
                .small()
                .disabled(!writable)
                .on_click(send(DbMsg::DropTable {
                    id,
                    table: t.clone(),
                })),
        )
        .when(s.ddl_running, |h| h.child(Spinner::new()));
    let mut v = vec![head.into_any_element()];
    if let Some(e) = &d.structure {
        v.push(
            wrap()
                .child(
                    p.act("structure-save", Act::Edit, icons::SAVE, "Save…")
                        .small()
                        .tooltip("Shows the SQL first")
                        .disabled(s.ddl_running)
                        .on_click(send(DbMsg::StructureSave(id))),
                )
                .child(
                    p.button("structure-no", icons::UNDO, "Discard")
                        .small()
                        .on_click(send(DbMsg::StructureDiscard(id))),
                )
                .into_any_element(),
        );
        v.push(crate::database_structure::editor(
            p,
            id,
            s.engine(),
            e,
            false,
        ));
        return v;
    }
    v.push(structure(p, id, info));
    v
}

fn structure(p: &P<'_>, id: DbId, info: &TableInfo) -> AnyElement {
    let key = info.row_key().unwrap_or_default();
    let yes = |b: bool| if b { "yes" } else { "" }.to_string();
    let cells = info
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            vec![
                (i + 1).to_string(),
                c.name.clone(),
                c.type_name.clone(),
                c.length.clone(),
                yes(c.unsigned),
                yes(c.nullable),
                default_text(&c.default),
                if c.auto_increment {
                    "auto increment"
                } else {
                    ""
                }
                .to_string(),
                c.comment.clone(),
            ]
        })
        .collect();
    let keys: Vec<Option<String>> = info
        .columns
        .iter()
        .map(|c| key.contains(&c.name).then(|| c.name.clone()))
        .collect();
    let columns = Table::new(
        p,
        format!("db-cols:{id}"),
        format!("Columns of {}", info.table.table),
        vec![
            Col::new("#"),
            Col::new("Name").mono().beside(16.).keep(),
            Col::new("Type").mono(),
            Col::new("Length / set").mono(),
            Col::new("Unsigned"),
            Col::new("NULL"),
            Col::new("Default").mono(),
            Col::new("Extra"),
            Col::new("Comment").grow(),
        ],
        cells,
    )
    .cell(move |row, col, p| {
        // The columns that tell the rows apart.
        let name = keys.get(row).filter(|_| col == 1)?.clone()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon(icons::KEY).text_size(px(12.)))
                .child(p.mono(name).font_weight(FontWeight::SEMIBOLD))
                .into_any_element(),
        )
    });
    let head = |t: &'static str| div().mt_2().font_weight(FontWeight::SEMIBOLD).child(t);
    let none = |on: bool| on.then(|| p.note("none"));
    let indexes = info.indexes.iter().map(|i| {
        p.mono(format!(
            "{} {} ({})",
            i.kind.title(),
            i.name,
            i.columns.join(", ")
        ))
    });
    let keys = info.foreign_keys.iter().map(|f| {
        p.mono(format!(
            "{} ({}) → {}.{} ({})  ON UPDATE {}  ON DELETE {}",
            f.name,
            f.columns.join(", "),
            f.ref_schema,
            f.ref_table,
            f.ref_columns.join(", "),
            f.on_update,
            f.on_delete
        ))
    });
    let create = (!info.create_sql.is_empty()).then(|| {
        Fold::new(("db-create", id as usize), false, |_| {
            div().child("CREATE statement").into_any_element()
        })
        .child(
            p.field("create-sql", &info.create_sql, |_, _| {})
                .mono()
                .rows(info.create_sql.lines().count().clamp(4, 30))
                .read_only(true),
        )
    });
    div()
        .id("structure")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(head("Columns"))
        .child(columns)
        .child(head("Indexes"))
        .children(indexes)
        .children(none(info.indexes.is_empty()))
        .child(head("Foreign keys"))
        .children(keys)
        .children(none(info.foreign_keys.is_empty()))
        .children(create)
        .into_any_element()
}

// -------------------------------------------------------------- the grids

/// What a cell shows: text (one line, cut) and whether it is NULL.
fn shown(c: &Cell) -> (String, bool) {
    match c {
        Cell::Null => ("NULL".into(), true),
        Cell::Text(t) => (cut(t), false),
        Cell::Long(t, n) => (format!("{} … ({})", cut(t), human_size(*n as u64)), false),
        Cell::Bytes(h, n) => (format!("{} ({})", cut(h), human_size(*n as u64)), false),
    }
}

pub fn cut(t: &str) -> String {
    let line = t.lines().next().unwrap_or("");
    let mut s: String = line.chars().take(SHOWN).collect();
    if s.len() < t.len() {
        s.push('…');
    }
    s
}

fn row_ref(existing: usize, r: usize) -> RowRef {
    if r < existing {
        RowRef::Existing(r)
    } else {
        RowRef::New(r - existing)
    }
}

fn deleted(s: &DbSession, r: RowRef) -> bool {
    matches!(r, RowRef::Existing(x) if s.data.edits.deleted.contains(&x))
}

fn can_edit(s: &DbSession, r: RowRef, c: usize) -> bool {
    s.edit_blocked().is_none()
        && !deleted(s, r)
        && s.column_editable(c)
        && s.cell_value(r, c).as_ref().is_none_or(Cell::editable)
}

/// Opens the text box of a cell.
fn edit_cell(core: &Entity<Core>, id: DbId, r: RowRef, c: usize, cx: &mut App) {
    core.update(cx, |k, cx| {
        let Some(s) = session(&k.state.model, id).filter(|s| can_edit(s, r, c)) else {
            return;
        };
        let value = s.cell_value(r, c);
        let text = value.as_ref().and_then(|v| v.as_value()).unwrap_or("");
        let text = text.to_string();
        on(&mut k.state.drafts, id, |d| {
            d.cell = Some((r, c, text, false));
        });
        cx.notify();
    });
}

fn data_grid(p: &P<'_>, s: &DbSession, d: &DbDraft, g: &Grid) -> Table {
    let id = s.id;
    let existing = g.rows.len();
    let total = existing + s.data.edits.inserted.len();
    // Hidden columns (#138) are left out; cells keep their real index.
    let vis: Rc<Vec<usize>> = Rc::new(
        (0..g.columns.len())
            .filter(|&c| !s.data.hidden.contains(&g.columns[c]))
            .collect(),
    );
    let names: Rc<Vec<String>> = Rc::new(vis.iter().map(|&c| g.columns[c].clone()).collect());
    let mut cols = vec![Col::action("#", 62.)];
    cols.extend(names.iter().map(|n| Col::new(n.clone()).mono()));
    let sort = s.data.sort.as_ref().and_then(|(n, desc)| {
        let i = names.iter().position(|x| x == n)?;
        Some((i + 1, if *desc { Dir::Desc } else { Dir::Asc }))
    });
    let filters = std::iter::once(String::new())
        .chain(
            names
                .iter()
                .map(|n| d.col_filters.get(n).cloned().unwrap_or_default()),
        )
        .collect();
    let title = s
        .data
        .table
        .as_ref()
        .map_or("Data".into(), |t| t.table.clone());
    let key = s.data.table.as_ref().map_or(String::new(), |t| {
        format!("db-grid:{id}:{}.{}.{}", t.database, t.schema, t.table)
    });
    let (v1, core1) = (vis.clone(), p.core.clone());
    let (n1, n2, core2) = (names.clone(), names.clone(), p.core.clone());
    let ctl = Controlled {
        sort,
        on_sort: Rc::new(move |c, cx| {
            if let Some(column) = c.checked_sub(1).and_then(|c| n1.get(c)).cloned() {
                core2.update(cx, |k, cx| {
                    k.send(db(DbMsg::DataSort { id, column }), cx);
                });
            }
        }),
        filters: Some(filters),
        // The boxes stay in the draft by column name; Enter applies them.
        set_filter: Rc::new(move |d, c, text| {
            if let Some(name) = c.checked_sub(1).and_then(|c| n2.get(c)).cloned() {
                on(d, id, |d| {
                    if text.is_empty() {
                        d.col_filters.remove(&name);
                    } else {
                        d.col_filters.insert(name, text);
                    }
                });
            }
        }),
        rows: Rc::new((0..total).collect()),
        all: None,
        text: Rc::new(move |r, c, cx| {
            let s = session(&core1.read(cx).state.model, id);
            let v = s
                .zip(c.checked_sub(1).and_then(|c| v1.get(c)))
                .and_then(|(s, &c)| s.cell_value(row_ref(existing, r), c));
            v.map(|v| shown(&v).0).unwrap_or_default()
        }),
    };
    let load = (!s.data.exhausted && !s.data.loading).then(|| db(DbMsg::DataMore(id)));
    let (v2, v3, v4) = (vis.clone(), vis.clone(), vis);
    let (core3, core4, core5) = (p.core.clone(), p.core.clone(), p.core.clone());
    Table::controlled(p, key, title, cols, ctl)
        .kind(Kind::Fill)
        .row_h(ROW_H)
        .served(
            &d.pager,
            s.data.total.map(|t| t as usize),
            move |d, f| on(d, id, |d| f(&mut d.pager)),
            db(DbMsg::DataGo(id)),
            load,
        )
        .filters_sent(
            db(DbMsg::DataApplyFilter(id)),
            move |d| on(d, id, |d| d.data_filter.clear()),
            // CSV / Excel: the whole filtered result from the server (#139);
            // PDF / JSON: the rows loaded in the grid.
            move |f, cx| {
                let format = match f {
                    TableFormat::Csv => Format::Csv,
                    TableFormat::Xlsx => Format::Xlsx,
                    _ => return false,
                };
                core5.update(cx, |c, cx| {
                    on(&mut c.state.drafts, id, |d| {
                        d.export = Some(ExportForm {
                            format,
                            scope: Scope::Filtered,
                            ..Default::default()
                        });
                    });
                    cx.notify();
                });
                true
            },
        )
        .selected(move |r, cx| {
            let d = core3.read(cx).state.drafts.db.get(&id);
            d.is_some_and(|d| d.selected_row == Some(row_ref(existing, r)))
        })
        .cell(move |r, c, p| {
            let s = session(p.m, id)?;
            let r = row_ref(existing, r);
            Some(match c.checked_sub(1) {
                None => row_number(p, s, r),
                Some(c) => grid_cell(p, s, r, *v2.get(c)?),
            })
        })
        .right_drag(
            {
                let core = p.core.clone();
                move |r, _, _, cx| select(&core, id, row_ref(existing, r), cx)
            },
            |_, _| true,
        )
        .menu(
            move |r, c, p| match c.checked_sub(1).and_then(|c| v3.get(c)) {
                Some(&c) => cell_menu(p, id, row_ref(existing, r), c),
                None => Vec::new(),
            },
        )
        .on_row(move |e, _, cx| {
            let r = row_ref(existing, e.row);
            match e.col.checked_sub(1).and_then(|c| v4.get(c)) {
                Some(&c) if e.count == 2 => edit_cell(&core4, id, r, c, cx),
                _ => select(&core4, id, r, cx),
            }
        })
}

fn select(core: &Entity<Core>, id: DbId, r: RowRef, cx: &mut App) {
    core.update(cx, |c, cx| {
        on(&mut c.state.drafts, id, |d| d.selected_row = Some(r));
        cx.notify();
    });
}

fn row_number(p: &P<'_>, s: &DbSession, r: RowRef) -> AnyElement {
    let text = match r {
        RowRef::Existing(x) => (s.data.offset + x as u64 + 1).to_string(),
        RowRef::New(_) => "+ new".into(),
    };
    let l = p.note(text);
    if deleted(s, r) {
        l.line_through().text_color(rgb(pal(p.cx).red))
    } else {
        l
    }
    .into_any_element()
}

fn grid_cell(p: &P<'_>, s: &DbSession, r: RowRef, c: usize) -> AnyElement {
    let id = s.id;
    let edited = p.d.db.get(&id).and_then(|d| d.cell.as_ref());
    if let Some((er, ec, text, _)) = edited
        && *er == r
        && *ec == c
    {
        let (done, esc) = (p.core.clone(), p.core.clone());
        // Enter or leaving keeps the text, Escape drops it.
        let field = p
            .field(("cell-edit", c), text, move |d, t| {
                on(d, id, |d| {
                    if let Some(cell) = &mut d.cell {
                        (cell.2, cell.3) = (t, false);
                    }
                });
            })
            .small()
            .mono()
            .selected()
            .on_commit(move |cx| {
                done.update(cx, |k, cx| {
                    let d = k.state.drafts.db.get_mut(&id);
                    if let Some((row, col, text, null)) = d.and_then(|d| d.cell.take()) {
                        let value = (!null).then_some(text);
                        k.send(
                            db(DbMsg::SetCell {
                                id,
                                row,
                                col,
                                value,
                            }),
                            cx,
                        );
                    }
                });
            });
        return div()
            .capture_action(move |_: &Escape, _, cx| {
                esc.update(cx, |k, cx| {
                    on(&mut k.state.drafts, id, |d| d.cell = None);
                    cx.notify();
                });
                cx.stop_propagation();
            })
            .child(field)
            .into_any_element();
    }
    let value = s.cell_value(r, c);
    let changed = match r {
        RowRef::Existing(x) => s.data.edits.changed.contains_key(&(x, c)),
        RowRef::New(_) => value.is_some(),
    };
    let (text, null) = match &value {
        Some(v) => shown(v),
        None => ("(default)".into(), true),
    };
    let t = p.cx.theme();
    p.mono(text)
        .truncate()
        .when(null, |d| d.italic().text_color(t.muted_foreground))
        .when(changed, |d| {
            d.px_1()
                .rounded(px(3.))
                .bg(rgba((pal(p.cx).bar[1] << 8) | 0x80))
        })
        .when(deleted(s, r), |d| {
            d.line_through().text_color(rgb(pal(p.cx).red))
        })
        .into_any_element()
}

/// Copy value and View value… of any grid.
fn value_items(p: &P<'_>, id: DbId, column: String, v: Option<&Cell>) -> Vec<Item> {
    let full = v.and_then(|v| v.as_value()).map(str::to_string);
    let some = full.is_some();
    let mut text = full.clone().unwrap_or_default();
    if let Some(Cell::Long(_, n) | Cell::Bytes(_, n)) = v {
        let n = human_size(*n as u64);
        text.push_str(&format!("\n\n… cut: the value has {n} in total"));
    }
    let core = p.core.clone();
    vec![
        Item::copy(icons::COPY, "Copy value", full.unwrap_or_default()).enabled(some),
        Item::run(
            icons::EYE,
            "View value…",
            Rc::new(move |cx| {
                core.update(cx, |c, cx| {
                    let shown = Some((column.clone(), text.clone()));
                    on(&mut c.state.drafts, id, |d| d.viewer = shown);
                    cx.notify();
                });
            }),
        )
        .enabled(some),
    ]
}

/// The grid cell's own items of the right-click menu (#53).
fn cell_menu(p: &P<'_>, id: DbId, r: RowRef, c: usize) -> Vec<Item> {
    let Some(s) = session(p.m, id) else {
        return Vec::new();
    };
    let on = can_edit(s, r, c);
    let core = p.core.clone();
    let value = s.cell_value(r, c);
    let column = s.data.grid.as_ref().and_then(|g| g.columns.get(c));
    let null = db(DbMsg::SetCell {
        id,
        row: r,
        col: c,
        value: None,
    });
    let mut v = vec![
        Item::run(
            icons::EDIT,
            "Edit",
            Rc::new(move |cx| edit_cell(&core, id, r, c, cx)),
        )
        .color(pal(p.cx).amber)
        .enabled(on),
        Item::new(p, icons::ERASER, "Set NULL", null).enabled(on),
    ];
    v.extend(value_items(
        p,
        id,
        column.cloned().unwrap_or_default(),
        value.as_ref(),
    ));
    v
}

fn result_grid(p: &P<'_>, id: DbId, tab: usize, n: usize, g: &Grid) -> Table {
    let cols = g
        .columns
        .iter()
        .map(|c| Col::new(c.clone()).mono())
        .collect();
    let cells = g
        .rows
        .iter()
        .map(|r| r.iter().map(|c| shown(c).0).collect())
        .collect();
    // The result shown: read again when a cell or a menu needs it.
    let cell = move |p: &P<'_>, row: usize, col: usize| {
        let q = session(p.m, id)?.queries.get(tab)?;
        let g = q.results.get(n)?.grid.as_ref()?;
        let v = g.rows.get(row)?.get(col)?.clone();
        Some((g.columns.get(col)?.clone(), v))
    };
    Table::new(
        p,
        format!("db-result:{id}:{tab}:{n}"),
        "Query result",
        cols,
        cells,
    )
    .kind(Kind::Fill)
    .row_h(ROW_H)
    .cell(move |row, col, p| {
        let (_, v) = cell(p, row, col)?;
        matches!(v, Cell::Null).then(|| p.note("NULL").italic().into_any_element())
    })
    .menu(move |row, col, p| match cell(p, row, col) {
        Some((column, v)) => value_items(p, id, column, Some(&v)),
        None => Vec::new(),
    })
}

fn log_line(p: &P<'_>, n: usize, e: &telepad_core::history::Entry) -> AnyElement {
    let (text, color) = outcome(p, e.outcome);
    let small = |t: String| p.note(t).text_size(px(12.));
    div()
        .w_full()
        .pb_1()
        .pr_3()
        .border_b_1()
        .border_color(p.cx.theme().border)
        .child(
            wrap()
                .child(small(when(e.at)))
                .child(p.color(color, text))
                .children(e.rows.map(|r| small(format!("{r} row(s)"))))
                .children(e.duration_ms.map(|ms| small(format!("{ms} ms"))))
                .when(!e.database.is_empty(), |w| {
                    w.child(small(e.database.clone()))
                })
                .child(
                    tool(("log-copy", n), icons::COPY, "Copy this SQL")
                        .on_click(copies(e.detail.clone())),
                ),
        )
        .child(p.mono(e.detail.clone()).text_size(px(12.5)))
        .when(!e.error.is_empty(), |d| {
            d.child(p.red(e.error.clone()).text_size(px(12.5)))
        })
        .into_any_element()
}

/// Whether the column list of a window is open, and how to close it.
pub fn columns_open(p: &P<'_>, id: DbId) -> Option<Rc<dyn Fn(&mut App)>> {
    let b = p.cx.try_global::<Dbs>()?.0.get(&id)?;
    b.read(p.cx).columns.then(|| {
        let (b, core) = (b.clone(), p.core.clone());
        let f: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            b.update(cx, |b, _| b.columns = false);
            core.update(cx, |_, cx| cx.notify());
        });
        f
    })
}

#[cfg(test)]
mod tests {
    use super::{Cell, RowRef, SHOWN, cut, row_ref, shown};

    #[test]
    fn cells_show_one_short_line() {
        assert_eq!(cut("a\nb"), "a…");
        assert_eq!(cut(&"x".repeat(SHOWN + 5)).chars().count(), SHOWN + 1);
        assert_eq!(shown(&Cell::Null), ("NULL".into(), true));
        assert_eq!(shown(&Cell::Text("".into())), (String::new(), false));
        assert_eq!(row_ref(3, 2), RowRef::Existing(2));
        assert_eq!(row_ref(3, 3), RowRef::New(0));
    }
}
