//! Config page (#226): the files Telepad keeps its configuration in, the
//! settings as a form or as one JSON document, and export / import of all of
//! it as a zip. Every save or import is previewed first and applied only by
//! Apply (a backup of the databases is written before).

use eframe::egui::{self, RichText};
use telepad_app::config::{CfgMsg, CfgTab, ConfigDraft, ConfigPage, Pending, Source};
use telepad_app::workspace::{Win, WsMsg};
use telepad_app::{Drafts, Model, Msg};
use telepad_core::store::{ImportMode, ThemePref};

use crate::icons::{self, label as il};
use crate::widgets::{Act, act_button, tab, tab_bar, usage_color};

pub const ICON: &str = icons::GEAR;
/// Label column of the Settings tab's groups (one width for all).
const LABEL_W: f32 = 180.0;

fn send(out: &mut Vec<Msg>, m: CfgMsg) {
    out.push(Msg::Config(m));
}

pub fn config_page(
    ui: &mut egui::Ui,
    m: &Model,
    d: &mut Drafts,
    focused: bool,
    out: &mut Vec<Msg>,
) {
    let page = &m.config;
    // A page restored with a workspace reads its files the first time it shows.
    if page.current.is_none() && !page.loading && page.error.is_none() {
        send(out, CfgMsg::Refresh);
    }
    let busy = page.busy.is_some();
    let dr = &mut d.config;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new(il(icons::REFRESH, "Reload")))
            .on_hover_text("Read every file again (unsaved form or JSON edits are dropped)")
            .clicked()
        {
            send(out, CfgMsg::Refresh);
        }
        ui.separator();
        if act_button(ui, !busy, Act::Add, &il(icons::EXPORT, "Export all…"))
            .on_hover_text(
                "Everything below as one .zip for another computer: hosts, groups, clusters, \
                 Remote Desktop settings, Portainers, settings, database connections, workspaces, \
                 Update Strategy and the fallback key path. Never a password, token or private key.",
            )
            .clicked()
        {
            send(out, CfgMsg::Export);
        }
        ui.checkbox(&mut dr.with_history, "with history")
            .on_hover_text("Also the transfer / file operation / SQL / Portainer log (history.json)");
        if act_button(ui, !busy, Act::Edit, &il(icons::IMPORT, "Import…"))
            .on_hover_text("Read a Telepad config .zip; you see what changes before anything is written")
            .clicked()
        {
            send(out, CfgMsg::PickImport);
        }
        if let Some(b) = page.busy {
            ui.spinner();
            ui.label(RichText::new(b).weak());
        } else if page.loading {
            ui.spinner();
            ui.label(RichText::new("reading…").weak());
        }
    });
    if let Some(e) = &page.error {
        ui.colored_label(usage_color(95.0), e);
    }
    applied_notes(ui, page, out);
    if let Some(p) = &page.pending {
        pending(ui, p, busy, out);
    }
    ui.add_space(4.0);
    tab_bar(ui, |ui| {
        for t in CfgTab::ALL {
            let mut title = t.title().to_string();
            if (t == CfgTab::Settings && dr.form_dirty()) || (t == CfgTab::Json && dr.json_dirty())
            {
                title.push_str(" ●");
            }
            if tab(ui, dr.tab == t, title).clicked() {
                send(out, CfgMsg::Tab(t));
            }
        }
    });
    match dr.tab {
        CfgTab::Files => files_tab(ui, page, &mut d.tables, out),
        CfgTab::Settings => settings_tab(ui, m, dr, busy, out),
        CfgTab::Json => json_tab(ui, page, dr, busy, focused, out),
    }
}

fn applied_notes(ui: &mut egui::Ui, page: &ConfigPage, out: &mut Vec<Msg>) {
    if page.notes.is_empty() && page.backups.is_empty() {
        return;
    }
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(il(icons::CHECK_CIRCLE, "Applied")).strong());
            if ui.small_button("Dismiss").clicked() {
                send(out, CfgMsg::DismissNotes);
            }
        });
        for n in &page.notes {
            ui.label(il(icons::WARNING, n));
        }
        for b in &page.backups {
            ui.horizontal(|ui| {
                let name = b.file_name().map_or_else(
                    || b.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                ui.label(RichText::new(format!("Backup: {name}")).weak())
                    .on_hover_text(b.display().to_string());
                if let Some(dir) = b.parent()
                    && ui.small_button(il(icons::FOLDER, "Open folder")).clicked()
                {
                    out.push(Msg::OpenFolder(dir.to_path_buf()));
                }
            });
        }
    });
}

