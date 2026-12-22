//! The dialogs of the database windows: the exact SQL before anything
//! changes (#52–#54), a value in full, columns shown (#138), export and
//! import (#139), whole-database dumps and SQL files (#244).

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Drafts;
use telepad_app::db::{DbConfirm, DbDraft, DbId, DbMsg, DbSession, ExportForm, import_statements};
use telepad_app::db_dump::{DumpForm, ZipFor, dump_tables};
use telepad_core::db::compress::Compression;
use telepad_core::db::dump::DumpSpec;
use telepad_core::db::io::{Format, Scope};
use telepad_core::db::restore::{RunOpts, head};
use telepad_core::db::{Engine, human_size};

use crate::database::{columns_open, cut, db, on, place};
use crate::files::progress;
use crate::icons::{self, label};
use crate::menu::Item;
use crate::theme::{Ink, pal};
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, P, copies, wrap};

/// Every dialog the database windows ask for now.
pub fn dialogs(p: &P<'_>) -> Vec<Dialog> {
    let mut v = Vec::new();
    for s in &p.m.db {
        let Some(d) = p.d.db.get(&s.id) else {
            continue;
        };
        v.extend(columns(p, s, d));
        v.extend(d.viewer.as_ref().map(|x| viewer(p, s.id, x)));
        v.extend(d.export.as_ref().map(|f| export(p, s, f)));
        v.extend(import(p, s, d));
        v.extend(d.dump.as_ref().map(|f| dump(p, s, f)));
        v.extend(run_file(p, s, d));
        v.extend(zip(p, s));
        v.extend(confirm(p, s, d));
    }
    v
}

fn bold(t: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(t.into())
}

fn small(p: &P<'_>, t: impl Into<SharedString>) -> Div {
    p.note(t).text_size(px(12.))
}

/// Lines of text in a box of their own.
fn lines(p: &P<'_>, id: &'static str, h: f32, list: Vec<String>, color: Option<Ink>) -> AnyElement {
    let more = list.len().saturating_sub(500);
    div()
        .id(id)
        .flex_none()
        .max_h(px(h))
        .overflow_y_scroll()
        .children(list.into_iter().take(500).map(|l| {
            p.mono(l)
                .text_size(px(12.))
                .when_some(color, |d, c| d.text_color(c))
        }))
        .when(more > 0, |d| d.child(small(p, format!("… {more} more"))))
        .into_any_element()
}

/// SQL that can be selected and copied, not changed.
fn sql(p: &P<'_>, id: &'static str, text: &str, most: usize) -> AnyElement {
    p.field(id, text, |_, _| {})
        .mono()
        .rows(text.lines().count().clamp(3, most))
        .read_only(true)
        .into_any_element()
}

/// The confirmation shown before anything changes: exact SQL, Run / Cancel.
fn confirm(p: &P<'_>, s: &DbSession, d: &DbDraft) -> Option<Dialog> {
    let id = s.id;
    let engine = s.engine();
    let (title, reasons, text, name) = match s.confirm.as_ref()? {
        DbConfirm::Query {
            reasons,
            statements,
            ..
        } => (
            "Run these statements?".to_string(),
            reasons.clone(),
            statements.join(";\n\n"),
            None,
        ),
        DbConfirm::Post { statements } => (
            format!("Save {} change(s)?", statements.len()),
            vec![
                "Runs in one transaction; each statement must change exactly one row, or \
                 nothing is saved"
                    .to_string(),
            ],
            statements
                .iter()
                .map(|x| x.display(engine))
                .collect::<Vec<_>>()
                .join(";\n"),
            None,
        ),
        DbConfirm::Ddl {
            title,
            statements,
            type_name,
            ..
        } => (
            format!("{title}?"),
            vec![
                match engine {
                    Engine::Postgres => "Runs in one transaction",
                    Engine::MySql => "MySQL commits each structure statement on its own",
                }
                .to_string(),
            ],
            statements.join(";\n\n"),
            type_name.clone(),
        ),
    };
    let ready = name.as_ref().is_none_or(|n| d.typed.trim() == n);
    let typed = name.map(|n| {
        let run = p.sends(db(DbMsg::ConfirmOk(id)));
        wrap().child(format!("Type {n} to confirm:")).child(
            div().w(px(220.)).child(
                p.field("db-typed", &d.typed, move |d, t| {
                    on(d, id, |d| d.typed = t);
                })
                .focused()
                .on_enter(move |cx| {
                    if ready {
                        run(cx);
                    }
                }),
            ),
        )
    });
    Some(
        Dialog::new(
            p,
            "db-confirm",
            icons::WARNING,
            title,
            db(DbMsg::ConfirmCancel(id)),
        )
        .width(680.)
        .children(reasons)
        .child(sql(p, "confirm-sql", &text, 16))
        .children(typed)
        .child(
            wrap()
                .child(
                    p.act("run", Act::Danger, icons::PLAY, "Run")
                        .disabled(!ready)
                        .on_click(p.send(db(DbMsg::ConfirmOk(id)))),
                )
                .child(
                    p.button("no", icons::X, "Cancel")
                        .on_click(p.send(db(DbMsg::ConfirmCancel(id)))),
                ),
        ),
    )
}

