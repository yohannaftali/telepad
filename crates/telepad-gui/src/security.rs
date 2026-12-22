//! Security page (#235-#240): findings of every host, hosts, IOCs, Hunt and
//! settings; and the Security section of a host page.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::security::{HuntScope, IocFormat, Job, ScMsg, SecTab, SettingsForm, hunt_hosts};
use telepad_app::{HostState, Msg};
use telepad_core::config::{Access, SetKind};
use telepad_core::security::ioc::IocKind;
use telepad_core::security::{self as sec, Accept, Finding, Severity};

use crate::hosts::ago;
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, P, section, wrap};

fn sc(m: ScMsg) -> Msg {
    Msg::Security(m)
}

/// Text colour of a severity.
pub fn color(p: &P<'_>, s: Severity) -> Hsla {
    let c = pal(p.cx);
    match s {
        Severity::Fail => c.danger,
        Severity::Warn => c.warning,
        Severity::NeedsAccess => c.highlight,
        Severity::Info => c.info,
        Severity::Ok => c.success,
        Severity::NotApplicable => c.muted,
    }
    .into()
}

fn severity(p: &P<'_>, s: Severity) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(p, s))
        .child(s.title())
}

fn when(t: Option<i64>) -> String {
    t.filter(|&t| t > 0)
        .map(|t| format!("{} UTC", telepad_core::history::format_utc(t)))
        .unwrap_or_default()
}

pub fn page(p: &P<'_>) -> AnyElement {
    let shown = p.d.security.tab;
    let tabs = [
        (SecTab::Findings, icons::SHIELD_WARNING, "Findings"),
        (SecTab::Hosts, icons::DESKTOP, "Hosts"),
        (SecTab::Iocs, icons::WARNING, "IOCs"),
        (SecTab::Hunt, icons::SEARCH, "Hunt"),
        (SecTab::Settings, icons::GEAR, "Settings"),
    ]
    .map(|(t, glyph, name)| (glyph, name, shown == t, sc(ScMsg::Tab(t))));
    let page = div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(p.tabs(tabs));
    match shown {
        SecTab::Findings => page.children(findings_tab(p)),
        SecTab::Hosts => page.child(div().flex_1().min_h_0().child(hosts_tab(p))),
        SecTab::Iocs => page.children(iocs_tab(p)),
        SecTab::Hunt => page.children(hunt_tab(p)),
        SecTab::Settings => page.child(settings_tab(p)),
    }
    .into_any_element()
}

// ------------------------------------------------------------------ findings

/// (alias, finding, accept mark) rows the Findings tab shows.
fn rows<'a>(p: &P<'a>) -> Vec<(&'a str, &'a Finding, Option<&'a Accept>)> {
    let (m, d) = (p.m, &p.d.security);
    let s = &m.security;
    let mut v = Vec::new();
    for h in &m.hosts {
        let alias = h.entry.alias.as_str();
        if d.host.as_deref().is_some_and(|x| x != alias) {
            continue;
        }
        let Some(hs) = s.hosts.get(alias) else {
            continue;
        };
        for f in &hs.findings {
            let acc = s.accepted(alias, f);
            let hidden =
                acc.is_some() && !d.show_accepted || f.severity <= Severity::Ok && !d.show_ok;
            if !hidden {
                v.push((alias, f, acc));
            }
        }
    }
    v
}

