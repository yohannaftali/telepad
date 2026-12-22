//! Host Management (#58): Telepad's hosts (left) next to an OpenSSH config
//! file (right), copy / edit / delete per host or all at once, then Apply.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::hostsync::{HostForm, HostSync, HsMsg, Mode, Pending, Side};
use telepad_app::{Drafts, Msg};
use telepad_core::config::{Access, HostEntry};
use telepad_core::hostsync::{Row, RowState};

use crate::icons::{self, icon, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, P, tool, wrap};

fn hs(m: HsMsg) -> Msg {
    Msg::HostSync(m)
}

/// `user@host:port`, as the table shows a host.
fn target(h: &HostEntry) -> String {
    let mut s = h.target();
    if h.port != h.access.default_port() {
        s.push_str(&format!(":{}", h.port));
    }
    if h.access == Access::Rdp {
        s.push_str(" (RDP)");
    }
    s
}

pub fn page(p: &P<'_>) -> AnyElement {
    let Some(s) = &p.m.host_sync else {
        return div().into_any_element();
    };
    let d = &p.d.host_sync;
    let message = match (&s.error, &s.notice) {
        (Some(e), _) => Some(p.danger(e.clone())),
        (None, Some(n)) => Some(p.color(pal(p.cx).success, n.clone())),
        _ => None,
    };
    let rows = shown(p, s);
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(sides(p, s))
        .child(toolbar(p))
        .when(!d.selected.is_empty(), |b| b.child(selection(p)))
        .children(message)
        .child(select_all(p, &rows))
        .child(div().flex_1().min_h_0().child(table(p, s, rows)))
        .child(footer(p, s))
        .into_any_element()
}

/// Telepad's side and the config's side: what they are, and their files.
fn sides(p: &P<'_>, s: &HostSync) -> Div {
    let half = || div().flex_1().min_w_0().flex().flex_col().gap_1();
    let bold = |g, t: &'static str| label(g, t).font_weight(FontWeight::SEMIBOLD);
    let small = |t: String| p.note(t).text_size(px(12.)).truncate();
    let db =
        p.m.db_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
    let import = vec![
        Item::new(p, icons::IMPORT, "From a file…", Msg::Import),
        Item::new(p, icons::IMPORT, "From ~/.ssh/config", Msg::ImportSshConfig),
        Item::new(p, icons::COPY, "From pasted text…", Msg::PasteImport),
    ];
    let browse = |id: &'static str, text: &'static str, folder: bool| {
        p.button(id, icons::FOLDER_OPEN, text)
            .compact()
            .on_click(p.send(hs(HsMsg::Browse { folder })))
    };
    div()
        .flex()
        .flex_none()
        .gap_4()
        .child(
            half()
                .child(
                    wrap()
                        .child(bold(icons::DATABASE, "Telepad database"))
                        .child(p.note(format!("{} hosts", p.m.hosts.len()))),
                )
                .child(small(db))
                // Add / import / export (#93): straight into Telepad's
                // database, not pending like "Add to Telepad…" below.
                .child(
                    wrap()
                        .child(
                            p.act("hs-new", Act::Add, icons::PLUS, "Add host…")
                                .compact()
                                .tooltip("Add one host to Telepad now (the host editor)")
                                .on_click(p.send(Msg::AddHost)),
                        )
                        .child(
                            p.choice("hs-import", "Import", import)
                                .compact()
                                .tooltip("Import hosts into Telepad"),
                        )
                        .child(
                            p.button("hs-export", icons::EXPORT, "Export…")
                                .compact()
                                .tooltip(
                                    "Telepad's hosts as JSON (re-importable) or an OpenSSH config",
                                )
                                .on_click(p.send(Msg::Export)),
                        ),
                ),
        )
        .child(
            half()
                .child(
                    wrap()
                        .child(bold(icons::DESKTOP, "OpenSSH config"))
                        .children(
                            s.file
                                .as_ref()
                                .map(|f| p.note(format!("{} hosts", f.hosts().len()))),
                        )
                        .when(s.loading, |d| d.child(Spinner::new())),
                )
                .child(small(s.path.clone()))
                .child(
                    wrap()
                        .child(browse("hs-file", "File…", false))
                        .child(browse("hs-folder", "Folder…", true).tooltip("Its `config` file"))
                        .child(
                            p.button("hs-reload", icons::REFRESH, "Reload")
                                .compact()
                                .on_click(p.send(hs(HsMsg::Reload))),
                        ),
                ),
        )
}