/// A value in full.
fn viewer(p: &P<'_>, id: DbId, (title, text): &(String, String)) -> Dialog {
    Dialog::with(
        p,
        "db-value",
        icons::EYE,
        format!("Value: {title}"),
        move |d| on(d, id, |d| d.viewer = None),
    )
    .width(700.)
    .child(sql(p, "value", text, 22))
    .child(
        wrap().child(
            p.button("copy", icons::COPY, "Copy")
                .on_click(copies(text.clone())),
        ),
    )
}

/// Columns of the grid (#138): a searchable list with a box per column.
fn columns(p: &P<'_>, s: &DbSession, d: &DbDraft) -> Option<Dialog> {
    let id = s.id;
    let close = columns_open(p, id)?;
    let g = s.data.grid.as_ref()?;
    let hidden = &s.data.hidden;
    let q = d.column_search.trim().to_lowercase();
    let set = |hidden| p.send(db(DbMsg::SetHidden { id, hidden }));
    let rows = g
        .columns
        .iter()
        .filter(|c| c.to_lowercase().contains(&q))
        .map(|c| {
            let shown = !hidden.contains(c);
            let mut h = hidden.clone();
            if shown {
                h.insert(c.clone());
            } else {
                h.remove(c);
            }
            let send = p.sends(db(DbMsg::SetHidden { id, hidden: h }));
            Checkbox::new(SharedString::from(c.clone()))
                .label(c.clone())
                .checked(shown)
                .on_click(move |_, _, cx| send(cx))
        });
    Some(
        Dialog::closing(p, "db-columns", icons::TABLE, "Columns", close)
            .width(360.)
            .child(
                p.field("column-search", &d.column_search, move |d, t| {
                    on(d, id, |d| d.column_search = t);
                })
                .placeholder("Search")
                .focused(),
            )
            .child(
                wrap()
                    .child(
                        p.button("all", icons::EYE, "Show all")
                            .small()
                            .on_click(set(Default::default())),
                    )
                    .child(
                        p.button("none", icons::X, "Hide all")
                            .small()
                            .on_click(set(g.columns.iter().cloned().collect())),
                    ),
            )
            .child(
                div()
                    .id("column-list")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows),
            ),
    )
}

// ---------------------------------------------------------- export, import

fn compressions(
    p: &P<'_>,
    now: Compression,
    set: impl Fn(&mut Drafts, Compression) + Clone + 'static,
) -> Div {
    wrap().children(Compression::ALL.map(|c| {
        let set = set.clone();
        Radio::new(c.title())
            .label(c.title())
            .checked(now == c)
            .on_click(p.edit(move |d, _: &bool| set(d, c)))
    }))
}

