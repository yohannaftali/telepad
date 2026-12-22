//! Portainers (#171, #173, #176): the registered servers, "Portainer -
//! [name]" with its environments and stacks, the Stack page (containers,
//! editor) and its Variables page. Every change is confirmed first.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::portainer::{
    EditorDraft, EditorId, Origin, PtForm, PtMsg, PtPageId, PtRow, PtStatus, StackEditor, StackTab,
    editor_dirty, suggestions, var_changes,
};
use telepad_app::workspace::{Win, WsMsg};
use telepad_app::{Drafts, Msg};
use telepad_core::config::HostEntry;
use telepad_core::portainer::{
    Action, ContainerOp, Environment, ReadError, Stack, env_host, env_url, stack_locked, stack_url,
};

use crate::hosts::ago;
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::text_editor::{self, Kind as Text};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, P, tool, wrap};

fn pt(m: PtMsg) -> Msg {
    Msg::Portainer(m)
}

fn bold(glyph: &'static str, text: impl Into<SharedString>) -> Div {
    label(glyph, text).font_weight(FontWeight::SEMIBOLD)
}

fn unix_time(t: Option<i64>) -> String {
    t.map(telepad_core::history::format_utc).unwrap_or_default()
}

/// The colour of a stack's or container's state.
fn state(p: &P<'_>, s: &str) -> Div {
    let c = pal(p.cx);
    match s {
        "active" | "running" | "up" => p.color(c.success, s.to_string()),
        "deploying" | "paused" | "restarting" => p.color(c.warning, s.to_string()),
        "error" | "down" => p.danger(s.to_string()),
        "" => p.note("—"),
        s => p.note(s.to_string()),
    }
}

/// The buttons of a row: a click on them is not a click on the row.
fn row_buttons() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

// ---------------------------------------------------------------- Portainers

fn status(p: &P<'_>, r: &PtRow, row: usize) -> AnyElement {
    if r.reading {
        return wrap()
            .child(Spinner::new())
            .child(p.note("reading…"))
            .into_any_element();
    }
    let text = r.status.text();
    match &r.status {
        PtStatus::Ok => p.color(pal(p.cx).success, text).into_any_element(),
        PtStatus::Unknown => p.note(text).into_any_element(),
        PtStatus::Error(e) => {
            let tip = SharedString::from(e.to_string());
            p.danger(text)
                .id(("pt-status", row))
                .truncate()
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .into_any_element()
        }
    }
}

