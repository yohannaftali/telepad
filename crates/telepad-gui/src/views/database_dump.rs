//! Export database, Run SQL file and the zip entry chooser of a database
//! window (#244): toolbar buttons with progress, tree menu items and the
//! three dialogs. The model is `telepad_app::db_dump`.

use eframe::egui::{self, Color32, RichText};

use telepad_app::Msg;
use telepad_app::db::{DbDraft, DbMsg, DbSession};
use telepad_app::db_dump::{ZipFor, dump_tables};
use telepad_core::db::compress::Compression;
use telepad_core::db::{Engine, human_size};

use crate::icons::{self, label as il};
use crate::widgets::{Act, act_button, usage_color};

fn send(out: &mut Vec<Msg>, m: DbMsg) {
    out.push(Msg::Db(m));
}

fn red() -> Color32 {
    usage_color(95.0)
}

fn amber() -> Color32 {
    usage_color(80.0)
}

/// "shop" or "crm.public".
fn place(database: &str, schema: &str) -> String {
    if schema.is_empty() {
        database.to_string()
    } else {
        format!("{database}.{schema}")
    }
}

/// Toolbar: Export database… / Run SQL file… for the current database, and
/// the progress of a running one.
pub fn toolbar(ui: &mut egui::Ui, s: &DbSession, out: &mut Vec<Msg>) {
    let id = s.id;
    let current = s
        .current
        .clone()
        .filter(|(db, sc)| !db.is_empty() && (s.engine() == Engine::MySql || !sc.is_empty()));
    ui.separator();
    if let Some(p) = &s.dumping {
        ui.spinner();
        let what = if p.what.is_empty() {
            "starting".to_string()
        } else {
            p.what.clone()
        };
        ui.label(format!(
            "exporting database… {what} ({}/{} tables) · {} row(s) · {}",
            p.done.min(p.tables),
            p.tables,
            p.rows,
            human_size(p.bytes)
        ));
        if ui.button(il(icons::STOP, "Cancel")).clicked() {
            send(out, DbMsg::Cancel(id));
        }
        return;
    }
    let hint = |what: &str| match &current {
        Some((db, sc)) => format!("{what} {}", place(db, sc)),
        None if s.engine() == Engine::Postgres => "Choose a schema in the tree first".into(),
        None => "Choose a database in the tree first".into(),
    };
    if ui
        .add_enabled(
            current.is_some(),
            egui::Button::new(il(icons::EXPORT, "Export database…")),
        )
        .on_hover_text(hint("Write a .sql / .sql.gz / .sql.zip dump of"))
        .on_disabled_hover_text(hint(""))
        .clicked()
        && let Some((database, schema)) = current.clone()
    {
        send(
            out,
            DbMsg::DumpOpen {
                id,
                database,
                schema,
            },
        );
    }
    if act_button(
        ui,
        current.is_some() && !s.read_only,
        Act::Caution,
        &il(icons::PLAY, "Run SQL file…"),
    )
    .on_hover_text(hint("Restore a .sql / .sql.gz / .sql.zip file into"))
    .on_disabled_hover_text(if s.read_only {
        "Switch Read-only off to run a SQL file".to_string()
    } else {
        hint("")
    })
    .clicked()
        && let Some((database, schema)) = current
    {
        send(
            out,
            DbMsg::RunFileOpen {
                id,
                database,
                schema,
            },
        );
    }
}

/// Items of a database's (PostgreSQL: schema's) right-click menu.
pub fn node_items(ui: &mut egui::Ui, s: &DbSession, db: &str, schema: &str, out: &mut Vec<Msg>) {
    let id = s.id;
    if ui.button(il(icons::EXPORT, "Export database…")).clicked() {
        send(
            out,
            DbMsg::DumpOpen {
                id,
                database: db.into(),
                schema: schema.into(),
            },
        );
        ui.close();
    }
    if act_button(
        ui,
        !s.read_only,
        Act::Caution,
        &il(icons::PLAY, "Run SQL file…"),
    )
    .clicked()
    {
        send(
            out,
            DbMsg::RunFileOpen {
                id,
                database: db.into(),
                schema: schema.into(),
            },
        );
        ui.close();
    }
}