fn toolbar(p: &P<'_>) -> Div {
    let d = &p.d.host_sync;
    let danger = pal(p.cx).danger;
    let bulk = |id: &'static str, text: &'static str, from: Side| {
        let to = match from {
            Side::Telepad => "Merge: add missing, update different, keep the config's own",
            Side::Config => "Merge: add missing, update different, keep Telepad's own",
        };
        let all = match from {
            Side::Telepad => "Replace: the config becomes a copy (its own hosts are removed)",
            Side::Config => "Replace: Telepad becomes a copy (its own hosts are removed)",
        };
        let msg = |mode| hs(HsMsg::Bulk { from, mode });
        p.choice(
            id,
            text,
            vec![
                Item::new(p, icons::PLUS, to, msg(Mode::Merge)),
                Item::new(p, icons::TRASH, all, msg(Mode::Replace)).color(danger),
            ],
        )
    };
    wrap()
        .child(
            div().w(px(180.)).child(
                p.field("hs-filter", &d.filter, |d, t| d.host_sync.filter = t)
                    .placeholder("Search"),
            ),
        )
        .child(
            Checkbox::new("hs-differences")
                .label("Only differences")
                .checked(d.only_differences)
                .on_click(p.edit(|d, on: &bool| d.host_sync.only_differences = *on)),
        )
        .child(bulk("hs-to-config", "Telepad → config", Side::Telepad))
        .child(bulk("hs-to-telepad", "Config → Telepad", Side::Config))
        .child(
            p.button("hs-sync", icons::SYNC, "Sync")
                .tooltip(
                    "Both sides get every host; for hosts that differ you pick a side with → or ←",
                )
                .on_click(p.send(hs(HsMsg::Sync))),
        )
        .child(
            p.act("hs-add-tp", Act::Add, icons::PLUS, "Add to Telepad…")
                .on_click(p.send(hs(HsMsg::Add(Side::Telepad)))),
        )
        .child(
            p.act("hs-add-cfg", Act::Add, icons::PLUS, "Add to config…")
                .on_click(p.send(hs(HsMsg::Add(Side::Config)))),
        )
}

/// What can be done with the selected hosts.
fn selection(p: &P<'_>) -> Div {
    let chosen: Vec<String> = p.d.host_sync.selected.iter().cloned().collect();
    let delete = |id: &'static str, text, side| {
        p.act(id, Act::Danger, icons::TRASH, text)
            .on_click(p.send(hs(HsMsg::Delete {
                side,
                aliases: chosen.clone(),
            })))
    };
    wrap()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{} selected:", chosen.len())),
        )
        .child(
            p.button("sel-config", icons::ARROW_RIGHT, "copy to config")
                .on_click(p.send(hs(HsMsg::ToConfig(chosen.clone())))),
        )
        .child(
            p.button("sel-telepad", icons::ARROW_LEFT, "copy to Telepad")
                .on_click(p.send(hs(HsMsg::ToTelepad(chosen.clone())))),
        )
        .child(delete("sel-del-tp", "delete in Telepad", Side::Telepad))
        .child(delete("sel-del-cfg", "delete in config", Side::Config))
        .child(
            p.button("sel-undo", icons::UNDO, "undo")
                .on_click(p.send(hs(HsMsg::Undo(chosen.clone())))),
        )
        .child(
            p.button("sel-clear", icons::X, "clear selection")
                .on_click(p.edit(|d, _: &ClickEvent| d.host_sync.selected.clear())),
        )
}

fn footer(p: &P<'_>, s: &HostSync) -> Div {
    let n = s.pending_count();
    let state = if n == 0 {
        p.note("No pending changes")
    } else {
        div().font_weight(FontWeight::SEMIBOLD).child(format!(
            "{n} pending change(s): {} in Telepad, {} in the config",
            s.telepad.len(),
            s.config.len()
        ))
    };
    wrap()
        .pt_1()
        .border_t_1()
        .border_color(p.cx.theme().border)
        .child(state)
        .when(!s.conflicts.is_empty(), |d| {
            d.child(p.warning(format!(
                "{} host(s) differ: choose → or ←",
                s.conflicts.len()
            )))
        })
        .child(
            p.act("hs-preview", Act::Edit, icons::SAVE, "Preview and apply…")
                .tooltip("Shows the changes first; nothing is written before Apply")
                .disabled(n == 0 || s.applying)
                .on_click(p.send(hs(HsMsg::Preview))),
        )
        .child(
            p.button("hs-discard", icons::UNDO, "Discard")
                .disabled(n == 0)
                .on_click(p.send(hs(HsMsg::Discard))),
        )
        .when(s.applying, |d| d.child(Spinner::new()))
}