/// The Portainers page.
pub fn page(p: &P<'_>) -> AnyElement {
    let rows = &p.m.portainers;
    let bar = wrap()
        .child(
            p.act("pt-add", Act::Add, icons::PLUS, "Add Portainer…")
                .on_click(p.send(pt(PtMsg::Add))),
        )
        .child(
            p.button("pt-all", icons::REFRESH, "Read all")
                .tooltip("Read every Portainer again")
                .on_click(p.send(pt(PtMsg::RefreshAll))),
        )
        .child(
            p.note(
                "Through an SSH tunnel to the host that runs Portainer, with your token (kept in \
                 the OS password store); changes only after you confirm them.",
            )
            .text_size(px(12.)),
        );
    let empty = rows.is_empty().then(|| {
        p.note(
            "No Portainer yet. Add one: pick the host it runs on and paste an API access token \
             (Portainer: My account ▸ Access tokens).",
        )
    });
    let cells = rows
        .iter()
        .map(|r| {
            let data = r.data.as_ref();
            let count = |n: Option<usize>| n.map(|n| n.to_string()).unwrap_or_default();
            let scheme = if r.p.https { "https" } else { "http" };
            vec![
                r.p.name.clone(),
                r.p.alias.clone(),
                format!("{} ({scheme})", r.p.port),
                data.map(|s| s.version.clone()).unwrap_or_default(),
                count(data.map(|s| s.environments.len())),
                count(data.map(|s| s.stacks.len())),
                r.status.text(),
                ago(r.checked),
                String::new(),
            ]
        })
        .collect();
    let table = Table::new(
        p,
        "portainers",
        "Portainers",
        vec![
            Col::new("Name").beside(24.).keep(),
            Col::new("Host"),
            Col::new("Port"),
            Col::new("Version"),
            Col::new("Environments"),
            Col::new("Stacks"),
            Col::new("Status"),
            Col::new("Last checked"),
            Col::action("", 210.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(32.)
    .cell(|row, col, p| {
        let r = p.m.portainers.get(row)?;
        let name = || r.p.name.clone();
        Some(match col {
            0 => bold(icons::PORTAINER, name()).into_any_element(),
            6 => status(p, r, row),
            8 => row_buttons()
                .child(
                    tool(("pt-read", row), icons::REFRESH, "Read again")
                        .on_click(p.send(pt(PtMsg::Refresh(name())))),
                )
                .child(
                    p.act(("pt-edit", row), Act::Edit, icons::EDIT, "Edit")
                        .compact()
                        .h(px(24.))
                        .on_click(p.send(pt(PtMsg::Edit(name())))),
                )
                .child(
                    p.act(("pt-delete", row), Act::Danger, icons::TRASH, "Delete")
                        .compact()
                        .h(px(24.))
                        .on_click(p.send(pt(PtMsg::Delete(name())))),
                )
                .into_any_element(),
            _ => return None,
        })
    })
    .menu(|row, _, p| {
        let Some(r) = p.m.portainers.get(row) else {
            return Vec::new();
        };
        let c = pal(p.cx);
        let name = || r.p.name.clone();
        let mut v = vec![Item::new(
            p,
            icons::PORTAINER,
            format!("Open Portainer - {}", r.p.name),
            pt(PtMsg::Open(name())),
        )];
        if let Some(url) = web_url(p, r) {
            v.push(Item::new(
                p,
                icons::BROWSERS,
                "Open in Portainer",
                Msg::OpenUrl(url),
            ));
        }
        v.push(Item::new(
            p,
            icons::REFRESH,
            "Refresh",
            pt(PtMsg::Refresh(name())),
        ));
        v.push(Item::new(p, icons::EDIT, "Edit…", pt(PtMsg::Edit(name()))).color(c.warning));
        v.push(Item::new(p, icons::TRASH, "Delete…", pt(PtMsg::Delete(name()))).color(c.danger));
        v
    })
    .on_click(|row, _, p| Some(pt(PtMsg::Open(p.m.portainers.get(row)?.p.name.clone()))));
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(bar)
        .children(empty)
        .child(div().flex_1().min_h_0().child(table))
        .into_any_element()
}

/// Portainer's own web page, through the host it runs on.
fn web_url(p: &P<'_>, r: &PtRow) -> Option<String> {
    let h = p.m.hosts.iter().find(|h| h.entry.alias == r.p.alias)?;
    Some(r.p.web_url(&h.entry))
}

// ---------------------------------------------------------- Portainer - [name]

/// "Portainer - [name]": environments and the stacks of one of them.
pub fn server_page(p: &P<'_>, id: PtPageId) -> AnyElement {
    let Some(page) = p.m.pt_pages.iter().find(|x| x.id == id) else {
        return div().into_any_element();
    };
    let Some(row) = p.m.pt(&page.name) else {
        return div().into_any_element();
    };
    let base = web_url(p, row);
    let name = || row.p.name.clone();
    let scheme = if row.p.https { "https" } else { "http" };
    let mut bar = wrap();
    bar = if row.reading {
        bar.child(Spinner::new())
    } else {
        bar.child(
            p.button("pt-refresh", icons::REFRESH, "Refresh")
                .tooltip("Read environments and stacks again")
                .on_click(p.send(pt(PtMsg::Refresh(name())))),
        )
    };
    bar = bar
        .children(base.clone().map(|url| {
            p.button("pt-web", icons::BROWSERS, "Open in Portainer")
                .tooltip(url.clone())
                .on_click(p.send(Msg::OpenUrl(url)))
        }))
        .child(p.note(format!(
            "on {} port {} ({scheme}){} · last read {}",
            row.p.alias,
            row.p.port,
            row.data
                .as_ref()
                .map_or(String::new(), |s| format!(" · Portainer {}", s.version)),
            ago(row.checked)
        )));
    let mut v = div().size_full().flex().flex_col().gap_2().child(bar);
    if let PtStatus::Error(e) = &row.status {
        v = v.child(
            wrap()
                .child(p.danger(e.to_string()))
                .when(matches!(e, ReadError::CertChanged { .. }), |d| {
                    d.child(
                        p.act(
                            "pt-cert",
                            Act::Caution,
                            icons::LOCK,
                            "Accept new certificate",
                        )
                        .tooltip("Trust the certificate Portainer shows now and read again")
                        .on_click(p.send(pt(PtMsg::AcceptCert(name())))),
                    )
                })
                .when(matches!(e, ReadError::NoToken | ReadError::Rejected), |d| {
                    d.child(
                        p.act("pt-token", Act::Edit, icons::EDIT, "Edit…")
                            .on_click(p.send(pt(PtMsg::Edit(name())))),
                    )
                }),
        );
        if row.data.is_some() {
            v = v.child(p.note("Showing the last good read.").text_size(px(12.)));
        }
    }
    let Some(snap) = &row.data else {
        return v
            .when(row.reading, |d| d.child(p.note("Reading…")))
            .into_any_element();
    };
    let hosts: Vec<HostEntry> = p.m.hosts.iter().map(|h| h.entry.clone()).collect();
    let envs = &snap.environments;
    let chosen = page
        .env
        .filter(|e| envs.iter().any(|x| x.id == *e))
        .or_else(|| envs.first().map(|e| e.id));
    let env = envs.iter().find(|e| Some(e.id) == chosen);
    let env_host_alias =
        |e: &Environment| env_host(e, &row.p.alias, &hosts).map(|h| h.alias.clone());
    let stacks: Vec<Stack> = snap
        .stacks
        .iter()
        .filter(|s| Some(s.env) == chosen)
        .cloned()
        .collect();
    let title = match env {
        Some(e) => format!("Stacks in {} ({})", e.name, stacks.len()),
        None => "Stacks".into(),
    };
    let counts: Vec<(usize, String)> = envs
        .iter()
        .map(|e| {
            let n = snap.stacks.iter().filter(|s| s.env == e.id).count();
            (n, env_host_alias(e).unwrap_or_default())
        })
        .collect();
    let runs_on = env.and_then(env_host_alias);
    v.child(bold(icons::NETWORK, "Environments"))
        .child(div().h(relative(0.3)).min_h(px(120.)).child(environments(
            p,
            row,
            envs,
            counts,
            chosen,
            id,
            base.clone(),
        )))
        .child(
            wrap().child(bold(icons::STACK, title)).children(
                page.busy
                    .as_ref()
                    .map(|b| wrap().child(Spinner::new()).child(p.note(b.to_string()))),
            ),
        )
        .child(div().flex_1().min_h_0().child(stacks_table(
            p,
            StacksOf {
                portainer: name(),
                env: env.cloned(),
                runs_on,
                base,
                busy: page.busy.is_some(),
                page: id,
                chosen: page.stack,
            },
            stacks,
        )))
        .into_any_element()
}

fn environments(
    p: &P<'_>,
    row: &PtRow,
    envs: &[Environment],
    more: Vec<(usize, String)>,
    chosen: Option<i64>,
    page: PtPageId,
    base: Option<String>,
) -> Table {
    let cells = envs
        .iter()
        .zip(&more)
        .map(|(e, (stacks, host))| {
            vec![
                e.name.clone(),
                e.kind_name().to_string(),
                e.url.clone(),
                match e.up {
                    Some(true) => "up".into(),
                    Some(false) => "down".into(),
                    None => String::new(),
                },
                stacks.to_string(),
                match (e.running, e.total) {
                    (Some(r), Some(t)) => format!("{r} / {t}"),
                    (r, _) => r.map(|r| r.to_string()).unwrap_or_default(),
                },
                host.clone(),
                String::new(),
            ]
        })
        .collect();
    let at = envs.iter().position(|e| Some(e.id) == chosen);
    let envs: Rc<Vec<Environment>> = Rc::new(envs.to_vec());
    let pick = envs.clone();
    Table::new(
        p,
        format!("pt-env:{page}"),
        format!("{} environments", row.p.name),
        vec![
            Col::new("Environment").keep(),
            Col::new("Type"),
            Col::new("URL"),
            Col::new("Status"),
            Col::new("Stacks"),
            Col::new("Containers"),
            Col::new("Telepad host"),
            Col::action("", 36.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .selected(move |r, _| Some(r) == at)
    .cell(move |r, col, p| {
        let e = envs.get(r)?;
        Some(match col {
            0 => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(e.name.clone())
                .into_any_element(),
            3 => state(
                p,
                match e.up {
                    Some(true) => "up",
                    Some(false) => "down",
                    None => "",
                },
            )
            .into_any_element(),
            6 => {
                let alias = &more.get(r)?.1;
                if alias.is_empty() {
                    p.note("—").into_any_element()
                } else {
                    row_buttons()
                        .child(
                            p.link(("pt-env-host", r), alias.clone())
                                .on_click(p.send(Msg::SelectAlias(alias.clone()))),
                        )
                        .into_any_element()
                }
            }
            7 => {
                let url = env_url(base.as_ref()?, e);
                tool(
                    ("pt-env-web", r),
                    icons::BROWSERS,
                    "Open this environment in Portainer",
                )
                .on_click(p.send(Msg::OpenUrl(url)))
                .into_any_element()
            }
            _ => return None,
        })
    })
    .on_click(move |r, _, _| {
        Some(pt(PtMsg::SelectEnv {
            page,
            env: Some(pick.get(r)?.id),
        }))
    })
}

/// Where the stacks of the table are, and what is going on there.
struct StacksOf {
    portainer: String,
    env: Option<Environment>,
    /// The Telepad host of the environment.
    runs_on: Option<String>,
    base: Option<String>,
    busy: bool,
    page: PtPageId,
    chosen: Option<i64>,
}

fn open_stack(portainer: &str, stack: i64, tab: StackTab) -> Msg {
    pt(PtMsg::OpenStack {
        portainer: portainer.to_string(),
        stack,
        tab,
    })
}

/// Start or Stop, as the stack is: message, word, colour, icon.
fn power(s: &Stack, origin: Origin, on: &str) -> (Msg, &'static str, Act, &'static str) {
    let (id, env) = (s.id, s.env);
    let (act, word, color, glyph) = if s.active == Some(false) {
        (
            Action::StackStart { id, env },
            "Start",
            Act::Add,
            icons::PLAY,
        )
    } else {
        (
            Action::StackStop { id, env },
            "Stop",
            Act::Caution,
            icons::STOP,
        )
    };
    let msg = pt(PtMsg::Ask {
        origin,
        act,
        title: format!("{word} stack {} on {on}", s.name),
        type_name: String::new(),
    });
    (msg, word, color, glyph)
}

/// Asks to delete a stack; its name has to be typed.
fn delete_stack(s: &Stack, origin: Origin, on: &str) -> Msg {
    pt(PtMsg::Ask {
        origin,
        act: Action::StackDelete {
            id: s.id,
            env: s.env,
        },
        title: format!("Delete stack {} on {on}", s.name),
        type_name: s.name.clone(),
    })
}

fn stacks_table(p: &P<'_>, of: StacksOf, stacks: Vec<Stack>) -> Table {
    let cells = stacks
        .iter()
        .map(|s| {
            vec![
                s.name.clone(),
                s.kind_name().to_string(),
                s.state().to_string(),
                unix_time(s.created),
                unix_time(s.updated),
                s.created_by.clone(),
                String::new(),
            ]
        })
        .collect();
    let at = stacks.iter().position(|s| Some(s.id) == of.chosen);
    let (of, stacks) = (Rc::new(of), Rc::new(stacks));
    let (menu_of, menu_stacks) = (of.clone(), stacks.clone());
    let (row_of, row_stacks, core) = (of.clone(), stacks.clone(), p.core.clone());
    Table::new(
        p,
        format!("pt-stacks:{}", of.page),
        format!("{} stacks", of.portainer),
        vec![
            Col::new("Stack").keep(),
            Col::new("Type"),
            Col::new("Status"),
            Col::new("Created (UTC)"),
            Col::new("Updated (UTC)"),
            Col::new("Created by"),
            Col::action("", 290.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(32.)
    .selected(move |r, _| Some(r) == at)
    .cell(move |r, col, p| {
        let s = stacks.get(r)?;
        Some(match col {
            0 => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(s.name.clone())
                .into_any_element(),
            2 => state(p, s.state()).into_any_element(),
            6 => stack_buttons(p, &of, s, r),
            _ => return None,
        })
    })
    .menu(move |r, _, p| {
        let Some(s) = menu_stacks.get(r) else {
            return Vec::new();
        };
        let (of, c) = (&menu_of, pal(p.cx));
        let mut v = vec![Item::new(
            p,
            icons::STACK,
            "Open stack",
            open_stack(&of.portainer, s.id, StackTab::Containers),
        )];
        if stack_locked(s, of.env.as_ref()).is_none() && !of.busy {
            let on = of.env.as_ref().map_or("", |e| &e.name);
            let edit = open_stack(&of.portainer, s.id, StackTab::Editor);
            let delete = delete_stack(s, Origin::Page(of.page), on);
            v.push(Item::new(p, icons::EDIT, "Edit…", edit).color(c.warning));
            v.push(Item::new(p, icons::TRASH, "Delete…", delete).color(c.danger));
        }
        v
    })
    // A double-click opens the stack's page (#176); a click selects it.
    .on_row(move |e, _, cx| {
        let Some(id) = row_stacks.get(e.row).map(|s| s.id) else {
            return;
        };
        let msg = if e.count == 2 {
            open_stack(&row_of.portainer, id, StackTab::Containers)
        } else {
            pt(PtMsg::SelectStack {
                page: row_of.page,
                stack: Some(id),
            })
        };
        core.update(cx, |c, cx| c.send(msg, cx));
    })
}

fn stack_buttons(p: &P<'_>, of: &StacksOf, s: &Stack, r: usize) -> AnyElement {
    let mut b = row_buttons();
    if let Some(why) = stack_locked(s, of.env.as_ref()) {
        b = b.child(p.note(why));
    } else if s.deploying {
        b = b
            .child(Spinner::new())
            .child(p.note("Portainer is deploying it"));
    } else {
        let on = of.env.as_ref().map_or("", |e| &e.name);
        let origin = Origin::Page(of.page);
        let (msg, word, color, glyph) = power(s, origin, on);
        b = b
            .child(
                p.act(("st-edit", r), Act::Edit, icons::EDIT, "Edit")
                    .compact()
                    .h(px(24.))
                    .tooltip("The compose file and variables; Update the stack")
                    .disabled(of.busy)
                    .on_click(p.send(open_stack(&of.portainer, s.id, StackTab::Editor))),
            )
            .child(
                p.act(("st-power", r), color, glyph, word)
                    .compact()
                    .h(px(24.))
                    .disabled(of.busy)
                    .on_click(p.send(msg)),
            )
            .child(
                p.act(("st-delete", r), Act::Danger, icons::TRASH, "Delete")
                    .compact()
                    .h(px(24.))
                    .disabled(of.busy)
                    .on_click(p.send(delete_stack(s, origin, on))),
            );
    }
    // Its containers on the Telepad host's page (Docker table).
    let host = of.runs_on.as_ref().filter(|a| {
        p.m.hosts.iter().any(|h| {
            h.entry.alias == **a
                && h.shown().is_some_and(|r| {
                    r.docker
                        .containers
                        .iter()
                        .any(|c| c.stack.eq_ignore_ascii_case(&s.name))
                })
        })
    });
    b.children(of.base.as_ref().map(|base| {
        tool(
            ("st-web", r),
            icons::BROWSERS,
            "Open this stack in Portainer",
        )
        .on_click(p.send(Msg::OpenUrl(stack_url(base, s))))
    }))
    .children(host.map(|a| {
        tool(
            ("st-host", r),
            icons::DESKTOP,
            format!("The host page of {a} (its Docker table)"),
        )
        .on_click(p.send(Msg::SelectAlias(a.clone())))
    }))
    .into_any_element()
}

// -------------------------------------------------------------------- Stack

/// The Stack page: containers, or the compose file.
pub fn stack_page(p: &P<'_>, id: EditorId) -> AnyElement {
    let (Some(e), Some(d)) = (
        p.m.pt_editors.iter().find(|e| e.id == id),
        p.d.pt.editors.get(&id),
    ) else {
        return div().into_any_element();
    };
    let set = |tab| pt(PtMsg::SetTab { editor: id, tab });
    let tabs = p
        .tabs([
            (
                icons::CONTAINER,
                "Containers",
                e.tab == StackTab::Containers,
                set(StackTab::Containers),
            ),
            (
                icons::CODE,
                "Editor",
                e.tab == StackTab::Editor,
                set(StackTab::Editor),
            ),
        ])
        .when(editor_dirty(e, d), |b| b.child(p.warning("● edited")));
    let page = div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .children(stack_header(p, e))
        .child(tabs);
    match e.tab {
        StackTab::Containers => page.children(containers(p, e)),
        StackTab::Editor => page.children(editor(p, e, d)),
    }
    .into_any_element()
}

/// Where the stack runs, its state and the stack actions.
fn stack_header(p: &P<'_>, e: &StackEditor) -> [Div; 2] {
    let s = &e.stack;
    let row = p.m.pt(&e.portainer);
    let hosts: Vec<HostEntry> = p.m.hosts.iter().map(|h| h.entry.clone()).collect();
    let env = row
        .and_then(|r| r.data.as_ref())
        .and_then(|d| d.environments.iter().find(|x| x.id == e.env_id));
    let host = row
        .zip(env)
        .and_then(|(r, env)| env_host(env, &r.p.alias, &hosts).map(|h| h.alias.clone()));
    let base = row.and_then(|r| web_url(p, r));
    let busy = e.busy.is_some();
    let what = wrap()
        .child(bold(icons::STACK, e.name.clone()).text_size(px(16.)))
        .child(state(p, s.state()))
        .child(p.note(format!(
            "· {} · {} · Portainer {}",
            s.kind_name(),
            e.env_name,
            e.portainer
        )))
        .children(host.map(|a| {
            wrap().child(p.note("· on")).child(
                p.link("stack-host", a.clone())
                    .on_click(p.send(Msg::SelectAlias(a))),
            )
        }));
    let mut act = wrap();
    if let Some(why) = stack_locked(s, env) {
        act = act.child(p.note(why));
    } else if s.deploying {
        act = act
            .child(Spinner::new())
            .child(p.note("Portainer is deploying it"));
    } else {
        let origin = Origin::Stack(e.id);
        let (msg, word, color, glyph) = power(s, origin, &e.env_name);
        act = act
            .child(
                p.act("stack-power", color, glyph, word)
                    .disabled(busy)
                    .on_click(p.send(msg)),
            )
            .child(
                p.act("stack-delete", Act::Danger, icons::TRASH, "Delete…")
                    .disabled(busy)
                    .on_click(p.send(delete_stack(s, origin, &e.env_name))),
            );
    }
    act = act
        .child(
            p.button("stack-refresh", icons::REFRESH, "Refresh")
                .tooltip("Read the stack and its containers again")
                .disabled(e.loading_containers)
                .on_click(p.send(pt(PtMsg::RefreshStack(e.id)))),
        )
        .children(base.map(|b| {
            p.button("stack-web", icons::BROWSERS, "Open in Portainer")
                .on_click(p.send(Msg::OpenUrl(stack_url(&b, s))))
        }))
        .children(
            e.busy
                .as_ref()
                .map(|b| wrap().child(Spinner::new()).child(p.note(b.to_string()))),
        );
    [what, act]
}

fn containers(p: &P<'_>, e: &StackEditor) -> Vec<AnyElement> {
    let (id, stack) = (e.id, &e.stack);
    let mut v = vec![
        wrap()
            .child(bold(
                icons::CONTAINER,
                format!("Containers of {}", stack.name),
            ))
            .when(e.loading_containers, |d| d.child(Spinner::new()))
            .into_any_element(),
    ];
    let list = match &e.containers {
        Some(Ok(l)) => l,
        Some(Err(err)) => {
            v.push(p.danger(err.to_string()).into_any_element());
            return v;
        }
        None => return v,
    };
    if list.is_empty() {
        v.push(
            p.note("No containers (the stack is down, or not deployed yet).")
                .into_any_element(),
        );
    }
    // Swarm tasks are managed by their service: no container actions.
    let locked = if stack.kind == 1 {
        Some("Swarm service tasks: scale or update the service in Portainer")
    } else if stack.kind == 3 || matches!(e.env_kind, 4 | 7) {
        Some("changed in Portainer")
    } else {
        None
    };
    let cells = list
        .iter()
        .map(|c| {
            vec![
                c.name.clone(),
                c.image.clone(),
                c.state.clone(),
                c.status.clone(),
                c.ports.clone(),
                String::new(),
            ]
        })
        .collect();
    let rows: Vec<(String, String, String)> = list
        .iter()
        .map(|c| (c.id.clone(), c.name.clone(), c.state.clone()))
        .collect();
    let (busy, env) = (e.busy.is_some(), stack.env);
    let table =
        Table::new(
            p,
            format!("pt-stack-containers:{id}"),
            format!("{} containers", stack.name),
            vec![
                Col::new("Container").keep(),
                Col::new("Image"),
                Col::new("State"),
                Col::new("Status"),
                Col::new("Ports"),
                Col::action("", 330.),
            ],
            cells,
        )
        .kind(Kind::Fill)
        .row_h(32.)
        .cell(move |r, col, p| {
            let (cid, name, st) = rows.get(r)?;
            Some(match col {
                0 => div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone())
                    .into_any_element(),
                2 => state(p, st).into_any_element(),
                5 => match locked {
                    Some(why) => p.note(why).into_any_element(),
                    None => row_buttons()
                        .children(ContainerOp::for_state(st).into_iter().enumerate().map(
                            |(n, op)| {
                                let word = op.title();
                                let msg = pt(PtMsg::Ask {
                                    origin: Origin::Stack(id),
                                    act: Action::Container {
                                        env,
                                        id: cid.clone(),
                                        op,
                                    },
                                    title: format!("{word} container {name}"),
                                    type_name: String::new(),
                                });
                                let (act, glyph) = match op {
                                    ContainerOp::Remove { .. } => (Some(Act::Danger), icons::TRASH),
                                    ContainerOp::Kill => (Some(Act::Danger), icons::X),
                                    ContainerOp::Stop => (Some(Act::Caution), icons::STOP),
                                    ContainerOp::Pause => (Some(Act::Caution), icons::PAUSE),
                                    ContainerOp::Start | ContainerOp::Resume => {
                                        (Some(Act::Add), icons::PLAY)
                                    }
                                    ContainerOp::Restart => (None, icons::REFRESH),
                                };
                                let bid = ("container-op", r * 16 + n);
                                match act {
                                    Some(a) => p.act(bid, a, glyph, word),
                                    None => p.button(bid, glyph, word),
                                }
                                .compact()
                                .h(px(24.))
                                .disabled(busy)
                                .on_click(p.send(msg))
                            },
                        ))
                        .into_any_element(),
                },
                _ => return None,
            })
        });
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    v
}

/// The compose file, its options and Update the stack (#173).
fn editor(p: &P<'_>, e: &StackEditor, d: &EditorDraft) -> Vec<AnyElement> {
    let id = e.id;
    let git = e.detail.as_ref().and_then(|x| x.git.clone());
    let head = wrap()
        .child(p.note(format!(
            "Portainer {} · stack {}{}",
            e.portainer,
            e.stack_id,
            e.detail
                .as_ref()
                .map(|x| unix_time(x.updated))
                .filter(|t| !t.is_empty())
                .map_or(String::new(), |t| format!(" · updated {t}"))
        )))
        .map(|d| {
            if e.loading {
                d.child(Spinner::new())
            } else {
                d.child(
                    p.button("ed-reload", icons::REFRESH, "Reload")
                        .tooltip("Load the stack from Portainer again (drops your edits)")
                        .on_click(p.send(pt(PtMsg::EditorReload(id)))),
                )
            }
        });
    let mut v = vec![head.into_any_element()];
    if let Some(g) = &git {
        v.push(
            p.warning(format!(
                "Git-based stack ({g}): its file comes from the repository. Edit and redeploy it \
                 in Portainer; Telepad shows it read-only."
            ))
            .into_any_element(),
        );
    }
    if e.conflict {
        v.push(
            wrap()
                .child(p.danger(ReadError::Changed.to_string()))
                .child(
                    p.button("ed-reload2", icons::REFRESH, "Reload")
                        .on_click(p.send(pt(PtMsg::EditorReload(id)))),
                )
                .child(
                    p.act("ed-force", Act::Danger, icons::SAVE, "Overwrite")
                        .disabled(e.saving)
                        .on_click(p.send(pt(PtMsg::EditorUpdate {
                            editor: id,
                            force: true,
                        }))),
                )
                .into_any_element(),
        );
    }
    v.extend(
        e.error
            .as_ref()
            .map(|t| p.danger(t.to_string()).into_any_element()),
    );
    if e.detail.is_none() {
        if e.loading {
            v.push(p.note("Loading the stack…").into_any_element());
        }
        return v;
    }
    if d.review {
        v.extend(review(p, e, d));
        return v;
    }
    let editable = git.is_none() && !e.saving;
    let check = |name: &'static str, on: bool, set: fn(&mut EditorDraft, bool)| {
        Checkbox::new(name)
            .label(name)
            .checked(on)
            .disabled(!editable)
            .on_click(p.edit(move |d, on: &bool| on_draft(d, id, |x| set(x, *on))))
    };
    v.push(
        wrap()
            .child(
                p.button(
                    "ed-vars",
                    icons::ROWS,
                    &format!("Variables ({})…", d.vars.len()),
                )
                .tooltip(
                    "The stack's environment variables, on their own page: edit, import a .env \
                     file, paste",
                )
                .on_click(p.send(pt(PtMsg::OpenVars(id)))),
            )
            .child(check("Re-pull image and redeploy", d.repull, |x, on| {
                x.repull = on
            }))
            .child(
                check("Prune services", d.prune, |x, on| x.prune = on)
                    .tooltip("Remove services that are no longer in the compose file"),
            )
            .map(|b| {
                if e.saving {
                    b.child(Spinner::new()).child(p.note("Updating the stack…"))
                } else {
                    b.child(
                        p.act("ed-update", Act::Edit, icons::SAVE, "Update the stack…")
                            .disabled(!editable)
                            .on_click(p.send(pt(PtMsg::EditorReview(id)))),
                    )
                }
            })
            .into_any_element(),
    );
    v.push(
        div()
            .flex_1()
            .min_h_0()
            .child(text_editor::view(p, Text::Stack(id), editable))
            .into_any_element(),
    );
    v
}

fn on_draft(d: &mut Drafts, id: EditorId, f: impl FnOnce(&mut EditorDraft)) {
    if let Some(x) = d.pt.editors.get_mut(&id) {
        f(x);
    }
}

/// Before Update the stack: the file's diff and the variables added,
/// changed, removed (names only).
fn review(p: &P<'_>, e: &StackEditor, d: &EditorDraft) -> Vec<AnyElement> {
    let Some(x) = &e.detail else {
        return Vec::new();
    };
    let c = pal(p.cx);
    let changes = var_changes(&x.env, &d.vars);
    let diff = telepad_core::hostsync::line_diff(&x.file, &d.file);
    let lines = diff.iter().filter(|(c, _)| *c != ' ').count();
    let opts = [
        d.repull.then_some("re-pull images and redeploy"),
        d.prune.then_some("prune services"),
    ];
    let opts: Vec<&str> = opts.into_iter().flatten().collect();
    let mut v = vec![
        bold(icons::SAVE, format!("Update stack {}: review", e.name)).into_any_element(),
        div()
            .child(format!(
                "Compose file: {} · Variables: {}",
                if lines == 0 {
                    "unchanged".to_string()
                } else {
                    format!("{lines} line(s) changed")
                },
                if changes.is_empty() {
                    "unchanged".to_string()
                } else {
                    changes.join(", ")
                }
            ))
            .into_any_element(),
    ];
    if !opts.is_empty() {
        v.push(
            p.note(format!("Options: {}", opts.join(", ")))
                .into_any_element(),
        );
    }
    v.push(
        p.warning(
            "Portainer redeploys the stack (docker compose up): containers whose settings \
             changed are recreated, and a service that waits for an unhealthy one may stay \
             Created.",
        )
        .text_size(px(12.))
        .into_any_element(),
    );
    v.push(
        div()
            .id("stack-diff")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .p_2()
            .border_1()
            .border_color(p.cx.theme().border)
            .rounded(px(6.))
            .children(diff.into_iter().map(|(sign, line)| {
                let l = p.mono(format!("{sign} {line}")).whitespace_nowrap();
                match sign {
                    '+' => l.text_color(c.success),
                    '-' => l.text_color(c.danger),
                    _ => l.text_color(p.weak()),
                }
            }))
            .into_any_element(),
    );
    v.push(
        wrap()
            .child(
                p.act("ed-run", Act::Edit, icons::SAVE, "Update the stack")
                    .disabled(e.saving)
                    .on_click(p.send(pt(PtMsg::EditorUpdate {
                        editor: e.id,
                        force: false,
                    }))),
            )
            .child(
                p.button("ed-back", icons::ARROW_LEFT, "Back to editing")
                    .on_click(p.send(pt(PtMsg::EditorBack(e.id)))),
            )
            .when(e.saving, |d| d.child(Spinner::new()))
            .into_any_element(),
    );
    v
}

// ---------------------------------------------------------------- Variables

/// The Variables page of a stack: values hidden unless shown; sent with
/// Update the stack.
pub fn vars_page(p: &P<'_>, id: EditorId) -> AnyElement {
    let (Some(e), Some(d)) = (
        p.m.pt_editors.iter().find(|e| e.id == id),
        p.d.pt.editors.get(&id),
    ) else {
        return div().into_any_element();
    };
    let git = e.detail.as_ref().is_some_and(|x| x.git.is_some());
    let editable = e.detail.is_some() && !git && !e.saving;
    let bar = wrap()
        .child(bold(icons::STACK, e.name.clone()))
        .child(p.note(format!("· {} variable(s)", d.vars.len())))
        .when(editor_dirty(e, d), |b| b.child(p.warning("● edited")))
        .child(
            Checkbox::new("vars-show")
                .label("Show values")
                .checked(d.reveal)
                .on_click(p.edit(move |d, on: &bool| on_draft(d, id, |x| x.reveal = *on))),
        )
        .child(
            p.act("vars-add", Act::Add, icons::PLUS, "Add variable")
                .disabled(!editable)
                .on_click(p.edit(move |d, _: &ClickEvent| {
                    on_draft(d, id, |x| x.vars.push(Default::default()));
                })),
        )
        .child(
            p.button("vars-import", icons::IMPORT, "Import .env file…")
                .tooltip("Read NAME=value lines from a file; same names get the new value")
                .disabled(!editable)
                .on_click(p.send(pt(PtMsg::VarsFromFile(id)))),
        )
        .child(
            p.button("vars-paste", icons::COPY, "Paste…")
                .tooltip("Paste NAME=value lines (a .env file's text)")
                .disabled(!editable)
                .on_click(p.send(pt(PtMsg::VarsPasteOpen(id)))),
        )
        .child(
            p.button("vars-file", icons::CODE, "Compose file")
                .tooltip("Back to the stack editor")
                .on_click(p.send(Msg::Ws(WsMsg::Open(Win::PtStack(id))))),
        );
    let notice = match &e.notice {
        Some(Ok(t)) => Some(p.color(pal(p.cx).success, t.to_string())),
        Some(Err(t)) => Some(p.danger(t.to_string())),
        None => None,
    };
    let rows = d.vars.iter().enumerate().map(|(n, v)| {
        let field = |key: &'static str, value: &str, name: bool| {
            let f = p
                .field((key, n), value, move |d, t| {
                    on_draft(d, id, |x| {
                        if let Some(v) = x.vars.get_mut(n) {
                            if name {
                                v.name = t;
                            } else {
                                v.value = t;
                            }
                        }
                    });
                })
                .placeholder(if name { "NAME" } else { "value" })
                .mono()
                .read_only(!editable);
            if name || d.reveal { f } else { f.masked() }
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(relative(0.34)).child(field("var", &v.name, true)))
            // A field keeps how it was made: shown and hidden are two.
            .child(div().flex_1().child(field(
                if d.reveal { "value" } else { "hidden" },
                &v.value,
                false,
            )))
            .when(editable, |r| {
                r.child(
                    tool(("var-x", n), icons::X, "Remove this variable").on_click(p.edit(
                        move |d, _: &ClickEvent| {
                            on_draft(d, id, |x| {
                                if n < x.vars.len() {
                                    x.vars.remove(n);
                                }
                            });
                        },
                    )),
                )
            })
    });
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(bar)
        .when(git, |d| {
            d.child(p.warning("Git-based stack: variables are changed in Portainer."))
        })
        .children(notice)
        .child(
            p.note(
                "Changes are sent with Update the stack in the stack editor; Portainer redeploys \
                 the stack then.",
            )
            .text_size(px(12.)),
        )
        .child(
            div()
                .id("vars")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .pr_2()
                .children(rows)
                .when(d.vars.is_empty(), |b| {
                    b.child(p.note(
                        "No variables. Add one, import a .env file or paste NAME=value lines.",
                    ))
                }),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ dialogs

/// Every Portainer dialog that is asked for now.
pub fn dialogs(p: &P<'_>) -> Vec<Dialog> {
    let d = &p.d.pt;
    let mut v = Vec::new();
    v.extend(d.form.as_ref().map(|f| form(p, f)));
    v.extend(d.delete.as_ref().map(|name| {
        ask(
            p,
            "pt-delete-ask",
            format!("Delete Portainer '{name}'?"),
            PtMsg::DeleteNo,
        )
        .child(
            "Telepad forgets it and its saved token. Nothing changes in Portainer or on the host.",
        )
        .child(yes_no(
            p,
            Act::Danger,
            "Delete",
            PtMsg::DeleteYes,
            PtMsg::DeleteNo,
        ))
    }));
    v.extend(confirm(p));
    v.extend(choose(p));
    for e in &p.m.pt_editors {
        let id = e.id;
        let Some(x) = d.editors.get(&id) else {
            continue;
        };
        if x.ask_close {
            v.push(close_question(p, e));
        }
        if let Some(text) = &x.paste {
            v.push(paste(p, e, text));
        }
    }
    v
}

fn ask(p: &P<'_>, id: &'static str, title: String, no: PtMsg) -> Dialog {
    Dialog::new(p, id, icons::WARNING, title, pt(no))
}

fn yes_no(p: &P<'_>, act: Act, word: &str, yes: PtMsg, no: PtMsg) -> Div {
    let glyph = match act {
        Act::Danger => icons::TRASH,
        _ => icons::CHECK,
    };
    wrap()
        .child(p.act("yes", act, glyph, word).on_click(p.send(pt(yes))))
        .child(p.button("no", icons::X, "Cancel").on_click(p.send(pt(no))))
}

fn form(p: &P<'_>, f: &PtForm) -> Dialog {
    fn on_form(d: &mut Drafts, f: impl FnOnce(&mut PtForm)) {
        if let Some(form) = &mut d.pt.form {
            f(form);
        }
    }
    let title = match &f.original {
        Some(o) => format!("Edit Portainer '{o}'"),
        None => "Add Portainer".to_string(),
    };
    let act = if f.original.is_some() {
        Act::Edit
    } else {
        Act::Add
    };
    // Hosts that run a Portainer server first, with their port.
    let found = suggestions(p.m);
    let mut hosts: Vec<Item> = found
        .iter()
        .map(|(alias, port, https)| {
            let scheme = if *https { "https" } else { "http" };
            let (a, port, https) = (alias.clone(), *port, *https);
            Item::edit(
                p,
                &format!("{alias} · Portainer on {port} ({scheme})"),
                f.alias == *alias,
                move |d| {
                    on_form(d, |f| {
                        f.alias = a.clone();
                        f.port = port.to_string();
                        f.https = https;
                    });
                },
            )
        })
        .collect();
    if !hosts.is_empty() {
        hosts.push(Item::Sep);
    }
    hosts.extend(
        p.m.hosts
            .iter()
            .filter(|h| !found.iter().any(|(a, _, _)| *a == h.entry.alias))
            .map(|h| {
                let a = h.entry.alias.clone();
                Item::edit(p, &a.clone(), f.alias == a, move |d| {
                    on_form(d, |f| f.alias = a.clone());
                })
            }),
    );
    let row = |name: &'static str, e: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(90.)).flex_none().child(name))
            .child(div().flex_1().child(e))
    };
    let small = |t: &'static str| p.note(t).text_size(px(12.));
    let host = match f.alias.as_str() {
        "" => "pick the host Portainer runs on",
        a => a,
    };
    let test = match &f.test {
        Some(Ok(t)) => Some(p.color(pal(p.cx).success, t.to_string())),
        Some(Err(e)) => Some(p.danger(e.to_string())),
        None => None,
    };
    Dialog::new(p, "pt-form", icons::PORTAINER, title, pt(PtMsg::FormCancel))
        .width(540.)
        .child(row(
            "Name",
            p.field("pt-name", &f.name, |d, t| on_form(d, |f| f.name = t))
                .placeholder("e.g. Main")
                .focused()
                .into_any_element(),
        ))
        .child(row(
            "Host",
            wrap()
                .child(p.choice("pt-host", host, hosts))
                .into_any_element(),
        ))
        .child(row(
            "Port",
            wrap()
                .child(
                    div()
                        .w(px(90.))
                        .child(p.field("pt-port", &f.port, |d, t| on_form(d, |f| f.port = t))),
                )
                .child(
                    Checkbox::new("pt-https")
                        .label("HTTPS")
                        .checked(f.https)
                        .on_click(p.edit(|d, on: &bool| on_form(d, |f| f.https = *on))),
                )
                .child(small("on the host (reached as 127.0.0.1 there)"))
                .into_any_element(),
        ))
        .child(row(
            "API token",
            p.field("pt-token", f.token.expose(), |d, t| {
                on_form(d, |f| f.token.set(t));
            })
            .placeholder(if f.original.is_some() {
                "leave empty to keep the saved token"
            } else {
                "ptr_…"
            })
            .masked()
            .into_any_element(),
        ))
        .child(small(
            "Create the token in Portainer: My account ▸ Access tokens ▸ Add access token. It is \
         kept in the OS password store, never in telepad.db or an export.",
        ))
        .when(f.original.is_some(), |d| {
            d.child(small(
                "Changing the host, port or HTTPS forgets the pinned certificate.",
            ))
        })
        .children(f.error.as_ref().map(|e| p.danger(e.to_string())))
        .children(test)
        .child(
            wrap()
                .child(
                    p.act(
                        "save",
                        act,
                        icons::SAVE,
                        if f.saving { "Saving…" } else { "Save" },
                    )
                    .disabled(f.saving)
                    .on_click(p.send(pt(PtMsg::FormSave))),
                )
                .when(f.saving, |d| d.child(Spinner::new()))
                .map(|d| {
                    if f.testing {
                        d.child(Spinner::new())
                    } else {
                        // Kept in place while saving, so the row does not jump.
                        d.child(
                            p.button("test", icons::PLUGS, "Test")
                                .tooltip("Read the Portainer with these settings, without saving")
                                .disabled(f.saving)
                                .on_click(p.send(pt(PtMsg::FormTest))),
                        )
                    }
                })
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(pt(PtMsg::FormCancel))),
                ),
        )
}

/// The confirmation of a stack / container action (#173).
fn confirm(p: &P<'_>) -> Option<Dialog> {
    let c = p.d.pt.confirm.as_ref()?;
    let (what, danger) = match &c.act {
        Action::StackStart { .. } => (
            "Portainer deploys the stack again (docker compose up). This may take a while when \
             images are pulled.",
            false,
        ),
        Action::StackStop { .. } => (
            "Portainer takes the stack down: its containers are stopped and removed. Its files, \
             variables and named volumes stay; Start deploys it again.",
            false,
        ),
        Action::StackDelete { .. } => (
            "Portainer removes the stack: its containers and networks, and the stack's files in \
             Portainer. Telepad sends no volume option (Portainer's own default for volumes \
             applies). This cannot be undone.",
            true,
        ),
        Action::Container {
            op: ContainerOp::Kill,
            ..
        } => (
            "The container is killed at once (SIGKILL), without a clean shutdown.",
            true,
        ),
        Action::Container {
            op: ContainerOp::Remove { .. },
            ..
        } => (
            "The container is removed (stopped first if it runs). Compose recreates it on the \
             next deploy of the stack.",
            true,
        ),
        Action::Container { .. } => ("", false),
    };
    let volumes = match c.act {
        Action::Container {
            op: ContainerOp::Remove { volumes },
            ..
        } => {
            let core = p.core.clone();
            Some(
                Checkbox::new("volumes")
                    .label("Also remove its anonymous volumes")
                    .checked(volumes)
                    .on_click(move |on, _, cx| {
                        let msg = pt(PtMsg::ConfirmVolumes(*on));
                        core.update(cx, |c, cx| c.send(msg, cx));
                    }),
            )
        }
        _ => None,
    };
    let ok = c.type_name.is_empty() || c.typed.trim() == c.type_name;
    let act = if danger { Act::Danger } else { Act::Caution };
    let word = c.title.split_whitespace().next().unwrap_or("OK");
    let typed = (!c.type_name.is_empty()).then(|| {
        let run = p.sends(pt(PtMsg::ConfirmYes));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(format!(
                "Type the stack name ({}) to delete it:",
                c.type_name
            ))
            .child(
                p.field("pt-typed", &c.typed, |d, t| {
                    if let Some(c) = &mut d.pt.confirm {
                        c.typed = t;
                    }
                })
                .focused()
                .on_enter(move |cx| {
                    if ok {
                        run(cx);
                    }
                }),
            )
    });
    Some(
        ask(p, "pt-confirm", format!("{}?", c.title), PtMsg::ConfirmNo)
            .width(500.)
            .child(what)
            .child(
                p.note(format!("Portainer: {}", c.portainer))
                    .text_size(px(12.)),
            )
            .children(volumes)
            .children(typed)
            .child(
                wrap()
                    .child(
                        p.act("yes", act, icons::CHECK, word)
                            .disabled(!ok)
                            .on_click(p.send(pt(PtMsg::ConfirmYes))),
                    )
                    .child(
                        p.button("no", icons::X, "Cancel")
                            .on_click(p.send(pt(PtMsg::ConfirmNo))),
                    ),
            ),
    )
}

/// Several Portainers have the host's stack (#176): pick one.
fn choose(p: &P<'_>) -> Option<Dialog> {
    let list = p.d.pt.choose.as_ref()?;
    Some(
        Dialog::new(
            p,
            "pt-choose",
            icons::STACK,
            "Which stack?",
            pt(PtMsg::ChooseStack(None)),
        )
        .child("More than one registered Portainer has this stack for the host:")
        .children(list.iter().enumerate().map(|(n, r)| {
            let text = format!("{} · {} (stack {})", r.portainer, r.env, r.stack);
            p.button(("choose", n), icons::STACK, &text)
                .on_click(p.send(pt(PtMsg::ChooseStack(Some(r.clone())))))
        }))
        .child(
            wrap().child(
                p.button("cancel", icons::X, "Cancel")
                    .on_click(p.send(pt(PtMsg::ChooseStack(None)))),
            ),
        ),
    )
}

/// Closing a Stack page with unsaved edits asks first.
fn close_question(p: &P<'_>, e: &StackEditor) -> Dialog {
    let id = e.id;
    Dialog::with(
        p,
        "pt-ed-close",
        icons::WARNING,
        format!("Close stack {} with unsaved edits?", e.name),
        move |d| on_draft(d, id, |x| x.ask_close = false),
    )
    .child("Your changes to the compose file or the variables are not sent to Portainer.")
    .child(
        wrap()
            .child(
                p.act("discard", Act::Danger, icons::TRASH, "Discard")
                    .on_click(p.send(pt(PtMsg::EditorDiscard(id)))),
            )
            .child(p.button("keep", icons::EDIT, "Keep editing").on_click(
                p.edit(move |d, _: &ClickEvent| on_draft(d, id, |x| x.ask_close = false)),
            )),
    )
}

fn paste(p: &P<'_>, e: &StackEditor, text: &str) -> Dialog {
    let id = e.id;
    let error = match &e.notice {
        Some(Err(t)) => Some(p.danger(t.to_string())),
        _ => None,
    };
    Dialog::new(
        p,
        "pt-vars-paste",
        icons::COPY,
        format!("Paste variables into {}", e.name),
        pt(PtMsg::VarsPasteCancel(id)),
    )
    .width(580.)
    .child(
        p.note(
            "One NAME=value per line, as in a .env file (# comments, export and quotes are \
             fine). Same names get the new value.",
        )
        .text_size(px(12.)),
    )
    .child(
        p.field("vars-text", text, move |d, t| {
            on_draft(d, id, |x| x.paste = Some(t));
        })
        .placeholder("APP_ENV=dev")
        .mono()
        .rows(12)
        .focused(),
    )
    .children(error)
    .child(
        wrap()
            .child(
                p.act("add", Act::Add, icons::PLUS, "Add variables")
                    .disabled(text.trim().is_empty())
                    .on_click(p.send(pt(PtMsg::VarsPaste(id)))),
            )
            .child(
                p.button("cancel", icons::X, "Cancel")
                    .on_click(p.send(pt(PtMsg::VarsPasteCancel(id)))),
            ),
    )
}