/// Export… (#139): format, which rows, columns.
fn export(p: &P<'_>, s: &DbSession, f: &ExportForm) -> Dialog {
    let id = s.id;
    let table = s.data.table.as_ref().map_or("", |t| t.table.as_str());
    let edit = move |d: &mut Drafts, f: &dyn Fn(&mut ExportForm)| {
        on(d, id, |d| {
            if let Some(x) = &mut d.export {
                f(x);
            }
        });
    };
    let check = |text: &'static str, on: bool, set: fn(&mut ExportForm, bool)| {
        Checkbox::new(text)
            .label(text)
            .checked(on)
            .on_click(p.edit(move |d, yes: &bool| edit(d, &|x| set(x, *yes))))
    };
    let formats = Format::ALL.map(|x| {
        Radio::new(x.title())
            .label(x.title())
            .checked(f.format == x)
            .on_click(p.edit(move |d, _: &bool| edit(d, &|f| f.format = x)))
    });
    let scopes = Scope::ALL.map(|x| {
        Radio::new(x.title())
            .label(x.title())
            .checked(f.scope == x)
            .on_click(p.edit(move |d, _: &bool| edit(d, &|f| f.scope = x)))
    });
    Dialog::new(
        p,
        "db-export",
        icons::EXPORT,
        format!("Export {table}"),
        db(DbMsg::ExportClose(id)),
    )
    .width(480.)
    .child(bold("Format"))
    .children(formats)
    .when(f.format.compressible(), |d| {
        d.child(bold("Compression"))
            .child(compressions(p, f.compression, move |d, c| {
                edit(d, &|f| f.compression = c)
            }))
    })
    .child(bold("Rows"))
    .children(scopes)
    .when(f.format == Format::Csv, |d| {
        d.child(check(
            "Separate with ; (for Excel in some languages)",
            f.semicolon,
            |f, on| f.semicolon = on,
        ))
    })
    .when(f.format == Format::Sql, |d| {
        d.child(check(
            "Start with CREATE TABLE (MySQL / MariaDB)",
            f.create,
            |f, on| f.create = on,
        ))
    })
    .when(!s.data.hidden.is_empty(), |d| {
        d.child(check("Also the hidden columns", f.all_columns, |f, on| {
            f.all_columns = on
        }))
    })
    .child(small(
        p,
        "Values longer than 64 KiB are cut, as in the grid; the result says how many.",
    ))
    .child(
        wrap()
            .child(
                p.act("export", Act::Add, icons::EXPORT, "Export…")
                    .on_click(p.send(db(DbMsg::ExportRun(id)))),
            )
            .child(
                p.button("no", icons::X, "Cancel")
                    .on_click(p.send(db(DbMsg::ExportClose(id)))),
            ),
    )
}