fn findings_tab(p: &P<'_>) -> Vec<AnyElement> {
    let (m, d) = (p.m, &p.d.security);
    let mut hosts = vec![Item::edit(p, "All hosts", d.host.is_none(), |d| {
        d.security.host = None;
    })];
    hosts.extend(m.hosts.iter().map(|h| {
        let a = h.entry.alias.to_string();
        Item::edit(p, &a.clone(), d.host.as_ref() == Some(&a), move |d| {
            d.security.host = Some(a.clone());
        })
    }));
    let bar = wrap()
        .child(p.note("Host"))
        .child(p.choice("sec-host", d.host.as_deref().unwrap_or("All hosts"), hosts))
        .child(
            Checkbox::new("accepted")
                .label("Show accepted")
                .checked(d.show_accepted)
                .on_click(p.edit(|d, on: &bool| d.security.show_accepted = *on)),
        )
        .child(
            Checkbox::new("ok")
                .label("Show OK")
                .tooltip("Also audit results that passed")
                .checked(d.show_ok)
                .on_click(p.edit(|d, on: &bool| d.security.show_ok = *on)),
        )
        .child(
            p.button("sec-refresh", icons::REFRESH, "Refresh all")
                .tooltip("Read every host now (security facts come with each read)")
                .on_click(p.send(Msg::RefreshAll)),
        )
        .children(d.host.iter().flat_map(|a| host_actions(p, a)));
    let list = rows(p);
    let selected = d.selected.as_ref().and_then(|(a, c, k)| {
        list.iter()
            .position(|(x, f, _)| x == a && f.check == *c && f.key == *k)
    });
    let cells: Vec<Vec<String>> = list
        .iter()
        .map(|(a, f, acc)| {
            let seen = m
                .security
                .host(a)
                .and_then(|h| h.seen.get(&format!("{}|{}", f.check, f.key)));
            vec![
                a.to_string(),
                f.severity.title().into(),
                f.title().into(),
                f.detail.clone(),
                seen.map(|x| ago(Some(x.0))).unwrap_or_default(),
                seen.map(|x| ago(Some(x.1))).unwrap_or_default(),
                match (acc, &f.approve) {
                    (Some(x), _) => format!("Accepted {}", x.note),
                    (None, Some(_)) => "Not approved".into(),
                    _ => String::new(),
                },
            ]
        })
        .collect();
    let of: Rc<Vec<(String, Finding)>> = Rc::new(
        list.iter()
            .map(|(a, f, _)| (a.to_string(), (*f).clone()))
            .collect(),
    );
    let empty = list.is_empty().then(|| {
        p.note(if m.security.hosts.is_empty() {
            "No security facts yet: they come with each host's next read."
        } else {
            "Nothing to show with these filters."
        })
        .into_any_element()
    });
    let (sev, menu, core) = (of.clone(), of.clone(), p.core.clone());
    let table = Table::new(
        p,
        "sec-findings",
        "Security findings",
        vec![
            Col::new("Host"),
            Col::new("Severity"),
            Col::new("Check"),
            Col::new("Detail").grow(),
            Col::new("First seen"),
            Col::new("Last seen"),
            Col::new("Status"),
        ],
        cells,
    )
    .paged(p)
    .selected(move |r, _| Some(r) == selected)
    .cell(move |row, col, p| {
        (col == 1).then(|| severity(p, sev[row].1.severity).into_any_element())
    })
    .menu(move |row, _, p| {
        let Some((alias, f)) = menu.get(row) else {
            return Vec::new();
        };
        let mut v = Vec::new();
        if let Some(item) = &f.approve {
            v.push(Item::new(
                p,
                icons::CHECK,
                "Approve",
                sc(ScMsg::Approve {
                    alias: alias.clone(),
                    item: item.clone(),
                }),
            ));
        }
        v.push(Item::new(
            p,
            icons::DESKTOP,
            "Open host",
            Msg::SelectAlias(alias.clone()),
        ));
        v
    })
    .on_row(move |e, _, cx| {
        let Some((alias, f)) = of.get(e.row) else {
            return;
        };
        let (alias, check, key) = (alias.clone(), f.check.clone(), f.key.clone());
        core.update(cx, |c, cx| {
            if e.count == 2 {
                c.send(Msg::SelectAlias(alias), cx);
            } else {
                c.state.drafts.security.selected = Some((alias, check, key));
                cx.notify();
            }
        });
    });
    let mut v = vec![bar.into_any_element()];
    if let Some(e) = &m.security.rules_error {
        v.push(
            p.warning(format!("Application rules: {e}"))
                .into_any_element(),
        );
    }
    v.extend(empty);
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    // Details of the selected finding, under the table.
    if let Some(r) = selected {
        let (alias, f, acc) = list[r];
        v.push(finding(p, alias, f, acc));
    }
    v
}

