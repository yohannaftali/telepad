//! The structure editor of a table (#54): columns, indexes, foreign keys.
//! Nothing runs before Save / Create shows the SQL.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Drafts;
use telepad_app::db::{DbId, DbMsg, DbSession, NewTable};
use telepad_core::db::ddl::{ColumnEdit, FkEdit, IndexEdit, TableEdit};
use telepad_core::db::{ColumnDefault, Engine, FK_ACTIONS, ForeignKey, Index, IndexKind};

use crate::database::{db, on, place};
use crate::icons;
use crate::menu::Item;
use crate::ui::{Act, P, tool, wrap};

/// The structure being edited: of the open table, or of the new one.
fn with(d: &mut Drafts, id: DbId, new: bool, f: impl FnOnce(&mut TableEdit)) {
    on(d, id, |d| {
        let edit = if new {
            d.new_table.as_mut().map(|n| &mut n.edit)
        } else {
            d.structure.as_mut()
        };
        if let Some(e) = edit {
            f(e);
        }
    });
}

pub fn new_table(p: &P<'_>, s: &DbSession, n: &NewTable) -> Vec<AnyElement> {
    let id = s.id;
    let save = p.sends(db(DbMsg::NewTableSave(id)));
    vec![
        div()
            .text_size(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!("New table in {}", place(&n.database, &n.schema)))
            .into_any_element(),
        wrap()
            .child("Name")
            .child(
                div().w(px(240.)).child(
                    p.field("new-table", &n.name, move |d, t| {
                        on(d, id, |d| {
                            if let Some(n) = &mut d.new_table {
                                n.name = t;
                            }
                        });
                    })
                    .focused()
                    .on_enter(move |cx| save(cx)),
                ),
            )
            .child(
                p.act("create", Act::Add, icons::SAVE, "Create…")
                    .small()
                    .tooltip("Shows the SQL first")
                    .disabled(s.ddl_running)
                    .on_click(p.send(db(DbMsg::NewTableSave(id)))),
            )
            .child(
                p.button("create-no", icons::X, "Cancel")
                    .small()
                    .on_click(p.send(db(DbMsg::NewTableCancel(id)))),
            )
            .when(s.ddl_running, |w| w.child(Spinner::new()))
            .into_any_element(),
        editor(p, id, s.engine(), &n.edit, true),
    ]
}

/// What the parts of the editor need.
struct Ed<'a, 'b> {
    p: &'b P<'a>,
    id: DbId,
    new: bool,
}

impl Ed<'_, '_> {
    /// A box over one text of the structure.
    fn text(
        &self,
        key: &'static str,
        n: usize,
        value: &str,
        w: f32,
        hint: &'static str,
        set: impl Fn(&mut TableEdit, String) + 'static,
    ) -> Div {
        let (id, new) = (self.id, self.new);
        slot(w).child(
            self.p
                .field((key, n), value, move |d, t| {
                    with(d, id, new, |e| set(e, t));
                })
                .placeholder(hint),
        )
    }

    fn check(
        &self,
        key: &'static str,
        n: usize,
        on: bool,
        w: f32,
        set: impl Fn(&mut TableEdit, bool) + 'static,
    ) -> Div {
        let (id, new) = (self.id, self.new);
        slot(w).child(Checkbox::new((key, n)).checked(on).on_click(self.p.edit(
            move |d, yes: &bool| {
                with(d, id, new, |e| set(e, *yes));
            },
        )))
    }

    fn change(
        &self,
        f: impl Fn(&mut TableEdit) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (id, new) = (self.id, self.new);
        self.p
            .edit(move |d: &mut Drafts, _: &ClickEvent| with(d, id, new, &f))
    }

    fn item(&self, text: &str, on: bool, f: impl Fn(&mut TableEdit) + 'static) -> Item {
        let (id, new) = (self.id, self.new);
        Item::edit(self.p, text, on, move |d| with(d, id, new, &f))
    }

