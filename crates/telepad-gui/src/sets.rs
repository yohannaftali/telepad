//! Groups and Clusters pages (#144, #145): the list (add, edit, reorder,
//! delete; a fixed entry for hosts without one) and "Hosts - [name]".

use std::rc::Rc;

use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::sets::{SetPageId, StMsg, list, shown_name, stats};
use telepad_app::{Msg, drop_index, matches_query};
use telepad_core::config::SetKind;

use crate::hosts;
use crate::icons::{self, icon};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::{Ink, pal};
use crate::ui::{Act, Dialog, P, tool, wrap};

fn glyph(kind: SetKind) -> &'static str {
    match kind {
        SetKind::Group => icons::FOLDERS,
        SetKind::Cluster => icons::CIRCLES_THREE,
    }
}

fn st(m: StMsg) -> Msg {
    Msg::Sets(m)
}

/// The Groups or Clusters page.
pub fn page(p: &P<'_>, kind: SetKind) -> AnyElement {
    let (m, d) = (p.m, p.d);
    let query = d.sets.filter.get(&kind).cloned().unwrap_or_default();
    let word = kind.as_str();
    let sets = list(m, kind);
    let shown: Vec<usize> = (0..sets.len())
        .filter(|&i| {
            matches_query(&sets[i].name, &query) || matches_query(&sets[i].description, &query)
        })
        .collect();
    let key = format!("sets:{word}");
    let state = d.tables.get(&key).cloned().unwrap_or_default();
    // Moving follows the saved order: only while the list is not searched,
    // filtered or sorted.
    let can_move = query.is_empty() && state.sort.is_none() && !state.filtered();
    let bar = wrap()
        .child(
            div().w(px(220.)).child(
                p.field(("set-filter", kind as usize), &query, move |d, text| {
                    *d.sets.filter.entry(kind).or_default() = text;
                })
                .placeholder(format!("Search {word}s")),
            ),
        )
        .child(
            p.act("set-add", Act::Add, icons::PLUS, &format!("Add {word}…"))
                .on_click(p.send(st(StMsg::Add(kind)))),
        )
        .child(
            p.note(match kind {
                SetKind::Group => "A host is in at most one group; groups are optional.",
                SetKind::Cluster => "A host is in at most one cluster, separate from its group.",
            })
            .text_size(px(12.)),
        );
    let hint = (!can_move && sets.len() > 1).then(|| {
        p.note(format!(
            "Clear the search, filter boxes and sort to drag {word}s into a new order."
        ))
        .text_size(px(12.))
    });
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(bar)
        .children(hint)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(sets_table(p, kind, key, shown, &query, can_move)),
        )
        .into_any_element()
}

/// One row: a set, or the fixed entry of hosts without one.
struct Entry {
    name: String,
    /// Its place in the saved list; `None` = the fixed entry.
    at: Option<usize>,
    down: usize,
    flagged: usize,
}

