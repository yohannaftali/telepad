//! Config page (#226): the files Telepad keeps its configuration in, the
//! settings as a form or as one JSON document, export / import as a zip.
//! Every save or import is previewed first and applied only by Apply.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Msg;
use telepad_app::config::{CfgMsg, CfgTab, ConfigPage, Form, Pending, Source};
use telepad_app::workspace::{Win, WsMsg};
use telepad_core::config::SetKind;
use telepad_core::store::{ImportMode, ThemePref};

use crate::icons::{self, label};
use crate::keymap;
use crate::menu::Item;
use crate::schemes;
use crate::table::{Col, Table};
use crate::theme::{Ink, pal};
use crate::turn::Spinner;
use crate::ui::{Act, Framed, P, wrap};

fn cfg(m: CfgMsg) -> Msg {
    Msg::Config(m)
}

pub fn page(p: &P<'_>) -> AnyElement {
    let (page, d) = (&p.m.config, &p.d.config);
    let busy = page.busy.is_some();
    let bar = wrap()
        .child(
            p.button("cfg-reload", icons::REFRESH, "Reload")
                .tooltip("Read every file again (unsaved form or JSON edits are dropped)")
                .disabled(busy)
                .on_click(p.send(cfg(CfgMsg::Refresh))),
        )
        .child(
            p.act("cfg-export", Act::Add, icons::EXPORT, "Export all…")
                .tooltip(
                    "Everything below as one .zip for another computer: hosts, groups, clusters, \
                     Remote Desktop settings, Portainers, settings, database connections, \
                     workspaces, Update Strategy and the fallback key path. Never a password, \
                     token or private key.",
                )
                .disabled(busy)
                .on_click(p.send(cfg(CfgMsg::Export))),
        )
        .child(
            Checkbox::new("cfg-history")
                .label("with history")
                .tooltip("Also the transfer / file operation / SQL / Portainer log (history.json)")
                .checked(d.with_history)
                .on_click(p.edit(|d, on: &bool| d.config.with_history = *on)),
        )
        .child(
            p.act("cfg-import", Act::Edit, icons::IMPORT, "Import…")
                .tooltip(
                    "Read a Telepad config .zip; you see what changes before anything is written",
                )
                .disabled(busy)
                .on_click(p.send(cfg(CfgMsg::PickImport))),
        )
        .when_some(page.busy, |d, b| d.child(Spinner::new()).child(p.note(b)))
        .when(!busy && page.loading, |d| {
            d.child(Spinner::new()).child(p.note("reading…"))
        });
    let tabs = CfgTab::ALL.map(|t| {
        let glyph = match t {
            CfgTab::Files => icons::FOLDERS,
            CfgTab::Settings => icons::SLIDERS,
            CfgTab::Json => icons::BRACES,
        };
        (glyph, t.title(), d.tab == t, cfg(CfgMsg::Tab(t)))
    });
    let unsaved = [
        d.form_dirty().then_some("Settings"),
        d.json_dirty().then_some("JSON"),
    ];
    let unsaved: Vec<&str> = unsaved.into_iter().flatten().collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(bar)
        .children(page.error.as_ref().map(|e| p.danger(e.clone())))
        .children(applied(p, page))
        .children(page.pending.as_ref().map(|x| pending(p, x, busy)))
        .child(p.tabs(tabs).when(!unsaved.is_empty(), |d| {
            d.child(p.warning(format!("● not saved: {}", unsaved.join(", "))))
        }))
        .children(match d.tab {
            CfgTab::Files => files(p, page),
            CfgTab::Settings => settings(p, busy),
            CfgTab::Json => json(p, page, busy),
        })
        .into_any_element()
}

fn frame(p: &P<'_>) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .p_2()
        .framed(6., p.cx.theme())
}