    /// Columns of an index or a key, in the order they are picked.
    fn columns(
        &self,
        key: &'static str,
        n: usize,
        names: &[String],
        now: &[String],
        get: fn(&mut TableEdit, usize) -> Option<&mut Vec<String>>,
    ) -> Div {
        let items = names
            .iter()
            .map(|name| {
                let pick = name.clone();
                self.item(name, now.contains(name), move |e| {
                    if let Some(list) = get(e, n) {
                        if list.contains(&pick) {
                            list.retain(|c| *c != pick);
                        } else {
                            list.push(pick.clone());
                        }
                    }
                })
            })
            .collect();
        let shown = if now.is_empty() {
            "choose columns".to_string()
        } else {
            now.join(", ")
        };
        slot(200.).child(self.p.choice((key, n), &shown, items).small())
    }

    fn remove(
        &self,
        key: &'static str,
        n: usize,
        tip: &'static str,
        f: fn(&mut TableEdit, usize),
    ) -> impl IntoElement {
        tool((key, n), icons::TRASH, tip).on_click(self.change(move |e| f(e, n)))
    }
}

fn slot(w: f32) -> Div {
    div().flex_none().w(px(w))
}

fn heads(titles: &[(&'static str, f32)]) -> Div {
    div().flex().gap_1().children(titles.iter().map(|(t, w)| {
        slot(*w)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.5))
            .child(*t)
    }))
}

fn line() -> Div {
    div().flex().items_center().gap_1().py(px(1.))
}

fn title(p: &P<'_>, text: &'static str) -> Div {
    wrap()
        .mt_2()
        .pt_1()
        .border_t_1()
        .border_color(p.cx.theme().border)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(text))
}

fn column(e: &mut TableEdit, n: usize, f: impl FnOnce(&mut telepad_core::db::Column)) {
    if let Some(c) = e.columns.get_mut(n) {
        f(&mut c.column);
    }
}

fn index(e: &mut TableEdit, n: usize, f: impl FnOnce(&mut Index)) {
    if let Some(x) = e.indexes.get_mut(n) {
        f(&mut x.index);
    }
}

fn foreign(e: &mut TableEdit, n: usize, f: impl FnOnce(&mut ForeignKey)) {
    if let Some(x) = e.foreign_keys.get_mut(n) {
        f(&mut x.fk);
    }
}

pub fn editor(p: &P<'_>, id: DbId, engine: Engine, edit: &TableEdit, new: bool) -> AnyElement {
    let ed = Ed { p, id, new };
    let my = engine == Engine::MySql;
    let names: Vec<String> = edit.columns.iter().map(|c| c.column.name.clone()).collect();
    div()
        .id("structure-editor")
        .flex_1()
        .min_h_0()
        .overflow_scroll()
        .child(
            title(p, "Columns")
                .child(
                    p.act("column-add", Act::Add, icons::PLUS, "Add column")
                        .small()
                        .on_click(ed.change(move |e| {
                            let n = e.columns.len() + 1;
                            e.columns.push(TableEdit::blank_column(engine, n));
                        })),
                )
                .when(!my, |t| {
                    t.child(
                        p.note("PostgreSQL cannot reorder columns")
                            .text_size(px(12.)),
                    )
                }),
        )
        .child(columns(&ed, my, &edit.columns))
        .child(
            title(p, "Indexes").child(
                p.act("index-add", Act::Add, icons::PLUS, "Add index")
                    .small()
                    .on_click(ed.change(|e| {
                        e.indexes.push(IndexEdit {
                            original: None,
                            index: Index {
                                name: format!("idx_{}", e.indexes.len() + 1),
                                kind: IndexKind::Key,
                                columns: vec![],
                                constraint: false,
                            },
                        });
                    })),
            ),
        )
        .children(
            edit.indexes
                .iter()
                .enumerate()
                .map(|(n, x)| index_line(&ed, my, &names, n, &x.index)),
        )
        .child(
            title(p, "Foreign keys").child(
                p.act("fk-add", Act::Add, icons::PLUS, "Add foreign key")
                    .small()
                    .on_click(ed.change(|e| {
                        e.foreign_keys.push(FkEdit {
                            original: None,
                            fk: ForeignKey {
                                name: format!("fk_{}", e.foreign_keys.len() + 1),
                                on_update: "RESTRICT".into(),
                                on_delete: "RESTRICT".into(),
                                ..Default::default()
                            },
                        });
                    })),
            ),
        )
        .when(!edit.foreign_keys.is_empty(), |d| {
            d.child(heads(&[
                ("", 28.),
                ("Name", 130.),
                ("Columns", 200.),
                ("References schema", 120.),
                ("Table", 140.),
                ("Columns there", 140.),
                ("ON UPDATE", 120.),
                ("ON DELETE", 120.),
            ]))
        })
        .children(
            edit.foreign_keys
                .iter()
                .enumerate()
                .map(|(n, x)| fk_line(&ed, &names, n, &x.fk)),
        )
        .into_any_element()
}