fn sets_table(
    p: &P<'_>,
    kind: SetKind,
    key: String,
    shown: Vec<usize>,
    query: &str,
    can_move: bool,
) -> Table {
    let sets = list(p.m, kind);
    let total = sets.len();
    let mut cells = Vec::new();
    let mut rows = Vec::new();
    let fixed = matches_query(kind.none_name(), query).then_some(None);
    for at in shown.into_iter().map(Some).chain(fixed) {
        let (name, about) = at.map_or(("", ""), |i| (&sets[i].name, &sets[i].description));
        let s = stats(&p.m.hosts, kind, name);
        cells.push(vec![
            shown_name(kind, name).to_string(),
            about.to_string(),
            s.hosts.to_string(),
            s.down.to_string(),
            s.flagged.to_string(),
            String::new(),
        ]);
        rows.push(Entry {
            name: name.to_string(),
            at,
            down: s.down,
            flagged: s.flagged,
        });
    }
    let rows = Rc::new(rows);
    let (menu, open, moved) = (rows.clone(), rows.clone(), rows.clone());
    let table = Table::new(
        p,
        key,
        format!("{}s", kind.title()),
        vec![
            Col::new(kind.title()).beside(48.).keep(),
            Col::new("Description").grow(),
            Col::new("Hosts"),
            Col::new("Down"),
            Col::new("Flags"),
            Col::action("", 220.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(32.)
    .cell(move |row, col, p| {
        let e = rows.get(row)?;
        let c = pal(p.cx);
        let count = |n: usize, color: Ink| {
            if n > 0 {
                p.color(color, n.to_string())
            } else {
                p.note("0")
            }
            .into_any_element()
        };
        Some(match col {
            0 => div()
                .flex()
                .items_center()
                .gap_1p5()
                .font_weight(FontWeight::SEMIBOLD)
                .when(can_move && e.at.is_some(), |d| {
                    d.child(icon(icons::GRIP).text_color(p.weak()))
                })
                .child(icon(glyph(kind)))
                .child(shown_name(kind, &e.name).to_string())
                .when(e.at.is_none(), |d| d.italic())
                .into_any_element(),
            3 => count(e.down, c.danger),
            4 => count(e.flagged, c.warning),
            5 => actions(p, kind, e, row, total, can_move),
            _ => return None,
        })
    })
    .menu(move |row, _, p| {
        let Some(e) = menu.get(row) else {
            return Vec::new();
        };
        let c = pal(p.cx);
        let name = || e.name.clone();
        let mut v = vec![Item::new(
            p,
            icons::DESKTOP,
            format!("Open Hosts - {}", shown_name(kind, &e.name)),
            st(StMsg::OpenHosts { kind, name: name() }),
        )];
        if e.at.is_some() {
            let edit = st(StMsg::Edit { kind, name: name() });
            let delete = st(StMsg::Delete { kind, name: name() });
            v.push(Item::new(p, icons::EDIT, "Edit…", edit).color(c.warning));
            v.push(Item::new(p, icons::TRASH, "Delete…", delete).color(c.danger));
        }
        v
    })
    .on_click(move |row, _, _| {
        let name = open.get(row)?.name.clone();
        Some(st(StMsg::OpenHosts { kind, name }))
    });
    if !can_move {
        return table;
    }
    table.reorder(move |from, onto, below| {
        let (from, onto) = (moved[from].at?, moved[onto].at?);
        Some(st(StMsg::MoveTo {
            kind,
            name: moved.iter().find(|e| e.at == Some(from))?.name.clone(),
            to: drop_index(from, onto, below),
        }))
    })
}

fn actions(
    p: &P<'_>,
    kind: SetKind,
    e: &Entry,
    row: usize,
    total: usize,
    can_move: bool,
) -> AnyElement {
    let Some(at) = e.at else {
        return p
            .note("fixed")
            .id(("fixed", row))
            .text_size(px(12.))
            .tooltip(|w, cx| {
                Tooltip::new("Hosts without one; cannot be renamed or deleted").build(w, cx)
            })
            .into_any_element();
    };
    let by = |by: i32, glyph, tip: &'static str, on: bool| {
        let msg = st(StMsg::Move {
            kind,
            name: e.name.clone(),
            by: by as _,
        });
        let b = tool((tip, row), glyph, tip);
        if on {
            b.on_click(p.send(msg)).into_any_element()
        } else {
            b.opacity(0.35).into_any_element()
        }
    };
    let name = || e.name.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        // A press on a button does not open the row's hosts.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(by(-1, icons::CARET_UP, "Move up", can_move && at > 0))
        .child(by(
            1,
            icons::CARET_DOWN,
            "Move down",
            can_move && at + 1 < total,
        ))
        .child(
            p.act(("edit", row), Act::Edit, icons::EDIT, "Edit")
                .compact()
                .h(px(24.))
                .on_click(p.send(st(StMsg::Edit { kind, name: name() }))),
        )
        .child(
            p.act(("delete", row), Act::Danger, icons::TRASH, "Delete")
                .compact()
                .h(px(24.))
                .on_click(p.send(st(StMsg::Delete { kind, name: name() }))),
        )
        .into_any_element()
}

/// "Hosts - [name]": the Hosts page for one group / cluster.
pub fn hosts_page(p: &P<'_>, id: SetPageId) -> AnyElement {
    let (m, d) = (p.m, p.d);
    let Some(page) = m.set_pages.iter().find(|p| p.id == id) else {
        return div().into_any_element();
    };
    let kind = page.kind;
    let cards = d.sets.page_cards.contains(&id);
    let filter = d.sets.page_filter.get(&id).cloned().unwrap_or_default();
    let about = list(m, kind)
        .iter()
        .find(|s| s.name == page.name)
        .map(|s| s.description.clone())
        .unwrap_or_default();
    let (to_table, to_cards) = (
        p.edit(move |d, _: &ClickEvent| {
            d.sets.page_cards.remove(&id);
        }),
        p.edit(move |d, _: &ClickEvent| {
            d.sets.page_cards.insert(id);
        }),
    );
    let bar = wrap()
        .child(
            div().w(px(230.)).child(
                p.field(("page-filter", id as usize), &filter, move |d, text| {
                    *d.sets.page_filter.entry(id).or_default() = text;
                })
                .placeholder("Search host, IP, OS, container"),
            ),
        )
        .child(p.note("View"))
        .child(hosts::view_button(p, icons::OVERVIEW, "Table", !cards).on_click(to_table))
        .child(hosts::view_button(p, icons::GAUGE, "Cards", cards).on_click(to_cards))
        .child(
            p.act("add-hosts", Act::Add, icons::PLUS, "Add hosts…")
                .on_click(p.send(st(StMsg::AddHostsOpen(id)))),
        )
        .when(!about.is_empty(), |d| d.child(p.note(about).italic()));
    // A cluster page shows each host's group, a group page its cluster.
    let other = match kind {
        SetKind::Group => [SetKind::Cluster],
        SetKind::Cluster => [SetKind::Group],
    };
    let only = Some((kind, page.name.as_str()));
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(bar)
        .child(if cards {
            hosts::cards(p, &hosts::view_rows(m, &filter, d.sort, only))
        } else {
            div()
                .flex_1()
                .min_h_0()
                .child(hosts::table(p, &filter, only, &other, id))
                .into_any_element()
        })
        .into_any_element()
}

/// Add or edit a set, delete one, add hosts to one.
pub fn dialogs(p: &P<'_>) -> [Option<Dialog>; 3] {
    [form(p), delete(p), add_hosts(p)]
}

fn form(p: &P<'_>) -> Option<Dialog> {
    let form = p.d.sets.form.as_ref()?;
    let kind = form.kind?;
    let word = kind.as_str();
    let title = match &form.original {
        Some(o) => format!("Edit {word} '{o}'"),
        None => format!("Add {word}"),
    };
    let act = if form.original.is_some() {
        Act::Edit
    } else {
        Act::Add
    };
    let enter = p.sends(st(StMsg::FormSave));
    let enter2 = enter.clone();
    let row = |name: &'static str, e: AnyElement| {
        div()
            .flex()
            .items_center()
            .child(div().w(px(100.)).flex_none().child(name))
            .child(div().flex_1().child(e))
    };
    let set = |f: fn(&mut telepad_app::sets::SetForm, String)| {
        move |d: &mut telepad_app::Drafts, text: String| {
            if let Some(form) = &mut d.sets.form {
                f(form, text);
            }
        }
    };
    Some(
        Dialog::new(p, "set-form", glyph(kind), title, st(StMsg::FormCancel))
            .child(row(
                "Name",
                p.field("set-name", &form.name, set(|f, t| f.name = t))
                    .focused()
                    .on_enter(move |cx| enter(cx))
                    .into_any_element(),
            ))
            .child(row(
                "Description",
                p.field(
                    "set-about",
                    &form.description,
                    set(|f, t| f.description = t),
                )
                .placeholder("optional")
                .on_enter(move |cx| enter2(cx))
                .into_any_element(),
            ))
            .when(form.original.is_some(), |d| {
                d.child(p.note("Renaming moves its hosts along.").text_size(px(12.)))
            })
            .children(form.error.as_ref().map(|e| p.danger(e.clone())))
            .child(
                wrap()
                    .child(
                        p.act("save", act, icons::SAVE, "Save")
                            .on_click(p.send(st(StMsg::FormSave))),
                    )
                    .child(
                        p.button("cancel", icons::X, "Cancel")
                            .on_click(p.send(st(StMsg::FormCancel))),
                    ),
            ),
    )
}

fn delete(p: &P<'_>) -> Option<Dialog> {
    let (kind, name) = p.d.sets.delete.as_ref()?;
    let n = stats(&p.m.hosts, *kind, name).hosts;
    Some(
        Dialog::new(
            p,
            "set-delete",
            icons::TRASH,
            format!("Delete {} '{name}'?", kind.as_str()),
            st(StMsg::DeleteNo),
        )
        .child(format!(
            "Its {n} host(s) stay in Telepad and move to {}. No host is deleted.",
            kind.none_name()
        ))
        .child(
            wrap()
                .child(
                    p.act("delete", Act::Danger, icons::TRASH, "Delete")
                        .on_click(p.send(st(StMsg::DeleteYes))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(st(StMsg::DeleteNo))),
                ),
        ),
    )
}

fn add_hosts(p: &P<'_>) -> Option<Dialog> {
    let a = p.d.sets.add_hosts.as_ref()?;
    let page = p.m.set_pages.iter().find(|p| p.id == a.page)?;
    let kind = page.kind;
    let rows =
        p.m.hosts
            .iter()
            .filter(|h| {
                let e = &h.entry;
                !e.set(kind).eq_ignore_ascii_case(&page.name)
                    && (matches_query(&e.alias, &a.filter) || matches_query(&e.hostname, &a.filter))
            })
            .enumerate()
            .map(|(n, h)| {
                let e = &h.entry;
                let alias = e.alias.clone();
                let now = shown_name(kind, e.set(kind));
                Checkbox::new(("add-host", n))
                    .label(format!("{}  ·  {}  ({now})", e.alias, e.hostname))
                    .checked(a.chosen.contains(e.alias.as_str()))
                    .on_click(p.edit(move |d, on: &bool| {
                        if let Some(a) = &mut d.sets.add_hosts {
                            if *on {
                                a.chosen.insert(alias.to_string());
                            } else {
                                a.chosen.remove(alias.as_str());
                            }
                        }
                    }))
            });
    let n = a.chosen.len();
    Some(
        Dialog::new(
            p,
            "set-add-hosts",
            glyph(kind),
            format!("Add hosts to {}", shown_name(kind, &page.name)),
            st(StMsg::AddHostsCancel),
        )
        .width(480.)
        .child(
            p.note(format!(
                "A host can be in one {} only: checked hosts move here from their current one.",
                kind.as_str()
            ))
            .text_size(px(12.)),
        )
        .child(
            p.field("add-filter", &a.filter, |d, text| {
                if let Some(a) = &mut d.sets.add_hosts {
                    a.filter = text;
                }
            })
            .placeholder("Search host, address")
            .focused(),
        )
        .child(
            div()
                .id("add-list")
                .max_h(px(320.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .children(rows),
        )
        .child(
            wrap()
                .child(
                    p.act("add", Act::Add, icons::PLUS, &format!("Add {n}"))
                        .disabled(n == 0)
                        .on_click(p.send(st(StMsg::AddHostsRun))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(st(StMsg::AddHostsCancel))),
                ),
        ),
    )
}