pub fn dialogs(ui: &mut egui::Ui, s: &DbSession, d: &mut DbDraft, out: &mut Vec<Msg>) {
    dump_dialog(ui, s, d, out);
    run_file_dialog(ui, s, d, out);
    zip_dialog(ui, s, out);
}

/// Export database…: tables, what to write, rows per INSERT, compression.
fn dump_dialog(ui: &mut egui::Ui, s: &DbSession, d: &mut DbDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    let engine = s.engine();
    let Some(f) = d.dump.as_mut() else {
        return;
    };
    let tables = dump_tables(s, &f.database, &f.schema);
    let mut run = false;
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique(("db-dump", id))).show(ui.ctx(), |ui| {
        ui.set_width(560.0);
        ui.heading(il(
            icons::EXPORT,
            &format!("Export database {}", place(&f.database, &f.schema)),
        ));
        ui.label(
            RichText::new("Reads only: works on Read-only connections too.")
                .weak()
                .small(),
        );
        ui.add_space(4.0);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.strong("Tables");
                if let Some(t) = &tables {
                    let n = t.iter().filter(|x| !f.unticked.contains(*x)).count();
                    ui.label(RichText::new(format!("{n} of {}", t.len())).weak());
                    if ui.small_button("All").clicked() {
                        f.unticked.clear();
                    }
                    if ui.small_button("None").clicked() {
                        f.unticked = t.iter().cloned().collect();
                    }
                }
            });
            egui::ScrollArea::vertical()
                .id_salt(("db-dump-tables", id))
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| match &tables {
                    None => {
                        ui.spinner();
                    }
                    Some(t) if t.is_empty() => {
                        ui.label(RichText::new("No tables").weak());
                    }
                    Some(t) => {
                        for name in t {
                            let mut on = !f.unticked.contains(name);
                            if ui.checkbox(&mut on, name).changed() {
                                if on {
                                    f.unticked.remove(name);
                                } else {
                                    f.unticked.insert(name.clone());
                                }
                            }
                        }
                    }
                });
            let ui = &mut cols[1];
            ui.strong("Write");
            ui.checkbox(&mut f.structure, "Structure (CREATE TABLE)");
            ui.checkbox(&mut f.data, "Data (INSERT)");
            ui.checkbox(&mut f.views, "Views");
            ui.checkbox(
                &mut f.routines,
                if engine == Engine::MySql {
                    "Procedures and functions"
                } else {
                    "Functions and procedures"
                },
            );
            ui.checkbox(&mut f.triggers, "Triggers (of the ticked tables)");
            if engine == Engine::MySql {
                ui.checkbox(&mut f.events, "Events");
            }
            ui.add_space(4.0);
            ui.strong("Options");
            ui.checkbox(&mut f.drop_first, "DROP … IF EXISTS before each CREATE")
                .on_hover_text("A restore then replaces what exists");
            ui.checkbox(
                &mut f.create_database,
                if engine == Engine::MySql {
                    "CREATE DATABASE and USE first"
                } else {
                    "CREATE SCHEMA first"
                },
            );
            if engine == Engine::MySql {
                ui.checkbox(&mut f.keep_definer, "Keep DEFINER= of views and routines")
                    .on_hover_text("Off: the file restores for any user");
            }
            ui.horizontal(|ui| {
                ui.label("Rows per INSERT");
                ui.add(egui::TextEdit::singleline(&mut f.rows_per_insert).desired_width(60.0));
            });
            ui.add_space(4.0);
            ui.strong("Compression");
            ui.horizontal(|ui| {
                for c in Compression::ALL {
                    ui.radio_value(&mut f.compression, c, c.title());
                }
            });
        });
        let file = telepad_core::db::dump::DumpSpec {
            database: f.database.clone(),
            schema: f.schema.clone(),
            compression: f.compression,
            ..Default::default()
        }
        .file_name();
        ui.label(RichText::new(format!("File: {file}")).monospace().weak());
        if engine == Engine::Postgres {
            ui.label(
                RichText::new(format!(
                    "Names keep the schema {}: the file restores into a schema of that name.",
                    f.schema
                ))
                .weak()
                .small(),
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if act_button(
                ui,
                tables.is_some(),
                Act::Add,
                &il(icons::EXPORT, "Export…"),
            )
            .clicked()
            {
                run = true;
            }
            if ui.button("Cancel").clicked() {
                close = true;
            }
        });
    });
    if run {
        send(out, DbMsg::DumpRun(id));
    } else if close || modal.should_close() {
        send(out, DbMsg::DumpClose(id));
    }
}