/// A Telepad host with this alias (also a new alias) is about to change.
fn telepad_changes(s: &HostSync, alias: &str) -> bool {
    s.telepad.contains_key(alias)
        || s.telepad
            .values()
            .any(|p| matches!(p, Pending::Upsert(h) if h.alias == alias))
}

fn pending(s: &HostSync, alias: &str) -> bool {
    s.config.contains_key(alias) || telepad_changes(s, alias)
}

fn shown<'a>(p: &P<'a>, s: &'a HostSync) -> Vec<&'a Row> {
    let d = &p.d.host_sync;
    let filter = d.filter.trim().to_lowercase();
    let hit = |t: &str| t.to_lowercase().contains(&filter);
    s.rows
        .iter()
        .filter(|r| !d.only_differences || r.state != RowState::Same || pending(s, &r.alias))
        .filter(|r| {
            filter.is_empty()
                || hit(&r.alias)
                || [&r.db, &r.cfg]
                    .into_iter()
                    .flatten()
                    .any(|h| hit(&target(h)) || hit(&h.note))
        })
        .collect()
}

fn select_all(p: &P<'_>, rows: &[&Row]) -> Checkbox {
    let chosen = &p.d.host_sync.selected;
    let all = !rows.is_empty() && rows.iter().all(|r| chosen.contains(&r.alias));
    let names: Vec<String> = rows.iter().map(|r| r.alias.to_string()).collect();
    Checkbox::new("hs-all")
        .label(format!("Select all {} shown", rows.len()))
        .checked(all)
        .on_click(p.edit(move |d, on: &bool| {
            for a in &names {
                if *on {
                    d.host_sync.selected.insert(a.clone());
                } else {
                    d.host_sync.selected.remove(a);
                }
            }
        }))
}

fn state_text(s: RowState) -> &'static str {
    match s {
        RowState::Same => "Same",
        RowState::Different => "Different",
        RowState::OnlyTelepad => "Only in Telepad",
        RowState::OnlyConfig => "Only in the config",
    }
}

fn table(p: &P<'_>, s: &HostSync, rows: Vec<&Row>) -> Table {
    let side = |h: &Option<HostEntry>| {
        h.as_ref()
            .map_or(String::new(), |h| format!("{} {}", h.alias, target(h)))
    };
    let cells = rows
        .iter()
        .map(|r| {
            vec![
                String::new(),
                side(&r.db),
                state_text(r.state).to_string(),
                side(&r.cfg),
                r.diff.join(", "),
            ]
        })
        .collect();
    let shared: BTreeSet<String> = s
        .file
        .as_ref()
        .map(|f| f.shared_aliases().into_iter().collect())
        .unwrap_or_default();
    let rows: Rc<Vec<Row>> = Rc::new(rows.into_iter().cloned().collect());
    let menu = rows.clone();
    Table::new(
        p,
        "host-sync",
        "Host Management",
        vec![
            Col::action("", 34.),
            Col::new("Telepad").beside(130.).grow(),
            Col::new("State").width(150.),
            Col::new("Config").beside(130.).grow(),
            Col::new("Differences"),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(30.)
    .cell(move |row, col, p| {
        let r = rows.get(row)?;
        let s = p.m.host_sync.as_ref()?;
        Some(match col {
            0 => {
                let alias = r.alias.clone();
                Checkbox::new(("hs-row", row))
                    .checked(p.d.host_sync.selected.contains(&r.alias))
                    .on_click(p.edit(move |d, on: &bool| {
                        if *on {
                            d.host_sync.selected.insert(alias.clone());
                        } else {
                            d.host_sync.selected.remove(&alias);
                        }
                    }))
                    .into_any_element()
            }
            1 => side_cell(p, s, r, row, Side::Telepad, false),
            2 => state_cell(p, s, r, row, shared.contains(&r.alias)),
            3 => side_cell(p, s, r, row, Side::Config, r.cfg_read_only),
            _ => p.warning(r.diff.join(", ")).truncate().into_any_element(),
        })
    })
    .menu(move |row, _, p| {
        let Some(r) = menu.get(row) else {
            return Vec::new();
        };
        let alias = r.alias.clone();
        let on = p.d.host_sync.selected.contains(&alias);
        vec![Item::edit(p, "Selected", on, move |d| {
            if on {
                d.host_sync.selected.remove(&alias);
            } else {
                d.host_sync.selected.insert(alias.clone());
            }
        })]
    })
}

/// The middle cell: same / different, copy either way, undo.
fn state_cell(p: &P<'_>, s: &HostSync, r: &Row, row: usize, shared: bool) -> AnyElement {
    let c = pal(p.cx);
    let (glyph, color): (_, Hsla) = match r.state {
        RowState::Same => (icons::EQUALS, c.success.into()),
        RowState::Different => (icons::NOT_EQUALS, c.warning.into()),
        RowState::OnlyTelepad => (icons::DATABASE, p.weak()),
        RowState::OnlyConfig => (icons::DESKTOP, p.weak()),
    };
    let color = if s.conflicts.contains(&r.alias) {
        c.danger.into()
    } else {
        color
    };
    let differs = r.state != RowState::Same;
    let alias = || vec![r.alias.clone()];
    let copy = |id: &'static str, glyph, tip: &'static str, on: bool, msg: HsMsg| {
        let b = tool((id, row), glyph, tip);
        if on {
            b.on_click(p.send(hs(msg))).into_any_element()
        } else {
            b.opacity(0.3).into_any_element()
        }
    };
    let tip = state_text(r.state);
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            icon(glyph)
                .id(("state", row))
                .text_color(color)
                .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx)),
        )
        .child(copy(
            "to-config",
            icons::ARROW_RIGHT,
            "Copy Telepad's host to the config",
            r.db.is_some() && differs && !r.cfg_read_only && !shared,
            HsMsg::ToConfig(alias()),
        ))
        .child(copy(
            "to-telepad",
            icons::ARROW_LEFT,
            "Copy the config's host to Telepad",
            r.cfg.is_some() && differs,
            HsMsg::ToTelepad(alias()),
        ))
        .when(pending(s, &r.alias), |d| {
            d.child(copy(
                "undo",
                icons::UNDO,
                "Undo the pending changes of this host",
                true,
                HsMsg::Undo(alias()),
            ))
        })
        .into_any_element()
}