/// Import… (#139): the file read, its columns mapped to the table's, a
/// preview of the rows and of the SQL; runs only on Import.
fn import(p: &P<'_>, s: &DbSession, d: &DbDraft) -> Option<Dialog> {
    let id = s.id;
    let (v, info, t) = (s.import.as_ref()?, s.info.as_ref()?, s.data.table.as_ref()?);
    let engine = s.engine();
    let list = import_statements(engine, t, info, v, &d.import_map);
    let mut body = Vec::new();
    if v.file.format == Format::Sql {
        body.push(
            div()
                .child(format!(
                    "{} INSERT statement(s) into {}",
                    v.file.statements.len(),
                    t.table
                ))
                .into_any_element(),
        );
        if !v.file.refused.is_empty() {
            body.push(
                p.danger(format!(
                    "{} statement(s) are not INSERTs into this table and are left out:",
                    v.file.refused.len()
                ))
                .into_any_element(),
            );
            body.push(lines(
                p,
                "import-refused",
                90.,
                v.file.refused.clone(),
                None,
            ));
        }
    } else {
        body.push(
            div()
                .child(format!(
                    "{} row(s), {} column(s) — map each file column to a table column (or skip \
                     it)",
                    v.file.rows.len(),
                    v.file.headers.len()
                ))
                .into_any_element(),
        );
        let map = v.file.headers.iter().enumerate().map(|(i, h)| {
            let now = d.import_map.get(i).cloned().flatten();
            let item = |to: Option<String>| {
                let text = to.clone().unwrap_or_else(|| "(skip)".into());
                Item::edit(p, &text, to == now, move |d| {
                    on(d, id, |d| {
                        if d.import_map.len() <= i {
                            d.import_map.resize(i + 1, None);
                        }
                        d.import_map[i] = to.clone();
                    });
                })
            };
            let items = std::iter::once(None)
                .chain(info.columns.iter().map(|c| Some(c.name.clone())))
                .map(item)
                .collect();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(220.)).child(p.mono(h.clone()).truncate()))
                .child("→")
                .child(
                    p.choice(("map", i), now.as_deref().unwrap_or("(skip)"), items)
                        .small(),
                )
        });
        body.push(
            div()
                .id("import-map")
                .flex_none()
                .max_h(px(180.))
                .overflow_y_scroll()
                .children(map)
                .into_any_element(),
        );
        body.push(bold("First rows").into_any_element());
        let cell = |t: Div| div().w(px(150.)).flex_none().pr_2().child(t.truncate());
        let rows = v.file.rows.iter().take(10).map(|r| {
            div().flex().children(r.iter().map(|c| {
                cell(match c {
                    Some(x) => p.mono(cut(x)),
                    None => p.note("NULL").italic(),
                })
            }))
        });
        body.push(
            div()
                .id("import-rows")
                .flex_none()
                .max_h(px(150.))
                .overflow_scroll()
                .child(
                    div()
                        .flex()
                        .children(v.file.headers.iter().map(|h| cell(bold(h.clone())))),
                )
                .children(rows)
                .into_any_element(),
        );
    }
    let mut first: Vec<String> = list.iter().take(5).map(|x| x.display(engine)).collect();
    if list.len() > 5 {
        first.push(format!("… {} more", list.len() - 5));
    }
    let can = !list.is_empty() && !v.running && !s.read_only;
    Some(
        Dialog::new(
            p,
            "db-import",
            icons::IMPORT,
            format!("Import into {}", t.table),
            db(DbMsg::ImportClose(id)),
        )
        .width(800.)
        .child(p.mono(v.name.clone()).text_color(p.weak()))
        .children(body)
        .child(bold("SQL (first statements)"))
        .child(lines(p, "import-sql", 110., first, None))
        .child(small(
            p,
            "Runs in one transaction: the first error undoes everything.",
        ))
        .child(
            wrap()
                .child(
                    p.act(
                        "import",
                        Act::Add,
                        icons::IMPORT,
                        &format!("Import {} row(s)", list.len()),
                    )
                    .disabled(!can)
                    .on_click(p.send(db(DbMsg::ImportRun(id)))),
                )
                .when(v.running, |w| w.child(Spinner::new()))
                .child(
                    p.button("no", icons::X, "Cancel")
                        .disabled(v.running)
                        .on_click(p.send(db(DbMsg::ImportClose(id)))),
                ),
        ),
    )
}

// ------------------------------------------------- whole databases (#244)