fn columns(ed: &Ed<'_, '_>, my: bool, list: &[ColumnEdit]) -> Div {
    let mut head = vec![
        ("", if my { 84. } else { 28. }),
        ("Name", 140.),
        ("Type", 130.),
        ("Length / set", 90.),
    ];
    if my {
        head.push(("Unsigned", 64.));
    }
    head.extend([
        ("NULL", 44.),
        ("Default", 120.),
        ("", 130.),
        ("Auto inc.", 64.),
    ]);
    if my {
        head.push(("Collation", 130.));
    }
    head.push(("Comment", 200.));
    let count = list.len();
    let lines = list.iter().enumerate().map(|(n, c)| {
        let c = &c.column;
        // Down only where there is a next one.
        let moves = my.then(|| {
            let step = |key: &'static str, glyph, tip: &'static str, on: bool, to: usize| {
                slot(26.).when(on, |s| {
                    s.child(tool((key, n), glyph, tip).on_click(ed.change(move |e| {
                        if n.max(to) < e.columns.len() {
                            e.columns.swap(n, to);
                        }
                    })))
                })
            };
            [
                step(
                    "col-up",
                    icons::CARET_UP,
                    "Move up",
                    n > 0,
                    n.saturating_sub(1),
                ),
                step(
                    "col-down",
                    icons::CARET_DOWN,
                    "Move down",
                    n + 1 < count,
                    n + 1,
                ),
            ]
        });
        let l = line()
            .children(moves.into_iter().flatten())
            .child(
                slot(28.).child(ed.remove("col-x", n, "Remove column", |e, n| {
                    if n < e.columns.len() {
                        e.columns.remove(n);
                    }
                })),
            )
            .child(ed.text("col-name", n, &c.name, 140., "name", move |e, t| {
                column(e, n, |c| c.name = t);
            }))
            .child(
                ed.text("col-type", n, &c.type_name, 130., "type", move |e, t| {
                    column(e, n, |c| c.type_name = t);
                }),
            )
            .child(ed.text("col-len", n, &c.length, 90., "", move |e, t| {
                column(e, n, |c| c.length = t);
            }));
        let l = if my {
            l.child(ed.check("col-uns", n, c.unsigned, 64., move |e, on| {
                column(e, n, |c| c.unsigned = on);
            }))
        } else {
            l
        };
        let l = l
            .child(ed.check("col-null", n, c.nullable, 44., move |e, on| {
                column(e, n, |c| c.nullable = on);
            }))
            .child(default(ed, n, &c.default))
            .child(match &c.default {
                ColumnDefault::Text(t) | ColumnDefault::Expression(t) => {
                    ed.text("col-def", n, t, 130., "", move |e, t| {
                        column(e, n, |c| match &mut c.default {
                            ColumnDefault::Text(x) | ColumnDefault::Expression(x) => *x = t,
                            _ => {}
                        });
                    })
                }
                _ => slot(130.),
            })
            .child(
                ed.check("col-auto", n, c.auto_increment, 64., move |e, on| {
                    column(e, n, |c| c.auto_increment = on);
                }),
            );
        let l = if my {
            l.child(ed.text("col-coll", n, &c.collation, 130., "", move |e, t| {
                column(e, n, |c| c.collation = t);
            }))
        } else {
            l
        };
        l.child(ed.text("col-note", n, &c.comment, 200., "", move |e, t| {
            column(e, n, |c| c.comment = t);
        }))
    });
    div().child(heads(&head)).children(lines)
}