fn side_cell(
    p: &P<'_>,
    s: &HostSync,
    r: &Row,
    row: usize,
    side: Side,
    read_only: bool,
) -> AnyElement {
    let c = pal(p.cx);
    let (host, changes, deleted, key) = match side {
        Side::Telepad => (
            &r.db,
            telepad_changes(s, &r.alias),
            matches!(s.telepad.get(&r.alias), Some(Pending::Delete)),
            "tp",
        ),
        Side::Config => (
            &r.cfg,
            s.config.contains_key(&r.alias),
            matches!(s.config.get(&r.alias), Some(Pending::Delete)),
            "cfg",
        ),
    };
    let Some(h) = host else {
        return if deleted {
            p.danger(format!("{} deleted", r.alias))
                .line_through()
                .into_any_element()
        } else {
            p.note("—").into_any_element()
        };
    };
    let note = SharedString::from(h.note.clone());
    let line = div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(h.alias.to_string())
                .when(changes, |d| d.text_color(c.info)),
        )
        .child(
            p.mono(target(h))
                .id((key, row))
                .min_w_0()
                .truncate()
                .text_color(p.weak())
                .when(!note.is_empty(), |d| {
                    d.tooltip(move |w, cx| Tooltip::new(note.clone()).build(w, cx))
                }),
        );
    if read_only {
        return line
            .child(
                p.note("shared Host line")
                    .id("shared")
                    .text_size(px(12.))
                    .tooltip(|w, cx| {
                        Tooltip::new(
                            "Defined together with other names; change it in the file by hand",
                        )
                        .build(w, cx)
                    }),
            )
            .into_any_element();
    }
    let edit = hs(HsMsg::Edit {
        side,
        alias: h.alias.to_string(),
    });
    let delete = hs(HsMsg::Delete {
        side,
        aliases: vec![h.alias.to_string()],
    });
    line.child(
        tool(ElementId::from((key, row * 2)), icons::EDIT, "Edit")
            .text_color(c.warning)
            .on_click(p.send(edit)),
    )
    .child(
        tool(
            ElementId::from((key, row * 2 + 1)),
            icons::TRASH,
            format!("Delete in {}", side.title()),
        )
        .text_color(c.danger)
        .on_click(p.send(delete)),
    )
    .when(changes, |d| {
        d.child(p.color(c.info, "pending").text_size(px(12.)))
    })
    .into_any_element()
}

/// The host form and the apply preview.
pub fn dialogs(p: &P<'_>) -> [Option<Dialog>; 2] {
    let s = p.m.host_sync.as_ref();
    [
        s.and(p.d.host_sync.form.as_ref()).map(|f| form(p, f)),
        s.and_then(|s| preview(p, s)),
    ]
}

fn on_form(d: &mut Drafts, f: impl FnOnce(&mut HostForm)) {
    if let Some(form) = &mut d.host_sync.form {
        f(form);
    }
}