/// Export database…: tables, what to write, rows per INSERT, compression.
fn dump(p: &P<'_>, s: &DbSession, f: &DumpForm) -> Dialog {
    let id = s.id;
    let my = s.engine() == Engine::MySql;
    let edit = move |d: &mut Drafts, f: &dyn Fn(&mut DumpForm)| {
        on(d, id, |d| {
            if let Some(x) = &mut d.dump {
                f(x);
            }
        });
    };
    let check = |text: &'static str, on: bool, set: fn(&mut DumpForm, bool)| {
        Checkbox::new(text)
            .label(text)
            .checked(on)
            .on_click(p.edit(move |d, yes: &bool| edit(d, &|x| set(x, *yes))))
    };
    let tables = dump_tables(s, &f.database, &f.schema);
    let list: Vec<AnyElement> = match &tables {
        None => vec![Spinner::new().into_any_element()],
        Some(t) if t.is_empty() => vec![p.note("No tables").into_any_element()],
        Some(t) => t
            .iter()
            .map(|name| {
                let n = name.clone();
                Checkbox::new(SharedString::from(name.clone()))
                    .label(name.clone())
                    .checked(!f.unticked.contains(name))
                    .on_click(p.edit(move |d, yes: &bool| {
                        edit(d, &|x| {
                            if *yes {
                                x.unticked.remove(&n);
                            } else {
                                x.unticked.insert(n.clone());
                            }
                        });
                    }))
                    .into_any_element()
            })
            .collect(),
    };
    let ticks = tables.clone().map(|t| {
        let n = t.iter().filter(|x| !f.unticked.contains(*x)).count();
        let of = format!("{n} of {}", t.len());
        wrap()
            .child(p.note(of))
            .child(
                p.button("all", icons::CHECK, "All")
                    .small()
                    .on_click(p.edit(move |d, _: &ClickEvent| {
                        edit(d, &|x| x.unticked.clear());
                    })),
            )
            .child(p.button("none", icons::X, "None").small().on_click(p.edit(
                move |d, _: &ClickEvent| {
                    edit(d, &|x| x.unticked = t.iter().cloned().collect());
                },
            )))
    });
    let left = div()
        .w(relative(0.42))
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .child(wrap().child(bold("Tables")).children(ticks))
        .child(
            div()
                .id("dump-tables")
                .max_h(px(320.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .children(list),
        );
    let right = div()
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .child(bold("Write"))
        .child(check("Structure (CREATE TABLE)", f.structure, |f, on| {
            f.structure = on
        }))
        .child(check("Data (INSERT)", f.data, |f, on| f.data = on))
        .child(check("Views", f.views, |f, on| f.views = on))
        .child(check("Procedures and functions", f.routines, |f, on| {
            f.routines = on
        }))
        .child(check(
            "Triggers (of the ticked tables)",
            f.triggers,
            |f, on| f.triggers = on,
        ))
        .when(my, |d| {
            d.child(check("Events", f.events, |f, on| f.events = on))
        })
        .child(bold("Options"))
        .child(
            check(
                "DROP … IF EXISTS before each CREATE",
                f.drop_first,
                |f, on| f.drop_first = on,
            )
            .tooltip("A restore then replaces what exists"),
        )
        .child(check(
            if my {
                "CREATE DATABASE and USE first"
            } else {
                "CREATE SCHEMA first"
            },
            f.create_database,
            |f, on| f.create_database = on,
        ))
        .when(my, |d| {
            d.child(
                check(
                    "Keep DEFINER= of views and routines",
                    f.keep_definer,
                    |f, on| f.keep_definer = on,
                )
                .tooltip("Off: the file restores for any user"),
            )
        })
        .child(
            wrap()
                .child("Rows per INSERT")
                .child(div().w(px(80.)).child(p.field(
                    "rows-per-insert",
                    &f.rows_per_insert,
                    move |d, t| edit(d, &|x| x.rows_per_insert = t.clone()),
                ))),
        )
        .child(bold("Compression"))
        .child(compressions(p, f.compression, move |d, c| {
            edit(d, &|x| x.compression = c);
        }));
    let file = DumpSpec {
        database: f.database.clone(),
        schema: f.schema.clone(),
        compression: f.compression,
        ..Default::default()
    }
    .file_name();
    Dialog::new(
        p,
        "db-dump",
        icons::EXPORT,
        format!("Export database {}", place(&f.database, &f.schema)),
        db(DbMsg::DumpClose(id)),
    )
    .width(660.)
    .child(small(p, "Reads only: works on Read-only connections too."))
    .child(div().flex().gap_3().child(left).child(right))
    .child(p.mono(format!("File: {file}")).text_color(p.weak()))
    .when(!my, |d| {
        d.child(small(
            p,
            format!(
                "Names keep the schema {}: the file restores into a schema of that name.",
                f.schema
            ),
        ))
    })
    .child(
        wrap()
            .child(
                p.act("export", Act::Add, icons::EXPORT, "Export…")
                    .disabled(tables.is_none())
                    .on_click(p.send(db(DbMsg::DumpRun(id)))),
            )
            .child(
                p.button("no", icons::X, "Cancel")
                    .on_click(p.send(db(DbMsg::DumpClose(id)))),
            ),
    )
}

/// Run SQL file: the preview, how to run, the database name typed, Run,
/// progress, result.
fn run_file(p: &P<'_>, s: &DbSession, d: &DbDraft) -> Option<Dialog> {
    let id = s.id;
    let v = s.run_file.as_ref()?;
    let plan = &v.file.plan;
    let c = pal(p.cx);
    let target = place(&v.database, &v.schema);
    let inner = if v.file.inner != v.file.name {
        format!(" · {}", v.file.inner)
    } else {
        String::new()
    };
    let about = format!(
        "{} · {} · {} on disk, {} SQL{inner}",
        v.file.name,
        v.file.packing,
        human_size(v.file.stored),
        human_size(plan.bytes)
    );
    let mut kinds: Vec<String> = plan
        .kinds
        .iter()
        .take(16)
        .map(|(k, n)| format!("{n} × {k}"))
        .collect();
    if plan.kinds.len() > 16 {
        kinds.push(format!("… {} more kinds", plan.kinds.len() - 16));
    }
    let mut body = vec![
        p.mono(about).text_color(p.weak()).into_any_element(),
        bold(format!("{} statement(s)", plan.statements.len())).into_any_element(),
        small(p, kinds.join("  |  ")).into_any_element(),
    ];
    let mut warn = |id, list: &[String], text: &str, color: Ink| {
        if !list.is_empty() {
            let text = format!("{} {text}", list.len());
            body.push(p.color(color, text).into_any_element());
            let color = (color == c.danger).then_some(color);
            body.push(lines(p, id, 90., list.to_vec(), color));
        }
    };
    warn(
        "run-danger",
        &plan.dangers,
        "statement(s) drop, empty or change every row:",
        c.danger,
    );
    warn(
        "run-switch",
        &plan.switches,
        "line(s) switch to or create another database:",
        c.warning,
    );
    warn(
        "run-client",
        &plan.unsupported,
        "line(s) are client commands the server does not take; they are not sent:",
        c.warning,
    );
    let text = &v.file.text.0;
    let first = plan
        .statements
        .iter()
        .take(6)
        .map(|x| format!("line {}: {}", x.line, head(&text[x.range.clone()])))
        .collect();
    body.push(bold("First statements").into_any_element());
    body.push(lines(p, "run-first", 90., first, None));

    let off = v.running || v.done.is_some();
    let o = &d.run_opts;
    let opt = move |d: &mut Drafts, f: &dyn Fn(&mut RunOpts)| on(d, id, |d| f(&mut d.run_opts));
    let check = |key: &'static str, text: String, on: bool, set: fn(&mut RunOpts, bool)| {
        Checkbox::new(key)
            .label(text)
            .checked(on)
            .disabled(off)
            .on_click(p.edit(move |d, yes: &bool| opt(d, &|x| set(x, *yes))))
    };
    if !plan.switches.is_empty() {
        let text =
            format!("Leave out USE / CREATE / DROP DATABASE lines (everything goes into {target})");
        body.push(
            check("skip", text, o.skip_switches, |o, on| o.skip_switches = on).into_any_element(),
        );
    }
    let stops = [
        ("Stop at the first error", true),
        ("Go on past errors (they are listed)", false),
    ]
    .map(|(text, stop)| {
        Radio::new(text)
            .label(text)
            .checked(o.stop_on_error == stop)
            .disabled(off)
            .on_click(p.edit(move |d, _: &bool| opt(d, &|x| x.stop_on_error = stop)))
    });
    body.push(wrap().children(stops).into_any_element());
    body.push(if s.engine() == Engine::Postgres {
        check(
            "one",
            "One transaction (an error or Cancel undoes everything)".into(),
            o.one_transaction,
            |o, on| o.one_transaction = on,
        )
        .into_any_element()
    } else {
        small(
            p,
            "MySQL / MariaDB commit each CREATE / DROP / ALTER on their own: what ran before a \
             stop stays.",
        )
        .into_any_element()
    });
    body.push(
        wrap()
            .child(format!("Type {} to confirm:", v.database))
            // No hint text: a greyed name looks typed already.
            .child(
                div().w(px(220.)).child(
                    p.field("run-typed", &d.run_typed, move |d, t| {
                        on(d, id, |d| d.run_typed = t);
                    })
                    .read_only(off),
                ),
            )
            .into_any_element(),
    );
    if let Some(x) = v.progress.as_ref().filter(|_| v.done.is_none()) {
        let part = x.bytes as f32 / x.total_bytes.max(1) as f32;
        let text = format!(
            "{} of {} statement(s) · {} failed",
            x.done, x.total, x.failed
        );
        body.push(progress(p, part, text).into_any_element());
    }
    if let Some(r) = &v.done {
        let color = if r.ok() { c.success } else { c.danger };
        body.push(
            p.color(color, format!("{} ({} ms)", r.summary(), r.millis))
                .into_any_element(),
        );
        let list = r
            .failures
            .iter()
            .map(|f| format!("#{} line {}: {} — {}", f.number, f.line, f.head, f.error))
            .collect();
        body.push(lines(p, "run-failed", 110., list, Some(c.danger)));
    }
    let total = plan.to_run(o.skip_switches);
    let ok = !v.running && d.run_typed.trim() == v.database && total > 0 && !s.read_only;
    let end = if v.done.is_some() { "Close" } else { "Cancel" };
    // Not closed by Escape while it runs.
    let close = if v.running {
        std::rc::Rc::new(|_: &mut App| {}) as std::rc::Rc<dyn Fn(&mut App)>
    } else {
        p.sends(db(DbMsg::RunFileClose(id)))
    };
    Some(
        Dialog::closing(
            p,
            "db-run-file",
            icons::PLAY,
            format!("Run SQL file into {target}"),
            close,
        )
        .width(760.)
        .children(body)
        .child(
            wrap()
                .when(v.done.is_none(), |w| {
                    let text = format!("Run {total} statement(s)");
                    w.child(
                        p.act("run", Act::Danger, icons::PLAY, &text)
                            .disabled(!ok)
                            .on_click(p.send(db(DbMsg::RunFileRun(id)))),
                    )
                })
                .map(|w| {
                    if v.running {
                        w.child(Spinner::new()).child(
                            p.button("stop", icons::STOP, "Cancel")
                                .on_click(p.send(db(DbMsg::Cancel(id)))),
                        )
                    } else {
                        w.child(
                            p.button("close", icons::X, end)
                                .on_click(p.send(db(DbMsg::RunFileClose(id)))),
                        )
                    }
                }),
        ),
    )
}