fn list(ui: &mut egui::Ui, salt: (&str, u64), lines: &[String], color: Option<Color32>) {
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .max_height(90.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for l in lines.iter().take(500) {
                let t = RichText::new(l).monospace().small();
                match color {
                    Some(c) => ui.label(t.color(c)),
                    None => ui.label(t),
                };
            }
            if lines.len() > 500 {
                ui.label(RichText::new(format!("… {} more", lines.len() - 500)).weak());
            }
        });
}

/// Run SQL file: the preview, how to run, the database name typed, Run,
/// progress, result.
fn run_file_dialog(ui: &mut egui::Ui, s: &DbSession, d: &mut DbDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    let engine = s.engine();
    let Some(v) = &s.run_file else {
        return;
    };
    let plan = &v.file.plan;
    let target = place(&v.database, &v.schema);
    let modal = egui::Modal::new(egui::Id::unique(("db-runfile", id))).show(ui.ctx(), |ui| {
        ui.set_width(720.0);
        ui.heading(il(icons::PLAY, &format!("Run SQL file into {target}")));
        let mut about = format!(
            "{} · {} · {} on disk, {} SQL",
            v.file.name,
            v.file.packing,
            human_size(v.file.stored),
            human_size(plan.bytes)
        );
        if v.file.inner != v.file.name {
            about.push_str(&format!(" · {}", v.file.inner));
        }
        ui.label(RichText::new(about).monospace().weak());
        ui.add_space(4.0);
        let total = plan.to_run(d.run_opts.skip_switches);
        ui.strong(format!("{} statement(s)", plan.statements.len()));
        ui.horizontal_wrapped(|ui| {
            for (k, n) in plan.kinds.iter().take(16) {
                ui.label(RichText::new(format!("{n} × {k}")).monospace().small());
                ui.separator();
            }
            if plan.kinds.len() > 16 {
                ui.label(RichText::new(format!("… {} more kinds", plan.kinds.len() - 16)).weak());
            }
        });
        if !plan.dangers.is_empty() {
            ui.colored_label(
                red(),
                format!(
                    "{} {} statement(s) drop, empty or change every row:",
                    icons::WARNING,
                    plan.dangers.len()
                ),
            );
            list(ui, ("db-run-danger", id), &plan.dangers, Some(red()));
        }
        if !plan.switches.is_empty() {
            ui.colored_label(
                amber(),
                format!(
                    "{} {} line(s) switch to or create another database:",
                    icons::WARNING,
                    plan.switches.len()
                ),
            );
            list(ui, ("db-run-switch", id), &plan.switches, None);
        }
        if !plan.unsupported.is_empty() {
            ui.colored_label(
                amber(),
                format!(
                    "{} {} line(s) are client commands the server does not take; they are not sent:",
                    icons::WARNING,
                    plan.unsupported.len()
                ),
            );
            list(ui, ("db-run-unsup", id), &plan.unsupported, None);
        }
        ui.add_space(2.0);
        ui.strong("First statements");
        let text = &v.file.text.0;
        let first: Vec<String> = plan
            .statements
            .iter()
            .take(6)
            .map(|st| {
                format!(
                    "line {}: {}",
                    st.line,
                    telepad_core::db::restore::head(&text[st.range.clone()])
                )
            })
            .collect();
        list(ui, ("db-run-first", id), &first, None);
        ui.separator();

        let running = v.running;
        ui.add_enabled_ui(!running && v.done.is_none(), |ui| {
            let o = &mut d.run_opts;
            if !plan.switches.is_empty() {
                ui.checkbox(
                    &mut o.skip_switches,
                    format!("Leave out USE / CREATE / DROP DATABASE lines (everything goes into {target})"),
                );
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut o.stop_on_error, true, "Stop at the first error");
                ui.radio_value(&mut o.stop_on_error, false, "Go on past errors (they are listed)");
            });
            if engine == Engine::Postgres {
                ui.checkbox(&mut o.one_transaction, "One transaction (an error or Cancel undoes everything)");
            } else {
                ui.label(
                    RichText::new(
                        "MySQL / MariaDB commit each CREATE / DROP / ALTER on their own: what ran before a stop stays.",
                    )
                    .weak()
                    .small(),
                );
            }
            ui.horizontal(|ui| {
                ui.label(format!("Type {} to confirm:", v.database));
                // No hint text: a greyed name looks typed already.
                ui.add(egui::TextEdit::singleline(&mut d.run_typed).desired_width(200.0));
            });
        });
        if let Some(p) = &v.progress
            && (running || v.done.is_none())
        {
            let frac = if p.total_bytes > 0 {
                p.bytes as f32 / p.total_bytes as f32
            } else {
                0.0
            };
            ui.add(egui::ProgressBar::new(frac).text(format!(
                "{} of {} statement(s) · {} failed",
                p.done, p.total, p.failed
            )));
        }
        if let Some(r) = &v.done {
            let ok = r.ok();
            let c = if ok { usage_color(10.0) } else { red() };
            let icon = if ok {
                icons::CHECK_CIRCLE
            } else {
                icons::X_CIRCLE
            };
            ui.colored_label(c, format!("{icon} {} ({} ms)", r.summary(), r.millis));
            if !r.failures.is_empty() {
                let lines: Vec<String> = r
                    .failures
                    .iter()
                    .map(|f| format!("#{} line {}: {} — {}", f.number, f.line, f.head, f.error))
                    .collect();
                list(ui, ("db-run-fail", id), &lines, Some(red()));
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if v.done.is_none() {
                let typed = d.run_typed.trim() == v.database;
                if act_button(
                    ui,
                    !running && typed && total > 0 && !s.read_only,
                    Act::Danger,
                    &il(icons::PLAY, &format!("Run {total} statement(s)")),
                )
                .clicked()
                {
                    send(out, DbMsg::RunFileRun(id));
                }
            }
            if running {
                ui.spinner();
                if ui.button(il(icons::STOP, "Cancel")).clicked() {
                    send(out, DbMsg::Cancel(id));
                }
            } else {
                let label = if v.done.is_some() { "Close" } else { "Cancel" };
                if ui.button(label).clicked() {
                    send(out, DbMsg::RunFileClose(id));
                }
            }
        });
    });
    if modal.should_close() && !v.running {
        send(out, DbMsg::RunFileClose(id));
    }
}