fn form(p: &P<'_>, f: &HostForm) -> Dialog {
    let side = f.side.unwrap_or(Side::Telepad);
    let title = match (&f.original, side) {
        (None, Side::Telepad) => "Add host to Telepad".to_string(),
        (None, Side::Config) => "Add host to the config".to_string(),
        (Some(a), s) => format!("Edit {a} in {}", s.title()),
    };
    let row = |name: &'static str, e: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(120.)).flex_none().child(name))
            .child(div().flex_1().child(e))
    };
    let field = |name: &'static str, value: &str, set: fn(&mut HostForm, String)| {
        row(
            name,
            p.field(name, value, move |d, t| on_form(d, |f| set(f, t)))
                .into_any_element(),
        )
    };
    let check = |name: &'static str, on: bool, set: fn(&mut HostForm, bool)| {
        row(
            "",
            Checkbox::new(name)
                .label(name)
                .checked(on)
                .on_click(p.edit(move |d, on: &bool| on_form(d, |f| set(f, *on))))
                .into_any_element(),
        )
    };
    Dialog::new(
        p,
        "host-sync-form",
        icons::EDIT,
        title,
        hs(HsMsg::FormCancel),
    )
    .width(500.)
    .child(field("Alias (Host)", &f.alias, |f, t| f.alias = t))
    .child(field("HostName", &f.hostname, |f, t| f.hostname = t))
    .child(field("User", &f.user, |f, t| f.user = t))
    .child(field("Port", &f.port, |f, t| f.port = t))
    .child(field("IdentityFile", &f.identity_file, |f, t| {
        f.identity_file = t;
    }))
    .child(field("Description", &f.note, |f, t| f.note = t))
    .child(field("Group", &f.group, |f, t| f.group = t))
    .child(field("Cluster", &f.cluster, |f, t| f.cluster = t))
    .child(row(
        "Other options",
        p.field("hs-options", &f.options, |d, t| {
            on_form(d, |f| f.options = t);
        })
        .placeholder("one per line, e.g. ProxyJump bastion")
        .rows(3)
        .into_any_element(),
    ))
    .child(check("Not monitored", f.unmonitored, |f, on| {
        f.unmonitored = on;
    }))
    .child(check("RDP only (Windows, no SSH)", f.rdp, |f, on| {
        f.rdp = on;
    }))
    .children(f.error.as_ref().map(|e| p.danger(e.clone())))
    .child(
        p.note("Saved as a pending change; nothing is written before Apply")
            .text_size(px(12.)),
    )
    .child(
        wrap()
            .child(
                p.act("ok", Act::Edit, icons::CHECK, "OK")
                    .on_click(p.send(hs(HsMsg::FormSave))),
            )
            .child(
                p.button("cancel", icons::X, "Cancel")
                    .on_click(p.send(hs(HsMsg::FormCancel))),
            ),
    )
}

fn preview(p: &P<'_>, s: &HostSync) -> Option<Dialog> {
    let v = s.preview.as_ref()?;
    let c = pal(p.cx);
    let bold = |g, t: String| label(g, t).font_weight(FontWeight::SEMIBOLD);
    let list = div()
        .id("preview")
        .max_h(px(480.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .child(bold(icons::DATABASE, "Telepad".into()))
        .when(v.telepad.is_empty(), |d| d.child(p.note("no change")))
        .children(v.telepad.iter().map(|l| p.mono(l.clone())))
        .child(bold(icons::DESKTOP, s.path.clone()).pt_2());
    let list = if v.config_text.is_none() {
        list.child(p.note("no change"))
    } else {
        list.child(
            p.note("A timestamped .bak copy is saved next to the file first.")
                .text_size(px(12.)),
        )
        .children(v.diff.iter().map(|(sign, l)| {
            let line = p.mono(format!("{sign} {l}")).whitespace_nowrap();
            match sign {
                '+' => line.text_color(c.success),
                '-' => line.text_color(c.danger).line_through(),
                _ => line.text_color(p.weak()),
            }
        }))
    };
    Some(
        Dialog::new(
            p,
            "host-sync-preview",
            icons::SAVE,
            "Apply these changes?",
            hs(HsMsg::PreviewClose),
        )
        .width(780.)
        .child(list)
        .child(
            wrap()
                .child(
                    p.act("apply", Act::Edit, icons::CHECK, "Apply")
                        .disabled(s.applying)
                        .on_click(p.send(hs(HsMsg::Apply))),
                )
                .child(
                    p.button("back", icons::ARROW_LEFT, "Back")
                        .on_click(p.send(hs(HsMsg::PreviewClose))),
                ),
        ),
    )
}