fn finding(p: &P<'_>, alias: &str, f: &Finding, acc: Option<&Accept>) -> AnyElement {
    let owner = alias.to_string();
    let mut act = wrap();
    if let Some(a) = acc {
        let who = match a.who.as_str() {
            "" => String::new(),
            w => format!(" by {w}"),
        };
        let at = match a.at {
            0 => String::new(),
            t => format!(" on {}", when(Some(t))),
        };
        act = act
            .child(p.note(format!("Accepted{who}{at}: {}", a.note)))
            .child(
                p.act("unaccept", Act::Danger, icons::X, "Remove accept mark")
                    .on_click(p.send(sc(ScMsg::Unaccept {
                        alias: owner.clone(),
                        check: f.check.clone(),
                        key: f.key.clone(),
                    }))),
            );
    } else if let Some(item) = &f.approve {
        act = act.child(
            p.act("approve", Act::Add, icons::CHECK, "Approve")
                .tooltip("Add it to this host's approved state: it stops showing")
                .on_click(p.send(sc(ScMsg::Approve {
                    alias: owner.clone(),
                    item: item.clone(),
                }))),
        );
    } else if f.key == "baseline" {
        act = act.child(
            p.act("approve-all", Act::Add, icons::CHECK, "Approve all")
                .tooltip("Make everything this host shows now its approved state")
                .on_click(p.send(sc(ScMsg::ApproveAll(owner.clone())))),
        );
    } else {
        let note = &p.d.security.note;
        act = act
            .child(
                div().w(px(330.)).child(
                    p.field("accept-note", note, |d, t| d.security.note = t)
                        .placeholder("Why it is acceptable (shown with the mark)"),
                ),
            )
            .child(
                p.act("accept", Act::Edit, icons::CHECK, "Accept")
                    .tooltip(
                        "Known and accepted: it stops flagging but stays listed under Show \
                         accepted",
                    )
                    .disabled(note.trim().is_empty())
                    .on_click(p.send(sc(ScMsg::Accept {
                        alias: owner.clone(),
                        check: f.check.clone(),
                        key: f.key.clone(),
                        note: note.clone(),
                    }))),
            );
    }
    act = act.child(
        p.button("finding-host", icons::DESKTOP, "Open host")
            .on_click(p.send(Msg::SelectAlias(owner))),
    );
    if f.check == "read_access" || f.check == "helper" {
        act = act.children(helper_buttons(p, alias));
    }
    div()
        .id("finding")
        .flex_none()
        .h(px(190.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1()
        .pt_1()
        .border_t_1()
        .border_color(p.cx.theme().border)
        .child(
            wrap()
                .child(severity(p, f.severity))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(f.title()))
                .child(p.note(format!("on {alias}"))),
        )
        .child(f.detail.clone())
        .children(sec::check_info(&f.check).map(|i| p.note(i.advice).italic()))
        .children(
            f.evidence
                .iter()
                .map(|e| p.mono(e.clone()).text_size(px(12.))),
        )
        .child(act)
        .into_any_element()
}

fn helper_msg(alias: &str, install: bool) -> Msg {
    sc(ScMsg::Helper {
        alias: alias.into(),
        install,
    })
}

fn is_ssh(p: &P<'_>, alias: &str) -> bool {
    p.m.hosts
        .iter()
        .any(|h| h.entry.alias == alias && h.entry.access == Access::Ssh)
}

const HELPER_TIP: &str = "Opens a terminal on the host that shows a read-only helper and one \
                          sudo rule, and installs them after you press Enter (sudo asks for the \
                          password)";

fn helper_buttons(p: &P<'_>, alias: &str) -> [AnyElement; 2] {
    let ssh = is_ssh(p, alias);
    [
        p.act(
            "helper-add",
            Act::Caution,
            icons::LOCK_OPEN,
            "Set up security read access…",
        )
        .tooltip(HELPER_TIP)
        .disabled(!ssh)
        .on_click(p.send(helper_msg(alias, true)))
        .into_any_element(),
        p.button("helper-remove", icons::LOCK, "Remove security read access…")
            .disabled(!ssh)
            .on_click(p.send(helper_msg(alias, false)))
            .into_any_element(),
    ]
}

/// The daily jobs one can run now: job, name, tip.
const JOBS: [(Job, &str, &str); 2] = [
    (
        Job::Integrity,
        "Check integrity",
        "Package checksums of programs and libraries (rpm -Va / debsums); daily by itself",
    ),
    (
        Job::AppScan,
        "Scan applications",
        "Web roots, public folders and application rules; daily by itself",
    ),
];

/// Buttons for one host: approve all, run the daily jobs now.
fn host_actions(p: &P<'_>, alias: &str) -> Vec<AnyElement> {
    let hs = p.m.security.host(alias);
    let mut v = vec![
        p.act("host-approve", Act::Add, icons::CHECK, "Approve all")
            .tooltip("Startup entries, SSH keys, destinations and web root scripts as they are now")
            .on_click(p.send(sc(ScMsg::ApproveAll(alias.into()))))
            .into_any_element(),
    ];
    for (job, text, tip) in JOBS {
        let running = hs.is_some_and(|h| h.running.contains(&job));
        v.push(
            p.button(text, icons::SEARCH, text)
                .tooltip(tip)
                .disabled(running)
                .on_click(p.send(sc(ScMsg::RunJob {
                    alias: alias.into(),
                    job,
                })))
                .into_any_element(),
        );
        if running {
            v.push(Spinner::new().into_any_element());
        }
    }
    v
}

// ------------------------------------------------------------------ hosts

fn read_as(h: &HostState) -> String {
    let Some(r) = h.report.as_ref().or(h.known.as_ref()) else {
        return String::new();
    };
    let meta = r
        .sec_slow
        .as_ref()
        .map(|s| &s.meta)
        .or(r.sec_live.as_ref().map(|l| &l.meta));
    let Some(m) = meta else {
        return "not read yet".into();
    };
    match (m.helper.as_str(), m.via.as_str()) {
        ("root", _) => "root (login)".into(),
        (_, "helper") | ("usable", _) => "root (helper)".into(),
        ("norule", _) => "login user (helper without sudo rule)".into(),
        _ if m.user.is_empty() => "login user".into(),
        _ => format!("login user ({})", m.user),
    }
}

fn hosts_tab(p: &P<'_>) -> Table {
    let s = &p.m.security;
    let list: Vec<&HostState> =
        p.m.hosts
            .iter()
            .filter(|h| h.entry.access == Access::Ssh && !h.entry.unmonitored)
            .collect();
    let cells = list
        .iter()
        .map(|h| {
            let a = &h.entry.alias;
            let (sm, hs) = (s.summary(a), s.host(a));
            vec![
                a.to_string(),
                sm.worst.title().to_string(),
                sm.fail.to_string(),
                sm.warn.to_string(),
                sm.needs_access.to_string(),
                sm.accepted.to_string(),
                read_as(h),
                when(hs.and_then(|x| Some(x.integrity.as_ref()?.1))),
                when(hs.and_then(|x| Some(x.appscan.as_ref()?.1))),
                String::new(),
            ]
        })
        .collect();
    let worst: Vec<Severity> = list
        .iter()
        .map(|h| s.summary(&h.entry.alias).worst)
        .collect();
    let names: Rc<Vec<String>> = Rc::new(list.iter().map(|h| h.entry.alias.to_string()).collect());
    let (menu, open) = (names.clone(), names.clone());
    Table::new(
        p,
        "sec-hosts",
        "Security by host",
        vec![
            Col::new("Host"),
            Col::new("Worst"),
            Col::new("Fail"),
            Col::new("Warn"),
            Col::new("Needs access"),
            Col::new("Accepted"),
            Col::new("Reads as"),
            Col::new("Integrity"),
            Col::new("Applications"),
            Col::action("", 36.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .cell(move |row, col, p| match col {
        1 => Some(severity(p, worst[row]).into_any_element()),
        9 => {
            let alias = names.get(row)?.clone();
            Some(
                p.menu_button(("menu", row), "Actions", move |p| host_items(p, &alias))
                    .into_any_element(),
            )
        }
        _ => None,
    })
    .menu(move |row, _, p| menu.get(row).map(|a| host_items(p, a)).unwrap_or_default())
    .on_double(move |row, _, _| Some(sc(ScMsg::OpenHost(open.get(row)?.clone()))))
}

fn host_items(p: &P<'_>, alias: &str) -> Vec<Item> {
    let c = pal(p.cx);
    let hs = p.m.security.host(alias);
    let ssh = is_ssh(p, alias);
    let mut v = vec![
        Item::new(
            p,
            icons::SHIELD_WARNING,
            "Show findings",
            sc(ScMsg::OpenHost(alias.into())),
        ),
        Item::Sep,
        Item::new(
            p,
            icons::CHECK,
            "Approve all",
            sc(ScMsg::ApproveAll(alias.into())),
        )
        .color(c.success),
    ];
    v.extend(JOBS.map(|(job, text, _)| {
        let msg = sc(ScMsg::RunJob {
            alias: alias.into(),
            job,
        });
        Item::new(p, icons::SEARCH, text, msg)
            .enabled(!hs.is_some_and(|h| h.running.contains(&job)))
    }));
    v.extend([
        Item::Sep,
        Item::new(
            p,
            icons::LOCK_OPEN,
            "Set up security read access…",
            helper_msg(alias, true),
        )
        .color(c.warning)
        .enabled(ssh),
        Item::new(
            p,
            icons::LOCK,
            "Remove security read access…",
            helper_msg(alias, false),
        )
        .enabled(ssh),
    ]);
    v
}

// ------------------------------------------------------------------ IOCs

fn iocs_tab(p: &P<'_>) -> Vec<AnyElement> {
    let s = &p.d.security;
    let kinds = IocKind::ALL
        .into_iter()
        .map(|k| {
            Item::edit(p, k.title(), s.ioc_kind == k, move |d| {
                d.security.ioc_kind = k;
            })
        })
        .collect();
    let list = &p.m.security.iocs;
    let add = wrap()
        .child(p.choice("ioc-kind", s.ioc_kind.title(), kinds))
        .child(
            div().w(px(250.)).child(
                p.field("ioc-value", &s.ioc_value, |d, t| d.security.ioc_value = t)
                    .placeholder("Value"),
            ),
        )
        .child(
            div().w(px(190.)).child(
                p.field("ioc-note", &s.ioc_note, |d, t| d.security.ioc_note = t)
                    .placeholder("Note"),
            ),
        )
        .child(
            div().w(px(170.)).child(
                p.field("ioc-expires", &s.ioc_expires, |d, t| {
                    d.security.ioc_expires = t;
                })
                .placeholder("Expires YYYY-MM-DD"),
            ),
        )
        .child(
            p.act("ioc-add", Act::Add, icons::PLUS, "Add")
                .disabled(s.ioc_value.trim().is_empty())
                .on_click(p.send(sc(ScMsg::IocAdd))),
        );
    let n = s.ioc_selected.len();
    let files = wrap()
        .child(
            p.button("ioc-import", icons::IMPORT, "Import…")
                .tooltip("CSV (kind, value, note, expires), plain text or STIX 2.1 JSON")
                .on_click(p.send(sc(ScMsg::IocImport))),
        )
        .children(
            [
                (IocFormat::Csv, "Export CSV"),
                (IocFormat::Text, "Export text"),
                (IocFormat::Stix, "Export STIX"),
            ]
            .map(|(f, text)| {
                p.button(text, icons::EXPORT, text)
                    .disabled(list.is_empty())
                    .on_click(p.send(sc(ScMsg::IocExport(f))))
            }),
        )
        .child(
            p.act(
                "ioc-delete",
                Act::Danger,
                icons::TRASH,
                &format!("Delete {n} selected"),
            )
            .disabled(n == 0)
            .on_click(p.send(sc(ScMsg::IocDelete(
                s.ioc_selected.iter().copied().collect(),
            )))),
        );
    let ids: Vec<i64> = list.iter().map(|i| i.id).collect();
    let table = Table::new(
        p,
        "sec-iocs",
        "IOCs",
        vec![
            Col::action("", 34.),
            Col::new("Kind"),
            Col::new("Value").mono(),
            Col::new("Note"),
            Col::new("Source"),
            Col::new("Added"),
            Col::new("Expires"),
        ],
        list.iter()
            .map(|i| {
                vec![
                    String::new(),
                    i.kind.title().into(),
                    i.value.clone(),
                    i.note.clone(),
                    i.source.clone(),
                    when(Some(i.added)),
                    when(i.expires),
                ]
            })
            .collect(),
    )
    .paged(p)
    .cell(move |row, col, p| {
        let id = *ids.get(row)?;
        (col == 0).then(|| {
            Checkbox::new(("ioc", row))
                .checked(p.d.security.ioc_selected.contains(&id))
                .on_click(p.edit(move |d, on: &bool| {
                    if *on {
                        d.security.ioc_selected.insert(id);
                    } else {
                        d.security.ioc_selected.remove(&id);
                    }
                }))
                .into_any_element()
        })
    });
    let mut v = vec![
        p.note(
            "Indicators of compromise: addresses, networks, domains, file paths and names, \
             SHA-256 hashes, process names and text. Connections, processes, startup entries and \
             containers are compared with them every round; Hunt searches the hosts for them.",
        )
        .into_any_element(),
        add.into_any_element(),
    ];
    v.extend(
        s.ioc_error
            .as_ref()
            .map(|e| p.danger(e.clone()).into_any_element()),
    );
    v.push(files.into_any_element());
    v.extend(
        s.import_note
            .as_ref()
            .map(|n| p.note(n.clone()).into_any_element()),
    );
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    v
}

// ------------------------------------------------------------------ hunt

fn hunt_tab(p: &P<'_>) -> Vec<AnyElement> {
    let (m, s) = (p.m, &p.d.security);
    let searchable = sec::ioc::hunt_data(&m.security.iocs, m.security.clock).len();
    let running = m.security.hunt.as_ref().is_some_and(|h| !h.finished());
    let title = |scope: &HuntScope| match scope {
        HuntScope::All => "All SSH hosts".to_string(),
        HuntScope::Group(g) => format!("Group {g}"),
        HuntScope::Cluster(c) => format!("Cluster {c}"),
        HuntScope::Selected => "Chosen hosts".to_string(),
    };
    let sets = |kind| m.sets.get(&kind).into_iter().flatten();
    let mut scopes = vec![HuntScope::All];
    scopes.extend(sets(SetKind::Group).map(|g| HuntScope::Group(g.name.clone())));
    scopes.extend(sets(SetKind::Cluster).map(|c| HuntScope::Cluster(c.name.clone())));
    scopes.push(HuntScope::Selected);
    let items = scopes
        .into_iter()
        .map(|scope| {
            Item::edit(p, &title(&scope), s.hunt_scope == scope, move |d| {
                d.security.hunt_scope = scope.clone();
            })
        })
        .collect();
    let hosts = hunt_hosts(m, s);
    let bar = wrap()
        .child("Hosts")
        .child(p.choice("hunt-scope", &title(&s.hunt_scope), items))
        .child(
            p.act(
                "hunt",
                Act::Edit,
                icons::SEARCH,
                &format!("Hunt on {} hosts", hosts.len()),
            )
            .disabled(running || searchable == 0 || hosts.is_empty())
            .on_click(p.send(sc(ScMsg::HuntStart(hosts)))),
        )
        .when(running, |d| {
            d.child(
                p.act("hunt-stop", Act::Danger, icons::STOP, "Cancel")
                    .on_click(p.send(sc(ScMsg::HuntCancel))),
            )
        });
    let mut v = vec![
        p.note(format!(
            "Searches the hosts for the {searchable} IOCs of the list (networks are matched \
             against connections only): files, processes, connections, crontabs, units and logs. \
             Read-only; values are passed as data, never run."
        ))
        .into_any_element(),
        bar.into_any_element(),
    ];
    if s.hunt_scope == HuntScope::Selected {
        let boxes = m
            .hosts
            .iter()
            .filter(|h| h.entry.access == Access::Ssh)
            .enumerate()
            .map(|(n, h)| {
                let a = h.entry.alias.to_string();
                Checkbox::new(("hunt-host", n))
                    .label(a.clone())
                    .checked(s.hunt_hosts.contains(&a))
                    .on_click(p.edit(move |d, on: &bool| {
                        if *on {
                            d.security.hunt_hosts.insert(a.to_string());
                        } else {
                            d.security.hunt_hosts.remove(a.as_str());
                        }
                    }))
            });
        v.push(wrap().children(boxes).into_any_element());
    }
    let Some(h) = &m.security.hunt else {
        return v;
    };
    let failed = match h.failed.len() {
        0 => String::new(),
        n => format!(", {n} failed"),
    };
    v.push(
        div()
            .child(format!(
                "{} of {} hosts searched{failed}{}, {} hits",
                h.done.len(),
                h.hosts.len(),
                if h.cancelled { ", cancelled" } else { "" },
                h.hits.len()
            ))
            .into_any_element(),
    );
    v.extend(h.failed.iter().map(|(a, e)| {
        p.note(format!("{a}: {e}"))
            .text_size(px(12.))
            .into_any_element()
    }));
    let cells: Vec<Vec<String>> = h
        .hits
        .iter()
        .map(|(a, x)| {
            vec![
                a.clone(),
                x.kind.clone(),
                x.value.clone(),
                x.place.clone(),
                x.evidence.clone(),
            ]
        })
        .collect();
    let names: Vec<String> = cells.iter().map(|c| c[0].clone()).collect();
    let table = Table::new(
        p,
        "sec-hunt",
        "Hunt results",
        vec![
            Col::new("Host"),
            Col::new("Kind"),
            Col::new("IOC").mono(),
            Col::new("Where"),
            Col::new("Evidence").mono(),
        ],
        cells,
    )
    .paged(p)
    .on_double(move |row, _, _| Some(sc(ScMsg::OpenHost(names.get(row)?.clone()))));
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    v
}

// ------------------------------------------------------------------ settings

fn settings_tab(p: &P<'_>) -> AnyElement {
    let saved = Rc::new(SettingsForm::of(&p.m.security.settings));
    let form = p.d.security.form.as_ref().unwrap_or(&saved);
    // A field of the form; the draft starts as the saved settings.
    let field = |id: &'static str, value: &str, set: fn(&mut SettingsForm, String)| {
        let saved = saved.clone();
        p.field(id, value, move |d, text| {
            let f = d.security.form.get_or_insert_with(|| (*saved).clone());
            set(f, text);
        })
    };
    let short = |name: &'static str, id, value: &str, set| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(name)
            .child(div().w(px(76.)).child(field(id, value, set)))
    };
    let save = {
        let (core, saved) = (p.core.clone(), saved.clone());
        p.act("sec-save", Act::Edit, icons::CHECK, "Save")
            .on_click(move |_, _, cx| {
                core.update(cx, |c, cx| {
                    let d = &mut c.state.drafts.security;
                    d.form.get_or_insert_with(|| (*saved).clone());
                    c.send(sc(ScMsg::SettingsSave), cx);
                });
            })
    };
    div()
        .id("sec-settings")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .child(section(
            p,
            icons::PLUGS,
            "Sensitive services (one \"port name\" per line)",
        ))
        .child(
            div()
                .w(px(370.))
                .child(field("ports", &form.ports, |f, t| f.ports = t).rows(6)),
        )
        .child(section(p, icons::SLIDERS, "Thresholds"))
        .child(
            wrap()
                .child(short(
                    "Mail queue Warn",
                    "mailq-warn",
                    &form.mailq_warn,
                    |f, t| f.mailq_warn = t,
                ))
                .child(short("Fail", "mailq-fail", &form.mailq_fail, |f, t| {
                    f.mailq_fail = t;
                }))
                .child(short(
                    "Audit result stale after (h)",
                    "audit",
                    &form.audit_hours,
                    |f, t| f.audit_hours = t,
                )),
        )
        .child(
            wrap()
                .child(short("Busy CPU %", "cpu", &form.cpu_pct, |f, t| {
                    f.cpu_pct = t;
                }))
                .child(short(
                    "for rounds",
                    "cpu-rounds",
                    &form.cpu_rounds,
                    |f, t| f.cpu_rounds = t,
                )),
        )
        .child(
            wrap()
                .child(short(
                    "Spray: one account from addresses",
                    "spray-from",
                    &form.spray_addresses,
                    |f, t| f.spray_addresses = t,
                ))
                .child(short(
                    "one address on accounts",
                    "spray-on",
                    &form.spray_accounts,
                    |f, t| f.spray_accounts = t,
                )),
        )
        .child(
            wrap()
                .child(short(
                    "Success after failures",
                    "success",
                    &form.success_after,
                    |f, t| f.success_after = t,
                ))
                .child(short(
                    "Burst: logins",
                    "burst",
                    &form.burst_logins,
                    |f, t| f.burst_logins = t,
                ))
                .child(short(
                    "within seconds",
                    "burst-secs",
                    &form.burst_secs,
                    |f, t| f.burst_secs = t,
                )),
        )
        .child(section(
            p,
            icons::LOCK_OPEN,
            "Programs whose passwordless sudo rule is risky",
        ))
        .child(field("risky", &form.risky, |f, t| f.risky = t).rows(3))
        .children(
            p.d.security
                .form_error
                .as_ref()
                .map(|e| label(icons::WARNING, e.clone()).text_color(pal(p.cx).danger)),
        )
        .child(
            wrap().child(save).child(
                p.button("sec-defaults", icons::UNDO, "Defaults")
                    .tooltip("Fill the form with the defaults (Save still needed)")
                    .on_click(p.send(sc(ScMsg::SettingsDefaults))),
            ),
        )
        .child(section(p, icons::SHIELD, "Application rules"))
        .child(p.note(
            "Known-unsafe settings checked by the daily application scan where the application \
             is found. Add your own in security_rules.toml next to telepad.db (same format as \
             the shipped rules; see the user manual) and reopen this page.",
        ))
        .children(
            p.m.security
                .rules_error
                .as_ref()
                .map(|e| p.warning(e.clone())),
        )
        .children(p.m.security.rules.iter().map(|r| {
            wrap()
                .child(p.mono(r.id.clone()))
                .child(r.title.clone())
                .child(
                    p.note(format!("{} · {} · {}", r.profile, r.severity, r.source))
                        .text_size(px(12.)),
                )
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ host page

/// The Security section of a host page (#235).
pub fn host_section(p: &P<'_>, h: &HostState) -> Vec<AnyElement> {
    let m = &p.m.security;
    let alias = h.entry.alias.as_str();
    let sm = m.summary(alias);
    let mut v = vec![
        wrap()
            .child(severity(p, sm.worst))
            .child(format!(
                "{} fail · {} warn · {} need read access · {} accepted",
                sm.fail, sm.warn, sm.needs_access, sm.accepted
            ))
            .child(
                p.button("sec-open", icons::SHIELD, "Open on the Security page")
                    .on_click(p.send(sc(ScMsg::OpenHost(alias.into())))),
            )
            .into_any_element(),
    ];
    let Some(hs) = m.host(alias) else {
        v.push(
            p.note("Security facts come with the next read.")
                .into_any_element(),
        );
        return v;
    };
    v.extend(
        hs.findings
            .iter()
            .filter(|f| f.severity > Severity::Ok && m.accepted(alias, f).is_none())
            .take(8)
            .map(|f| {
                wrap()
                    .child(severity(p, f.severity))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(f.title()))
                    .child(f.detail.clone())
                    .into_any_element()
            }),
    );
    let apps = h
        .shown()
        .and_then(|r| r.sec_slow.as_ref())
        .map(|s| s.apps.clone())
        .unwrap_or_default();
    let opts = m.opts(alias);
    let mut profiles: Vec<String> = apps.iter().map(|a| a.profile.clone()).collect();
    profiles.extend(["webroot", "services", "cron"].map(String::from));
    profiles.sort();
    profiles.dedup();
    let boxes = profiles.into_iter().enumerate().map(|(n, profile)| {
        let version = apps
            .iter()
            .find(|a| a.profile == profile && !a.version.is_empty())
            .map(|a| format!(" {}", a.version))
            .unwrap_or_default();
        let (core, alias) = (p.core.clone(), alias.to_string());
        Checkbox::new(("profile", n))
            .label(format!("{profile}{version}"))
            .checked(!opts.profiles_off.contains(&profile))
            .on_click(move |on, _, cx| {
                let msg = sc(ScMsg::SetProfile {
                    alias: alias.clone(),
                    profile: profile.clone(),
                    on: *on,
                });
                core.update(cx, |c, cx| c.send(msg, cx));
            })
    });
    let (core, owner) = (p.core.clone(), alias.to_string());
    v.push(
        wrap()
            .child(
                Checkbox::new("mail-sender")
                    .label("Sends mail")
                    .tooltip("Outbound mail (ports 25 / 465 / 587) is expected from this host")
                    .checked(opts.mail_sender)
                    .on_click(move |on, _, cx| {
                        let msg = sc(ScMsg::SetMailSender {
                            alias: owner.clone(),
                            on: *on,
                        });
                        core.update(cx, |c, cx| c.send(msg, cx));
                    }),
            )
            .child(p.note("Profiles"))
            .children(boxes)
            .into_any_element(),
    );
    v
}