fn default(ed: &Ed<'_, '_>, n: usize, now: &ColumnDefault) -> Div {
    let text = match now {
        ColumnDefault::Text(t) | ColumnDefault::Expression(t) => t.clone(),
        _ => String::new(),
    };
    let kinds = [
        ("No default", ColumnDefault::None),
        ("NULL", ColumnDefault::Null),
        ("Text", ColumnDefault::Text(text.clone())),
        ("Expression", ColumnDefault::Expression(text)),
    ];
    let same = |d: &ColumnDefault| std::mem::discriminant(d) == std::mem::discriminant(now);
    let shown = kinds.iter().find(|k| same(&k.1)).map_or("", |k| k.0);
    let items = kinds
        .iter()
        .map(|(name, d)| {
            let to = d.clone();
            ed.item(name, same(d), move |e| {
                column(e, n, |c| c.default = to.clone());
            })
        })
        .collect();
    slot(120.).child(
        ed.p.choice(("col-kind", n), shown, items)
            .small()
            .tooltip("Expression: SQL written as is, e.g. CURRENT_TIMESTAMP"),
    )
}

fn index_line(ed: &Ed<'_, '_>, my: bool, names: &[String], n: usize, x: &Index) -> Div {
    let kinds = IndexKind::ALL
        .into_iter()
        .filter(|k| my || *k != IndexKind::Fulltext)
        .map(|k| {
            ed.item(k.title(), k == x.kind, move |e| {
                index(e, n, |x| x.kind = k);
            })
        })
        .collect();
    // The primary key of MySQL has no name of its own.
    let fixed = x.kind == IndexKind::Primary && my;
    line()
        .child(
            slot(28.).child(ed.remove("idx-x", n, "Remove index", |e, n| {
                if n < e.indexes.len() {
                    e.indexes.remove(n);
                }
            })),
        )
        .child(slot(130.).child(ed.p.choice(("idx-kind", n), x.kind.title(), kinds).small()))
        .child(if fixed {
            slot(160.).child(ed.p.note(x.name.clone()))
        } else {
            ed.text("idx-name", n, &x.name, 160., "name", move |e, t| {
                index(e, n, |x| x.name = t);
            })
        })
        .child(ed.columns("idx-cols", n, names, &x.columns, |e, n| {
            Some(&mut e.indexes.get_mut(n)?.index.columns)
        }))
}

fn fk_line(ed: &Ed<'_, '_>, names: &[String], n: usize, x: &ForeignKey) -> Div {
    let action = |key: &'static str, now: &str, set: fn(&mut ForeignKey, String)| {
        let items = FK_ACTIONS
            .into_iter()
            .map(|a| ed.item(a, a == now, move |e| foreign(e, n, |x| set(x, a.into()))))
            .collect();
        slot(120.).child(ed.p.choice((key, n), now, items).small())
    };
    let (id, new) = (ed.id, ed.new);
    // Read when the box is left: a comma being typed is no column.
    let there = slot(140.).child(
        ed.p.field(("fk-there", n), &x.ref_columns.join(", "), move |d, t| {
            let list: Vec<String> = t
                .split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect();
            with(d, id, new, |e| foreign(e, n, |x| x.ref_columns = list));
        })
        .placeholder("a, b")
        .lazy(),
    );
    line()
        .child(
            slot(28.).child(ed.remove("fk-x", n, "Remove foreign key", |e, n| {
                if n < e.foreign_keys.len() {
                    e.foreign_keys.remove(n);
                }
            })),
        )
        .child(ed.text("fk-name", n, &x.name, 130., "name", move |e, t| {
            foreign(e, n, |x| x.name = t);
        }))
        .child(ed.columns("fk-cols", n, names, &x.columns, |e, n| {
            Some(&mut e.foreign_keys.get_mut(n)?.fk.columns)
        }))
        .child(
            ed.text("fk-schema", n, &x.ref_schema, 120., "same", move |e, t| {
                foreign(e, n, |x| x.ref_schema = t);
            }),
        )
        .child(
            ed.text("fk-table", n, &x.ref_table, 140., "table", move |e, t| {
                foreign(e, n, |x| x.ref_table = t);
            }),
        )
        .child(there)
        .child(action("fk-upd", &x.on_update, |x, a| x.on_update = a))
        .child(action("fk-del", &x.on_delete, |x, a| x.on_delete = a))
}