/// What a save / import would change, with Apply / Cancel.
fn pending(ui: &mut egui::Ui, p: &Pending, busy: bool, out: &mut Vec<Msg>) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        let what = match &p.source {
            Source::Form => "Save settings".to_string(),
            Source::Json => "Save the JSON document".to_string(),
            Source::Zip(path) => format!("Import {}", path.display()),
        };
        ui.label(RichText::new(what).strong());
        if let Some(mf) = &p.manifest {
            ui.label(
                RichText::new(format!(
                    "Exported by Telepad {} on {} UTC{}",
                    mf.telepad,
                    telepad_core::history::format_utc(mf.created_at),
                    if p.history.is_empty() {
                        String::new()
                    } else {
                        format!(" · {} history entries", p.history.len())
                    }
                ))
                .weak(),
            );
        }
        if !matches!(p.source, Source::Form) {
            ui.horizontal(|ui| {
                for (mode, label, tip) in [
                    (
                        ImportMode::Merge,
                        "Merge",
                        "Add new items and update existing ones; keep everything the file does not name",
                    ),
                    (
                        ImportMode::Replace,
                        "Replace",
                        "Make Telepad's configuration exactly the file: items it does not name are removed",
                    ),
                ] {
                    if ui
                        .radio(p.mode == mode, label)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        send(out, CfgMsg::Mode(mode));
                    }
                }
            });
        }
        let changed: Vec<_> = p.areas.iter().filter(|a| a.any()).collect();
        if changed.is_empty() {
            ui.label(RichText::new("Nothing changes.").weak());
        } else {
            egui::Grid::new("cfg-preview")
                .num_columns(4)
                .spacing([16.0, 2.0])
                .show(ui, |ui| {
                    for a in &changed {
                        ui.label(a.area);
                        let n = |ui: &mut egui::Ui, v: usize, what: &str, c: egui::Color32| {
                            if v > 0 {
                                ui.colored_label(c, format!("{v} {what}"));
                            } else {
                                ui.label("");
                            }
                        };
                        n(ui, a.added, "added", usage_color(10.0));
                        n(ui, a.changed, "changed", usage_color(75.0));
                        n(ui, a.removed, "removed", usage_color(95.0));
                        ui.end_row();
                    }
                });
        }
        let removes = p.areas.iter().any(|a| a.removed > 0);
        ui.label(
            RichText::new(
                "telepad.db, preference.db and update.db are copied to <file>.telepad-<time>.bak first.",
            )
            .weak()
            .small(),
        );
        ui.horizontal(|ui| {
            let kind = if removes { Act::Danger } else { Act::Edit };
            if act_button(ui, !busy && !changed.is_empty(), kind, &il(icons::CHECK, "Apply"))
                .clicked()
            {
                send(out, CfgMsg::Apply);
            }
            if ui.button("Cancel").clicked() {
                send(out, CfgMsg::CancelPending);
            }
        });
    });
}

fn files_tab(
    ui: &mut egui::Ui,
    page: &ConfigPage,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Ev, Spec};
    ui.label(
        RichText::new(
            "Telepad keeps its configuration in SQLite databases; JSON is only the editable and \
             exported form. Passwords and tokens are in the OS password store, keys in their files.",
        )
        .weak(),
    );
    let cols = [
        Col::new("File"),
        Col::new("What it holds"),
        Col::new("Size"),
        Col::new("Modified (UTC)"),
        Col::new("Schema"),
        Col::new("Kind"),
        Col::new("Path").mono(),
        Col::action(""),
    ];
    let cells: Vec<Vec<String>> = page
        .files
        .iter()
        .map(|f| {
            vec![
                f.name.clone(),
                f.role.to_string(),
                if f.exists {
                    telepad_core::model::human_kb(f.size.div_ceil(1024))
                } else {
                    String::new()
                },
                f.modified
                    .map(telepad_core::history::format_utc)
                    .unwrap_or_default(),
                f.schema.map(|v| v.to_string()).unwrap_or_default(),
                if !f.exists {
                    "not there".into()
                } else if f.read_only {
                    "read-only".into()
                } else {
                    "editable".into()
                },
                f.path.display().to_string(),
                String::new(),
            ]
        })
        .collect();
    let spec = Spec::new("config-files", "Config files", &cols);
    table::show(
        ui,
        &spec,
        table::state_in(tables, "config-files"),
        &cells,
        |ui, ev| {
            if let Ev::Cell { row, col } = ev {
                let f = &page.files[row];
                match col {
                    0 => {
                        ui.label(RichText::new(&f.name).strong());
                    }
                    7 => {
                        if let Some(dir) = f.path.parent()
                            && ui.small_button(il(icons::FOLDER, "Open folder")).clicked()
                        {
                            out.push(Msg::OpenFolder(dir.to_path_buf()));
                        }
                    }
                    6 => table::mono(ui, &cells[row][6]),
                    _ => table::weak(ui, &cells[row][col]),
                }
            }
        },
    );
}