/// A zip with several SQL / CSV files: which one.
fn zip(p: &P<'_>, s: &DbSession) -> Option<Dialog> {
    let id = s.id;
    let z = s.zip_choice.as_ref()?;
    let what = match &z.purpose {
        ZipFor::Import => "import".to_string(),
        ZipFor::RunFile { database, schema } => format!("run into {}", place(database, schema)),
    };
    let name = z.path.file_name().map(|n| n.to_string_lossy().into_owned());
    let pick = |entry| db(DbMsg::ZipPick { id, entry });
    let list = z.entries.iter().enumerate().map(|(n, e)| {
        gpui_kit::component::button::Button::new(("zip", n))
            .outline()
            .child(label(icons::FILE, e.clone()))
            .on_click(p.send(pick(Some(e.clone()))))
    });
    Some(
        Dialog::new(
            p,
            "db-zip",
            icons::FOLDER_OPEN,
            "Choose a file in the zip",
            pick(None),
        )
        .child(p.note(format!(
            "{} holds {} files to {what}:",
            name.unwrap_or_default(),
            z.entries.len()
        )))
        .child(
            div()
                .id("zip-list")
                .max_h(px(280.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .children(list),
        )
        .child(
            wrap().child(
                p.button("no", icons::X, "Cancel")
                    .on_click(p.send(pick(None))),
            ),
        ),
    )
}