/// Notes and backups of the last Apply.
fn applied(p: &P<'_>, page: &ConfigPage) -> Option<Div> {
    if page.notes.is_empty() && page.backups.is_empty() {
        return None;
    }
    let backups = page.backups.iter().enumerate().map(|(n, b)| {
        let name = b.file_name().map_or_else(
            || b.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let path = SharedString::from(b.display().to_string());
        wrap()
            .child(
                p.note(format!("Backup: {name}"))
                    .id(("backup", n))
                    .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
            )
            .children(b.parent().map(|dir| {
                p.button(("backup-dir", n), icons::FOLDER, "Open folder")
                    .compact()
                    .on_click(p.send(Msg::OpenFolder(dir.to_path_buf())))
            }))
    });
    Some(
        frame(p)
            .child(
                wrap()
                    .child(label(icons::CHECK_CIRCLE, "Applied").font_weight(FontWeight::SEMIBOLD))
                    .child(
                        p.link("dismiss", "Dismiss")
                            .on_click(p.send(cfg(CfgMsg::DismissNotes))),
                    ),
            )
            .children(page.notes.iter().map(|n| label(icons::WARNING, n.clone())))
            .children(backups),
    )
}

/// What a save / import would change, with Apply / Cancel.
fn pending(p: &P<'_>, x: &Pending, busy: bool) -> Div {
    let c = pal(p.cx);
    let what = match &x.source {
        Source::Form => "Save settings".to_string(),
        Source::Json => "Save the JSON document".to_string(),
        Source::Zip(path) => format!("Import {}", path.display()),
    };
    let mut f = frame(p).child(div().font_weight(FontWeight::SEMIBOLD).child(what));
    if let Some(mf) = &x.manifest {
        let more = match x.history.len() {
            0 => String::new(),
            n => format!(" · {n} history entries"),
        };
        f = f.child(p.note(format!(
            "Exported by Telepad {} on {} UTC{more}",
            mf.telepad,
            telepad_core::history::format_utc(mf.created_at)
        )));
    }
    if !matches!(x.source, Source::Form) {
        f = f.child(
            wrap().children(
                [
                    (
                        ImportMode::Merge,
                        "Merge — add new items, update existing ones, keep the rest",
                    ),
                    (
                        ImportMode::Replace,
                        "Replace — exactly the file: items it does not name are removed",
                    ),
                ]
                .map(|(mode, text)| {
                    let core = p.core.clone();
                    Radio::new(text)
                        .label(text)
                        .checked(x.mode == mode)
                        .on_click(move |_, _, cx| {
                            core.update(cx, |c, cx| c.send(cfg(CfgMsg::Mode(mode)), cx));
                        })
                }),
            ),
        );
    }
    let changed: Vec<_> = x.areas.iter().filter(|a| a.any()).collect();
    let some = !changed.is_empty();
    f = if some {
        f.children(changed.iter().map(|a| {
            let count = |n: usize, word: &str, color: Ink| {
                (n > 0).then(|| p.color(color, format!("{n} {word}")))
            };
            div()
                .flex()
                .gap_4()
                .child(div().w(px(190.)).child(a.area))
                .children(count(a.added, "added", c.success))
                .children(count(a.changed, "changed", c.warning))
                .children(count(a.removed, "removed", c.danger))
        }))
    } else {
        f.child(p.note("Nothing changes."))
    };
    let unnamed = &p.m.config.unnamed;
    if x.mode == ImportMode::Replace && !unnamed.is_empty() {
        f = f.child(p.danger(format!(
            "Hosts removed because Telepad cannot use their name: {}",
            crate::host_editor::name_list(unnamed)
        )));
    }
    let act = if x.areas.iter().any(|a| a.removed > 0) {
        Act::Danger
    } else {
        Act::Edit
    };
    f.child(
        p.note(
            "telepad.db, preference.db and update.db are copied to <file>.telepad-<time>.bak \
             first.",
        )
        .text_size(px(12.)),
    )
    .child(
        wrap()
            .child(
                p.act("cfg-apply", act, icons::CHECK, "Apply")
                    .disabled(busy || !some)
                    .on_click(p.send(cfg(CfgMsg::Apply))),
            )
            .child(
                p.button("cfg-cancel", icons::X, "Cancel")
                    .on_click(p.send(cfg(CfgMsg::CancelPending))),
            ),
    )
}

fn files(p: &P<'_>, page: &ConfigPage) -> Vec<AnyElement> {
    let cells = page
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
                    "not there"
                } else if f.read_only {
                    "read-only"
                } else {
                    "editable"
                }
                .to_string(),
                f.path.display().to_string(),
                String::new(),
            ]
        })
        .collect();
    let dirs: Vec<_> = page
        .files
        .iter()
        .map(|f| f.path.parent().map(|d| d.to_path_buf()))
        .collect();
    let table = Table::new(
        p,
        "config-files",
        "Config files",
        vec![
            Col::new("File").keep(),
            Col::new("What it holds").grow(),
            Col::new("Size"),
            Col::new("Modified (UTC)"),
            Col::new("Schema"),
            Col::new("Kind"),
            Col::new("Path").mono(),
            Col::action("", 130.),
        ],
        cells,
    )
    .row_h(30.)
    .cell(move |row, col, p| {
        if col != 7 {
            return None;
        }
        let dir = dirs.get(row)?.clone()?;
        Some(
            p.button(("open-dir", row), icons::FOLDER, "Open folder")
                .compact()
                .h(px(24.))
                .on_click(p.send(Msg::OpenFolder(dir)))
                .into_any_element(),
        )
    });
    vec![
        p.note(
            "Telepad keeps its configuration in SQLite databases; JSON is only the editable and \
             exported form. Passwords and tokens are in the OS password store, keys in their \
             files.",
        )
        .into_any_element(),
        div()
            .id("cfg-files")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(table)
            .into_any_element(),
    ]
}