fn settings_tab(
    ui: &mut egui::Ui,
    m: &Model,
    dr: &mut ConfigDraft,
    busy: bool,
    out: &mut Vec<Msg>,
) {
    if m.config.current.is_none() {
        return;
    }
    let dirty = dr.form_dirty();
    ui.horizontal(|ui| {
        if act_button(ui, dirty && !busy, Act::Edit, &il(icons::SAVE, "Save…"))
            .on_hover_text("Shows what changes, then Apply writes it")
            .clicked()
        {
            send(out, CfgMsg::SaveForm);
        }
        if ui
            .add_enabled(dirty, egui::Button::new(il(icons::UNDO, "Revert")))
            .clicked()
        {
            send(out, CfgMsg::RevertForm);
        }
    });
    let f = &mut dr.form;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let heading = |ui: &mut egui::Ui, t: &str| {
                ui.add_space(8.0);
                ui.label(RichText::new(t).strong().size(15.0));
            };
            heading(ui, "Appearance");
            egui::Grid::new("cfg-appearance")
                .num_columns(2)
                .min_col_width(LABEL_W)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Theme");
                    ui.horizontal(|ui| {
                        for t in [ThemePref::System, ThemePref::Light, ThemePref::Dark] {
                            ui.radio_value(&mut f.theme, t, t.title());
                        }
                    });
                    ui.end_row();
                    ui.label("Sidebar");
                    ui.checkbox(&mut f.sidebar_collapsed, "Icons only");
                    ui.end_row();
                    ui.label("Hosts page");
                    ui.checkbox(&mut f.overview_cards, "Show cards instead of the table");
                    ui.end_row();
                    ui.label("Editor colours");
                    let name = crate::editor_theme::SCHEMES
                        .iter()
                        .find(|s| s.key == f.editor_scheme)
                        .map_or("Follow app theme", |s| s.name);
                    egui::ComboBox::from_id_salt("cfg-scheme")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut f.editor_scheme,
                                String::new(),
                                "Follow app theme",
                            );
                            for s in &crate::editor_theme::SCHEMES {
                                ui.selectable_value(
                                    &mut f.editor_scheme,
                                    s.key.to_string(),
                                    s.name,
                                );
                            }
                        });
                    ui.end_row();
                    ui.label("Editor keys");
                    let name = crate::keymap::PROFILES
                        .iter()
                        .find(|p| p.key == f.editor_keymap)
                        .map_or("VS Code", |p| p.name);
                    egui::ComboBox::from_id_salt("cfg-keymap")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for p in &crate::keymap::PROFILES {
                                let key = if p.key == crate::keymap::PROFILES[0].key {
                                    String::new()
                                } else {
                                    p.key.to_string()
                                };
                                ui.selectable_value(&mut f.editor_keymap, key, p.name);
                            }
                        });
                    ui.end_row();
                });
            heading(ui, "Software update");
            egui::Grid::new("cfg-update")
                .num_columns(2)
                .min_col_width(LABEL_W)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Check");
                    ui.checkbox(&mut f.update_enabled, "Look for new releases");
                    ui.end_row();
                    ui.label("Repository");
                    ui.add(egui::TextEdit::singleline(&mut f.update_repo).desired_width(280.0));
                    ui.end_row();
                    ui.label("Install");
                    ui.checkbox(
                        &mut f.update_auto_install,
                        "Download and install automatically",
                    );
                    ui.end_row();
                });
            heading(ui, "SSH");
            egui::Grid::new("cfg-ssh")
                .num_columns(2)
                .min_col_width(LABEL_W)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Fallback key");
                    ui.add(
                        egui::TextEdit::singleline(&mut f.identity_file)
                            .desired_width(360.0)
                            .hint_text("~/.ssh/id_ed25519"),
                    )
                    .on_hover_text(
                        "SSH_IDENTITY_FILE in .env: the key for hosts without IdentityFile \
                         (used after Telepad restarts)",
                    );
                    ui.end_row();
                    ui.label("Host Management file");
                    ui.add(
                        egui::TextEdit::singleline(&mut f.hostsync_path)
                            .desired_width(360.0)
                            .hint_text("~/.ssh/config"),
                    );
                    ui.end_row();
                });
            heading(ui, "Database connections");
            if f.db_connections.is_empty() {
                ui.label(RichText::new("None saved yet (a database window saves its own).").weak());
            } else {
                egui::Grid::new("cfg-db")
                    .num_columns(5)
                    .striped(true)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for c in &mut f.db_connections {
                            ui.label(RichText::new(&c.key).monospace());
                            ui.add(
                                egui::TextEdit::singleline(&mut c.user)
                                    .desired_width(120.0)
                                    .hint_text("user"),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut c.database)
                                    .desired_width(120.0)
                                    .hint_text("database"),
                            );
                            ui.checkbox(&mut c.read_only, "Read-only");
                            ui.label(
                                RichText::new(if c.save_password {
                                    "password in the OS store"
                                } else {
                                    "password not saved"
                                })
                                .weak(),
                            );
                            ui.end_row();
                        }
                    });
                ui.label(
                    RichText::new("Remove a connection in the JSON tab (Replace).")
                        .weak()
                        .small(),
                );
            }
            heading(ui, "On their own pages");
            let c = m.config.current.as_ref();
            let count = |k: telepad_core::config::SetKind| {
                c.and_then(|c| c.inventory.sets.get(&k)).map_or(0, Vec::len)
            };
            let rows: [(&str, String, Option<Msg>); 6] = [
                (
                    "Hosts",
                    format!("{}", c.map_or(0, |c| c.inventory.hosts.len())),
                    Some(Msg::HostSync(telepad_app::hostsync::HsMsg::Open)),
                ),
                (
                    "Groups",
                    count(telepad_core::config::SetKind::Group).to_string(),
                    Some(Msg::Ws(WsMsg::Open(Win::Sets(
                        telepad_core::config::SetKind::Group,
                    )))),
                ),
                (
                    "Clusters",
                    count(telepad_core::config::SetKind::Cluster).to_string(),
                    Some(Msg::Ws(WsMsg::Open(Win::Sets(
                        telepad_core::config::SetKind::Cluster,
                    )))),
                ),
                (
                    "Portainers",
                    format!("{}", c.map_or(0, |c| c.inventory.portainers.len())),
                    Some(Msg::Portainer(telepad_app::portainer::PtMsg::OpenList)),
                ),
                (
                    "Update Strategy",
                    if m.strategy.paused {
                        "paused"
                    } else {
                        "running"
                    }
                    .to_string(),
                    Some(Msg::Ws(WsMsg::Open(Win::Strategy))),
                ),
                ("Workspaces", format!("{}", m.wss.custom.len() + 1), None),
            ];
            egui::Grid::new("cfg-pages")
                .num_columns(3)
                .min_col_width(LABEL_W)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for (name, n, msg) in rows {
                        ui.label(name);
                        ui.label(RichText::new(n).weak());
                        match msg {
                            None => {
                                ui.label(RichText::new("workspace menu in the top bar").weak());
                            }
                            Some(msg) => {
                                if ui.small_button(il(icons::ARROW_RIGHT, "Open")).clicked() {
                                    out.push(msg);
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
        });
}

fn json_tab(
    ui: &mut egui::Ui,
    page: &ConfigPage,
    dr: &mut ConfigDraft,
    busy: bool,
    focused: bool,
    out: &mut Vec<Msg>,
) {
    if page.current.is_none() {
        return;
    }
    let dirty = dr.json_dirty();
    ui.horizontal_wrapped(|ui| {
        if act_button(ui, dirty && !busy, Act::Edit, &il(icons::SAVE, "Save…"))
            .on_hover_text("Checks the whole document, shows what changes, then Apply writes it")
            .clicked()
        {
            send(out, CfgMsg::SaveJson);
        }
        if ui
            .add_enabled(dirty, egui::Button::new(il(icons::UNDO, "Revert")))
            .clicked()
        {
            send(out, CfgMsg::RevertJson);
        }
        ui.label(
            RichText::new(
                "The whole configuration (telepad/config); saved as Replace: what you delete here is removed.",
            )
            .weak(),
        );
    });
    for p in &page.problems {
        ui.colored_label(usage_color(95.0), p.to_string());
    }
    super::text_editor::embedded(
        ui,
        0x00C0_F16C_0000,
        focused,
        "telepad-config.json",
        telepad_core::files::syntax::Lang::Json,
        &mut dr.json,
        &dr.json_base.clone(),
        true,
        out,
    );
}