/// A zip with several SQL / CSV files: which one.
fn zip_dialog(ui: &mut egui::Ui, s: &DbSession, out: &mut Vec<Msg>) {
    let id = s.id;
    let Some(c) = &s.zip_choice else {
        return;
    };
    let modal = egui::Modal::new(egui::Id::unique(("db-zip", id))).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        let what = match &c.purpose {
            ZipFor::Import => "import".to_string(),
            ZipFor::RunFile { database, schema } => {
                format!("run into {}", place(database, schema))
            }
        };
        ui.heading(il(icons::FOLDER_OPEN, "Choose a file in the zip"));
        ui.label(
            RichText::new(format!(
                "{} holds {} files to {what}:",
                c.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                c.entries.len()
            ))
            .weak(),
        );
        egui::ScrollArea::vertical()
            .id_salt(("db-zip-list", id))
            .max_height(260.0)
            .show(ui, |ui| {
                for e in &c.entries {
                    if ui.button(RichText::new(e).monospace()).clicked() {
                        send(
                            out,
                            DbMsg::ZipPick {
                                id,
                                entry: Some(e.clone()),
                            },
                        );
                    }
                }
            });
        ui.add_space(6.0);
        if ui.button("Cancel").clicked() {
            send(out, DbMsg::ZipPick { id, entry: None });
        }
    });
    if modal.should_close() {
        send(out, DbMsg::ZipPick { id, entry: None });
    }
}