/// Save… and Revert of the form or the document.
fn save_bar(p: &P<'_>, dirty: bool, busy: bool, save: CfgMsg, revert: CfgMsg) -> Div {
    wrap()
        .child(
            p.act("cfg-save", Act::Edit, icons::SAVE, "Save…")
                .tooltip("Shows what changes, then Apply writes it")
                .disabled(!dirty || busy)
                .on_click(p.send(cfg(save))),
        )
        .child(
            p.button("cfg-revert", icons::UNDO, "Revert")
                .disabled(!dirty)
                .on_click(p.send(cfg(revert))),
        )
}

fn settings(p: &P<'_>, busy: bool) -> Vec<AnyElement> {
    let Some(now) = &p.m.config.current else {
        return Vec::new();
    };
    let d = &p.d.config;
    let f = &d.form;
    let heading = |t: &'static str| {
        div()
            .pt_2()
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(t)
    };
    let row = |name: &'static str, e: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap_4()
            .child(div().w(px(180.)).flex_none().child(name))
            .child(e)
    };
    let check = |name: &'static str, text: &'static str, on: bool, set: fn(&mut Form, bool)| {
        row(
            name,
            Checkbox::new(text)
                .label(text)
                .checked(on)
                .on_click(p.edit(move |d, on: &bool| set(&mut d.config.form, *on)))
                .into_any_element(),
        )
    };
    let text = |name: &'static str, value: &str, hint: &'static str, set: fn(&mut Form, String)| {
        row(
            name,
            div()
                .w(px(370.))
                .child(
                    p.field(name, value, move |d, t| set(&mut d.config.form, t))
                        .placeholder(hint),
                )
                .into_any_element(),
        )
    };
    let themes = [ThemePref::System, ThemePref::Light, ThemePref::Dark].map(|t| {
        Radio::new(t.title())
            .label(t.title())
            .checked(f.theme == t)
            .on_click(p.edit(move |d, _: &bool| d.config.form.theme = t))
    });
    let scheme = |key: &'static str, name: &str| {
        Item::edit(p, name, f.editor_scheme == key, move |d| {
            d.config.form.editor_scheme = key.into();
        })
    };
    let mut list = vec![scheme("", "Follow app theme")];
    list.extend(schemes::SCHEMES.iter().map(|s| scheme(s.key, s.name)));
    let colours = wrap().child(p.choice("scheme", schemes::name_of(&f.editor_scheme), list));
    let style = keymap::profile(&f.editor_keymap);
    let list = keymap::PROFILES
        .iter()
        .map(|x| {
            let key = if x.key == "vscode" { "" } else { x.key };
            Item::edit(p, x.name, x.key == style.key, move |d| {
                d.config.form.editor_keymap = key.into();
            })
        })
        .collect();
    let keys = wrap().child(p.choice("keymap", style.name, list));
    let connections = f.db_connections.iter().enumerate().map(|(n, c)| {
        wrap()
            .child(p.mono(c.key.clone()))
            .child(
                div().w(px(150.)).child(
                    p.field(("db-user", n), &c.user, move |d, t| {
                        if let Some(c) = d.config.form.db_connections.get_mut(n) {
                            c.user = t;
                        }
                    })
                    .placeholder("user"),
                ),
            )
            .child(
                div().w(px(150.)).child(
                    p.field(("db-name", n), &c.database, move |d, t| {
                        if let Some(c) = d.config.form.db_connections.get_mut(n) {
                            c.database = t;
                        }
                    })
                    .placeholder("database"),
                ),
            )
            .child(
                Checkbox::new(("db-ro", n))
                    .label("Read-only")
                    .checked(c.read_only)
                    .on_click(p.edit(move |d, on: &bool| {
                        if let Some(c) = d.config.form.db_connections.get_mut(n) {
                            c.read_only = *on;
                        }
                    })),
            )
            .child(p.note(if c.save_password {
                "password in the OS store"
            } else {
                "password not saved"
            }))
    });
    let sets = |k: SetKind| {
        let n = now.inventory.sets.get(&k).map_or(0, Vec::len);
        (n.to_string(), Msg::Ws(WsMsg::Open(Win::Sets(k))))
    };
    let (groups, clusters) = (sets(SetKind::Group), sets(SetKind::Cluster));
    let pages = [
        (
            "Hosts",
            now.inventory.hosts.len().to_string(),
            Msg::HostSync(telepad_app::hostsync::HsMsg::Open),
        ),
        ("Groups", groups.0, groups.1),
        ("Clusters", clusters.0, clusters.1),
        (
            "Portainers",
            now.inventory.portainers.len().to_string(),
            Msg::Portainer(telepad_app::portainer::PtMsg::OpenList),
        ),
        (
            "Update Strategy",
            if p.m.strategy.paused {
                "paused"
            } else {
                "running"
            }
            .to_string(),
            Msg::Ws(WsMsg::Open(Win::Strategy)),
        ),
    ];
    let pages = pages.into_iter().map(|(name, n, msg)| {
        row(
            name,
            wrap()
                .child(div().w(px(80.)).child(p.note(n)))
                .child(
                    p.button(name, icons::ARROW_RIGHT, "Open")
                        .compact()
                        .on_click(p.send(msg)),
                )
                .into_any_element(),
        )
    });
    let none = f.db_connections.is_empty();
    vec![
        save_bar(
            p,
            d.form_dirty(),
            busy,
            CfgMsg::SaveForm,
            CfgMsg::RevertForm,
        )
        .into_any_element(),
        div()
            .id("cfg-settings")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(heading("Appearance"))
            .child(row("Theme", wrap().children(themes).into_any_element()))
            .child(row("Editor colours", colours.into_any_element()))
            .child(row("Editor keys", keys.into_any_element()))
            .child(check(
                "Sidebar",
                "Icons only",
                f.sidebar_collapsed,
                |f, on| {
                    f.sidebar_collapsed = on;
                },
            ))
            .child(check(
                "Hosts page",
                "Show cards instead of the table",
                f.overview_cards,
                |f, on| f.overview_cards = on,
            ))
            .child(heading("Software update"))
            .child(check(
                "Check",
                "Look for new releases",
                f.update_enabled,
                |f, on| f.update_enabled = on,
            ))
            .child(text("Repository", &f.update_repo, "", |f, t| {
                f.update_repo = t;
            }))
            .child(check(
                "Install",
                "Download and install automatically",
                f.update_auto_install,
                |f, on| f.update_auto_install = on,
            ))
            .child(heading("SSH"))
            .child(text(
                "Fallback key",
                &f.identity_file,
                "~/.ssh/id_ed25519",
                |f, t| f.identity_file = t,
            ))
            .child(
                p.note(
                    "SSH_IDENTITY_FILE in .env: the key for hosts without IdentityFile (used \
                     after Telepad restarts)",
                )
                .text_size(px(12.)),
            )
            .child(text(
                "Host Management file",
                &f.hostsync_path,
                "~/.ssh/config",
                |f, t| f.hostsync_path = t,
            ))
            .child(heading("Database connections"))
            .children(connections)
            .child(
                p.note(if none {
                    "None saved yet (a database window saves its own)."
                } else {
                    "Remove a connection in the JSON tab (Replace)."
                })
                .text_size(px(12.)),
            )
            .child(heading("On their own pages"))
            .children(pages)
            .child(row(
                "Workspaces",
                p.note(format!(
                    "{} · workspace menu in the top bar",
                    p.m.wss.custom.len() + 1
                ))
                .into_any_element(),
            ))
            .into_any_element(),
    ]
}

fn json(p: &P<'_>, page: &ConfigPage, busy: bool) -> Vec<AnyElement> {
    if page.current.is_none() {
        return Vec::new();
    }
    let d = &p.d.config;
    let mut v = vec![
        save_bar(
            p,
            d.json_dirty(),
            busy,
            CfgMsg::SaveJson,
            CfgMsg::RevertJson,
        )
        .child(p.note(
            "The whole configuration (telepad/config); saved as Replace: what you delete here is \
             removed.",
        ))
        .into_any_element(),
    ];
    v.extend(
        page.problems
            .iter()
            .map(|x| p.danger(x.to_string()).into_any_element()),
    );
    v.push(
        div()
            .flex_1()
            .min_h_0()
            .child(crate::text_editor::view(
                p,
                crate::text_editor::Kind::Json,
                true,
            ))
            .into_any_element(),
    );
    v
}
