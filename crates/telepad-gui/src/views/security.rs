//! Security page (#235-#240): findings of every host, hosts, IOCs, Hunt and
//! settings; plus the Security section of a host page.

use eframe::egui::{self, Color32, RichText};
use telepad_app::security::{
    HuntScope, IocFormat, Job, ScMsg, SecModel, SecTab, SettingsForm, hunt_hosts,
};
use telepad_app::{Drafts, HostState, Model, Msg};
use telepad_core::config::{Access, SetKind};
use telepad_core::security::ioc::IocKind;
use telepad_core::security::{self as sec, Finding, Severity};

use crate::icons::{self, label as il};
use crate::table::{self, Col, Ev, Kind, Spec};
use crate::widgets::*;

pub const ICON: &str = icons::SHIELD;

fn send(out: &mut Vec<Msg>, m: ScMsg) {
    out.push(Msg::Security(m));
}

/// Colour of a severity: red, amber, blue-grey, green.
pub fn color(s: Severity) -> Color32 {
    match s {
        Severity::Fail => usage_color(95.0),
        Severity::Warn => usage_color(80.0),
        // Text colours (the bar fill of the same name is too light to read).
        Severity::NeedsAccess => pal().purple,
        Severity::Info => pal().blue,
        Severity::Ok => usage_color(0.0),
        Severity::NotApplicable => Color32::GRAY,
    }
}

fn when(t: Option<i64>) -> String {
    t.filter(|&t| t > 0)
        .map(|t| format!("{} UTC", telepad_core::history::format_utc(t)))
        .unwrap_or_default()
}

pub fn security_page(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    let shown = d.security.tab;
    tab_bar(ui, |ui| {
        for (t, label) in [
            (SecTab::Findings, il(icons::SHIELD_WARNING, "Findings")),
            (SecTab::Hosts, il(icons::DESKTOP, "Hosts")),
            (SecTab::Iocs, il(icons::WARNING, "IOCs")),
            (SecTab::Hunt, il(icons::SEARCH, "Hunt")),
            (SecTab::Settings, il(icons::GEAR, "Settings")),
        ] {
            if tab(ui, shown == t, label).clicked() {
                send(out, ScMsg::Tab(t));
            }
        }
    });
    match shown {
        SecTab::Findings => findings_tab(ui, m, d, out),
        SecTab::Hosts => hosts_tab(ui, m, d, out),
        SecTab::Iocs => iocs_tab(ui, m, d, out),
        SecTab::Hunt => hunt_tab(ui, m, d, out),
        SecTab::Settings => settings_tab(ui, m, d, out),
    }
}

// ------------------------------------------------------------------ findings

/// (alias, finding, accepted-by) rows the Findings tab shows.
fn rows<'a>(m: &'a Model, d: &Drafts) -> Vec<(&'a str, &'a Finding, Option<&'a sec::Accept>)> {
    let s = &m.security;
    let mut v = Vec::new();
    for h in &m.hosts {
        let alias = h.entry.alias.as_str();
        if d.security.host.as_deref().is_some_and(|x| x != alias) {
            continue;
        }
        let Some(hs) = s.hosts.get(alias) else {
            continue;
        };
        for f in &hs.findings {
            let acc = s.accepted(alias, f);
            if acc.is_some() && !d.security.show_accepted {
                continue;
            }
            if f.severity <= Severity::Ok && !d.security.show_ok {
                continue;
            }
            v.push((alias, f, acc));
        }
    }
    v
}

fn findings_tab(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Host").weak());
        let shown = d
            .security
            .host
            .clone()
            .unwrap_or_else(|| "All hosts".into());
        egui::ComboBox::from_id_salt("sec-host")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(d.security.host.is_none(), "All hosts")
                    .clicked()
                {
                    d.security.host = None;
                }
                for h in &m.hosts {
                    let a = &h.entry.alias;
                    if ui
                        .selectable_label(d.security.host.as_ref() == Some(a), a)
                        .clicked()
                    {
                        d.security.host = Some(a.clone());
                    }
                }
            });
        ui.checkbox(&mut d.security.show_accepted, "Show accepted");
        ui.checkbox(&mut d.security.show_ok, "Show OK")
            .on_hover_text("Also audit results that passed");
        ui.separator();
        if ui
            .button(il(icons::REFRESH, "Refresh all"))
            .on_hover_text("Read every host now (security facts come with each read)")
            .clicked()
        {
            out.push(Msg::RefreshAll);
        }
        if let Some(alias) = d.security.host.clone() {
            host_actions(ui, m, &alias, out);
        }
    });
    if let Some(e) = &m.security.rules_error {
        ui.colored_label(
            usage_color(80.0),
            il(icons::WARNING, &format!("Application rules: {e}")),
        );
    }
    ui.add_space(4.0);
    let list = rows(m, d);
    let sel = d.security.selected.clone();
    let selected_row = sel.as_ref().and_then(|(a, c, k)| {
        list.iter()
            .position(|(x, f, _)| x == a && f.check == *c && f.key == *k)
    });
    // Details of the selected finding, under the table.
    if let Some(r) = selected_row {
        let (alias, f, acc) = list[r];
        egui::Panel::bottom("sec-finding")
            .resizable(true)
            .default_size(190.0)
            .show(ui, |ui| finding_panel(ui, m, d, alias, f, acc, out));
    }
    egui::CentralPanel::default().show(ui, |ui| {
        let cols = [
            Col::new("Host"),
            Col::new("Severity"),
            Col::new("Check"),
            Col::new("Detail"),
            Col::new("First seen"),
            Col::new("Last seen"),
            Col::new("Status"),
        ];
        let cells: Vec<Vec<String>> = list
            .iter()
            .map(|(a, f, acc)| {
                let seen = m
                    .security
                    .host(a)
                    .and_then(|h| h.seen.get(&format!("{}|{}", f.check, f.key)));
                let first = seen.map(|x| ago(Some(x.0))).unwrap_or_default();
                let last = seen.map(|x| ago(Some(x.1))).unwrap_or_default();
                vec![
                    a.to_string(),
                    f.severity.title().into(),
                    f.title().into(),
                    f.detail.clone(),
                    first,
                    last,
                    match (acc, &f.approve) {
                        (Some(x), _) => format!("Accepted {}", x.note),
                        (None, Some(_)) => "Not approved".into(),
                        _ => String::new(),
                    },
                ]
            })
            .collect();
        let spec = Spec::new("sec-findings", "Security findings", &cols)
            .kind(Kind::Paged)
            .selected(selected_row);
        let st = table::state(d, "sec-findings");
        let o = table::show(ui, &spec, st, &cells, |ui, ev| match ev {
            Ev::Cell { row, col } => {
                let (_, f, acc) = list[row];
                match col {
                    1 => {
                        ui.colored_label(
                            color(f.severity),
                            RichText::new(f.severity.title()).strong(),
                        );
                    }
                    6 if acc.is_some() => table::weak(ui, &cells[row][6]),
                    c => table::text(ui, &cells[row][c]),
                }
            }
            Ev::Menu { row, .. } => {
                let (alias, f, _) = list[row];
                if let Some(it) = &f.approve
                    && ui.button(il(icons::CHECK, "Approve")).clicked()
                {
                    send(
                        out,
                        ScMsg::Approve {
                            alias: alias.into(),
                            item: it.clone(),
                        },
                    );
                    ui.close();
                }
                if ui.button(il(icons::DESKTOP, "Open host")).clicked() {
                    out.push(Msg::SelectAlias(alias.into()));
                    ui.close();
                }
            }
            Ev::HeaderMenu => {}
        });
        if let Some((r, _)) = o.clicked.or(o.double_clicked) {
            let (a, f, _) = list[r];
            d.security.selected = Some((a.to_string(), f.check.clone(), f.key.clone()));
        }
        if let Some((r, _)) = o.double_clicked {
            out.push(Msg::SelectAlias(list[r].0.to_string()));
        }
        out.extend(o.msgs);
        if list.is_empty() {
            ui.label(
                RichText::new(if m.security.hosts.is_empty() {
                    "No security facts yet: they come with each host's next read."
                } else {
                    "Nothing to show with these filters."
                })
                .weak(),
            );
        }
    });
}

fn finding_panel(
    ui: &mut egui::Ui,
    m: &Model,
    d: &mut Drafts,
    alias: &str,
    f: &Finding,
    acc: Option<&sec::Accept>,
    out: &mut Vec<Msg>,
) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                color(f.severity),
                RichText::new(f.severity.title()).strong(),
            );
            ui.label(RichText::new(f.title()).strong());
            ui.label(RichText::new(format!("on {alias}")).weak());
        });
        ui.label(&f.detail);
        if let Some(info) = sec::check_info(&f.check) {
            ui.label(RichText::new(info.advice).weak().italics());
        }
        for e in &f.evidence {
            ui.label(RichText::new(e).monospace().small());
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if let Some(a) = acc {
                ui.label(
                    RichText::new(format!(
                        "Accepted{}{}: {}",
                        if a.who.is_empty() {
                            String::new()
                        } else {
                            format!(" by {}", a.who)
                        },
                        if a.at > 0 {
                            format!(" on {}", when(Some(a.at)))
                        } else {
                            String::new()
                        },
                        a.note
                    ))
                    .weak(),
                );
                if act_button(ui, true, Act::Danger, &il(icons::X, "Remove accept mark")).clicked()
                {
                    send(
                        out,
                        ScMsg::Unaccept {
                            alias: alias.into(),
                            check: f.check.clone(),
                            key: f.key.clone(),
                        },
                    );
                }
            } else if let Some(it) = &f.approve {
                if act_button(ui, true, Act::Add, &il(icons::CHECK, "Approve"))
                    .on_hover_text("Add it to this host's approved state: it stops showing")
                    .clicked()
                {
                    send(
                        out,
                        ScMsg::Approve {
                            alias: alias.into(),
                            item: it.clone(),
                        },
                    );
                }
            } else if f.key == "baseline" {
                if act_button(ui, true, Act::Add, &il(icons::CHECK, "Approve all"))
                    .on_hover_text("Make everything this host shows now its approved state")
                    .clicked()
                {
                    send(out, ScMsg::ApproveAll(alias.into()));
                }
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut d.security.note)
                        .hint_text("Why it is acceptable (shown with the mark)")
                        .desired_width(320.0),
                );
                if act_button(
                    ui,
                    !d.security.note.trim().is_empty(),
                    Act::Edit,
                    &il(icons::CHECK, "Accept"),
                )
                .on_hover_text(
                    "Known and accepted: it stops flagging but stays listed under Show accepted",
                )
                .clicked()
                {
                    send(
                        out,
                        ScMsg::Accept {
                            alias: alias.into(),
                            check: f.check.clone(),
                            key: f.key.clone(),
                            note: d.security.note.clone(),
                        },
                    );
                }
            }
            if ui.button(il(icons::DESKTOP, "Open host")).clicked() {
                out.push(Msg::SelectAlias(alias.into()));
            }
            if f.check == "read_access" || f.check == "helper" {
                helper_buttons(ui, m, alias, out);
            }
        });
    });
}

fn helper_buttons(ui: &mut egui::Ui, m: &Model, alias: &str, out: &mut Vec<Msg>) {
    let ssh = m
        .hosts
        .iter()
        .any(|h| h.entry.alias == alias && h.entry.access == Access::Ssh);
    if act_button(
        ui,
        ssh,
        Act::Caution,
        &il(icons::LOCK_OPEN, "Set up security read access…"),
    )
    .on_hover_text(
        "Opens a terminal on the host that shows a read-only helper and one sudo rule, \
             and installs them after you press Enter (sudo asks for the password)",
    )
    .clicked()
    {
        send(
            out,
            ScMsg::Helper {
                alias: alias.into(),
                install: true,
            },
        );
    }
    if ui
        .add_enabled(
            ssh,
            egui::Button::new(il(icons::LOCK, "Remove security read access…")),
        )
        .clicked()
    {
        send(
            out,
            ScMsg::Helper {
                alias: alias.into(),
                install: false,
            },
        );
    }
}

/// Buttons for one host: approve all, run the daily jobs now, read access.
fn host_actions(ui: &mut egui::Ui, m: &Model, alias: &str, out: &mut Vec<Msg>) {
    let hs = m.security.host(alias);
    let running = |j: Job| hs.is_some_and(|h| h.running.contains(&j));
    if act_button(ui, true, Act::Add, &il(icons::CHECK, "Approve all"))
        .on_hover_text(
            "Startup entries, SSH keys, destinations and web root scripts as they are now",
        )
        .clicked()
    {
        send(out, ScMsg::ApproveAll(alias.into()));
    }
    for (job, text, tip) in [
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
    ] {
        if ui
            .add_enabled(!running(job), egui::Button::new(il(icons::SEARCH, text)))
            .on_hover_text(tip)
            .clicked()
        {
            send(
                out,
                ScMsg::RunJob {
                    alias: alias.into(),
                    job,
                },
            );
        }
        if running(job) {
            ui.spinner();
        }
    }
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
    match meta.map(|m| (m.helper.as_str(), m.via.as_str())) {
        Some(("root", _)) => "root (login)".into(),
        Some((_, "helper")) | Some(("usable", _)) => "root (helper)".into(),
        Some(("norule", _)) => "login user (helper without sudo rule)".into(),
        Some(_) => format!(
            "login user{}",
            meta.map(|m| if m.user.is_empty() {
                String::new()
            } else {
                format!(" ({})", m.user)
            })
            .unwrap_or_default()
        ),
        None => "not read yet".into(),
    }
}

fn hosts_tab(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    let s = &m.security;
    let list: Vec<&HostState> = m
        .hosts
        .iter()
        .filter(|h| h.entry.access == Access::Ssh && !h.entry.unmonitored)
        .collect();
    let cols = [
        Col::new("Host"),
        Col::new("Worst"),
        Col::new("Fail"),
        Col::new("Warn"),
        Col::new("Needs access"),
        Col::new("Accepted"),
        Col::new("Reads as"),
        Col::new("Integrity"),
        Col::new("Applications"),
        Col::action(""),
    ];
    let cells: Vec<Vec<String>> = list
        .iter()
        .map(|h| {
            let a = &h.entry.alias;
            let sm = s.summary(a);
            let hs = s.host(a);
            vec![
                a.clone(),
                sm.worst.title().into(),
                sm.fail.to_string(),
                sm.warn.to_string(),
                sm.needs_access.to_string(),
                sm.accepted.to_string(),
                read_as(h),
                hs.and_then(|x| x.integrity.as_ref().map(|i| when(Some(i.1))))
                    .unwrap_or_default(),
                hs.and_then(|x| x.appscan.as_ref().map(|i| when(Some(i.1))))
                    .unwrap_or_default(),
                String::new(),
            ]
        })
        .collect();
    let spec = Spec::new("sec-hosts", "Security by host", &cols).kind(Kind::Fill);
    let st = table::state(d, "sec-hosts");
    let o = table::show(ui, &spec, st, &cells, |ui, ev| match ev {
        Ev::Cell { row, col } => match col {
            1 => {
                let w = s.summary(&list[row].entry.alias).worst;
                ui.colored_label(color(w), w.title());
            }
            9 => {
                ui.menu_button(icons::MENU, |ui| {
                    host_menu_items(ui, m, &list[row].entry.alias, out)
                });
            }
            c => table::text(ui, &cells[row][c]),
        },
        Ev::Menu { row, .. } => host_menu_items(ui, m, &list[row].entry.alias, out),
        Ev::HeaderMenu => {}
    });
    if let Some((r, _)) = o.double_clicked {
        send(out, ScMsg::OpenHost(list[r].entry.alias.clone()));
    }
    out.extend(o.msgs);
}

fn host_menu_items(ui: &mut egui::Ui, m: &Model, alias: &str, out: &mut Vec<Msg>) {
    if ui
        .button(il(icons::SHIELD_WARNING, "Show findings"))
        .clicked()
    {
        send(out, ScMsg::OpenHost(alias.into()));
        ui.close();
    }
    ui.separator();
    host_actions(ui, m, alias, out);
    ui.separator();
    helper_buttons(ui, m, alias, out);
}

// ------------------------------------------------------------------ IOCs

fn iocs_tab(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    ui.label(
        RichText::new(
            "Indicators of compromise: addresses, networks, domains, file paths and names, SHA-256 hashes, \
             process names and text. Connections, processes, startup entries and containers are compared \
             with them every round; Hunt searches the hosts for them.",
        )
        .weak(),
    );
    let s = &mut d.security;
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("ioc-kind")
            .selected_text(s.ioc_kind.title())
            .show_ui(ui, |ui| {
                for k in IocKind::ALL {
                    ui.selectable_value(&mut s.ioc_kind, k, k.title());
                }
            });
        ui.add(
            egui::TextEdit::singleline(&mut s.ioc_value)
                .hint_text("Value")
                .desired_width(240.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut s.ioc_note)
                .hint_text("Note")
                .desired_width(180.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut s.ioc_expires)
                .hint_text("Expires YYYY-MM-DD")
                .desired_width(130.0),
        );
        if act_button(
            ui,
            !s.ioc_value.trim().is_empty(),
            Act::Add,
            &il(icons::PLUS, "Add"),
        )
        .clicked()
        {
            out.push(Msg::Security(ScMsg::IocAdd));
        }
    });
    if let Some(e) = &s.ioc_error {
        ui.colored_label(usage_color(95.0), e);
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(il(icons::IMPORT, "Import…"))
            .on_hover_text("CSV (kind, value, note, expires), plain text or STIX 2.1 JSON")
            .clicked()
        {
            out.push(Msg::Security(ScMsg::IocImport));
        }
        for (f, t) in [
            (IocFormat::Csv, "Export CSV"),
            (IocFormat::Text, "Export text"),
            (IocFormat::Stix, "Export STIX"),
        ] {
            if ui
                .add_enabled(
                    !m.security.iocs.is_empty(),
                    egui::Button::new(il(icons::EXPORT, t)),
                )
                .clicked()
            {
                out.push(Msg::Security(ScMsg::IocExport(f)));
            }
        }
        let n = s.ioc_selected.len();
        if act_button(
            ui,
            n > 0,
            Act::Danger,
            &il(icons::TRASH, &format!("Delete {n} selected")),
        )
        .clicked()
        {
            out.push(Msg::Security(ScMsg::IocDelete(
                s.ioc_selected.iter().copied().collect(),
            )));
        }
    });
    if let Some(n) = &s.import_note {
        ui.label(RichText::new(n).weak());
    }
    let list = &m.security.iocs;
    let cols = [
        Col::action(""),
        Col::new("Kind"),
        Col::new("Value").mono(),
        Col::new("Note"),
        Col::new("Source"),
        Col::new("Added"),
        Col::new("Expires"),
    ];
    let cells: Vec<Vec<String>> = list
        .iter()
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
        .collect();
    let spec = Spec::new("sec-iocs", "IOCs", &cols).kind(Kind::Paged);
    let mut selected = std::mem::take(&mut d.security.ioc_selected);
    let st = table::state(d, "sec-iocs");
    let o = table::show(ui, &spec, st, &cells, |ui, ev| {
        if let Ev::Cell { row, col } = ev {
            if col == 0 {
                let id = list[row].id;
                let mut on = selected.contains(&id);
                if ui.checkbox(&mut on, "").changed() {
                    if on {
                        selected.insert(id);
                    } else {
                        selected.remove(&id);
                    }
                }
            } else {
                table::text(ui, &cells[row][col]);
            }
        }
    });
    d.security.ioc_selected = selected;
    out.extend(o.msgs);
}

// ------------------------------------------------------------------ hunt

fn hunt_tab(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    let searchable =
        telepad_core::security::ioc::hunt_data(&m.security.iocs, m.security.clock).len();
    ui.label(
        RichText::new(format!(
            "Searches the hosts for the {searchable} IOCs of the list (networks are matched against \
             connections only): files, processes, connections, crontabs, units and logs. Read-only; \
             values are passed as data, never run."
        ))
        .weak(),
    );
    let running = m.security.hunt.as_ref().is_some_and(|h| !h.finished());
    ui.horizontal_wrapped(|ui| {
        ui.label("Hosts");
        let s = &mut d.security;
        let shown = match &s.hunt_scope {
            HuntScope::All => "All SSH hosts".to_string(),
            HuntScope::Group(g) => format!("Group {g}"),
            HuntScope::Cluster(c) => format!("Cluster {c}"),
            HuntScope::Selected => "Chosen hosts".to_string(),
        };
        egui::ComboBox::from_id_salt("hunt-scope")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.hunt_scope, HuntScope::All, "All SSH hosts");
                for g in m.sets.get(&SetKind::Group).into_iter().flatten() {
                    ui.selectable_value(
                        &mut s.hunt_scope,
                        HuntScope::Group(g.name.clone()),
                        format!("Group {}", g.name),
                    );
                }
                for c in m.sets.get(&SetKind::Cluster).into_iter().flatten() {
                    ui.selectable_value(
                        &mut s.hunt_scope,
                        HuntScope::Cluster(c.name.clone()),
                        format!("Cluster {}", c.name),
                    );
                }
                ui.selectable_value(&mut s.hunt_scope, HuntScope::Selected, "Chosen hosts");
            });
        let hosts = hunt_hosts(m, &d.security);
        if act_button(
            ui,
            !running && searchable > 0 && !hosts.is_empty(),
            Act::Edit,
            &il(icons::SEARCH, &format!("Hunt on {} hosts", hosts.len())),
        )
        .clicked()
        {
            out.push(Msg::Security(ScMsg::HuntStart(hosts)));
        }
        if running && act_button(ui, true, Act::Danger, &il(icons::STOP, "Cancel")).clicked() {
            out.push(Msg::Security(ScMsg::HuntCancel));
        }
    });
    if d.security.hunt_scope == HuntScope::Selected {
        ui.horizontal_wrapped(|ui| {
            for h in m.hosts.iter().filter(|h| h.entry.access == Access::Ssh) {
                let a = h.entry.alias.clone();
                let mut on = d.security.hunt_hosts.contains(&a);
                if ui.checkbox(&mut on, &a).changed() {
                    if on {
                        d.security.hunt_hosts.insert(a);
                    } else {
                        d.security.hunt_hosts.remove(&a);
                    }
                }
            }
        });
    }
    let Some(h) = &m.security.hunt else {
        return;
    };
    ui.label(format!(
        "{} of {} hosts searched{}{}, {} hits",
        h.done.len(),
        h.hosts.len(),
        if h.failed.is_empty() {
            String::new()
        } else {
            format!(", {} failed", h.failed.len())
        },
        if h.cancelled { ", cancelled" } else { "" },
        h.hits.len()
    ));
    for (a, e) in &h.failed {
        ui.label(RichText::new(format!("{a}: {e}")).weak().small());
    }
    let cols = [
        Col::new("Host"),
        Col::new("Kind"),
        Col::new("IOC").mono(),
        Col::new("Where"),
        Col::new("Evidence").mono(),
    ];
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
    let spec = Spec::new("sec-hunt", "Hunt results", &cols).kind(Kind::Paged);
    let st = table::state(d, "sec-hunt");
    let o = table::show(ui, &spec, st, &cells, |ui, ev| {
        if let Ev::Cell { row, col } = ev {
            table::text(ui, &cells[row][col]);
        }
    });
    if let Some((r, _)) = o.double_clicked {
        send(out, ScMsg::OpenHost(cells[r][0].clone()));
    }
    out.extend(o.msgs);
}

// ------------------------------------------------------------------ settings

fn settings_tab(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    let form = d
        .security
        .form
        .get_or_insert_with(|| SettingsForm::of(&m.security.settings));
    egui::ScrollArea::vertical().show(ui, |ui| {
        section(ui, "Sensitive services (one \"port name\" per line)");
        ui.add(egui::TextEdit::multiline(&mut form.ports).desired_rows(6).desired_width(360.0).font(egui::TextStyle::Monospace));
        section(ui, "Thresholds");
        let field = |ui: &mut egui::Ui, label: &str, v: &mut String| {
            ui.label(label);
            ui.add(egui::TextEdit::singleline(v).desired_width(70.0));
        };
        ui.horizontal_wrapped(|ui| {
            field(ui, "Mail queue Warn", &mut form.mailq_warn);
            field(ui, "Fail", &mut form.mailq_fail);
            field(ui, "Audit result stale after (h)", &mut form.audit_hours);
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, "Busy CPU %", &mut form.cpu_pct);
            field(ui, "for rounds", &mut form.cpu_rounds);
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, "Spray: one account from addresses", &mut form.spray_addresses);
            field(ui, "one address on accounts", &mut form.spray_accounts);
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, "Success after failures", &mut form.success_after);
            field(ui, "Burst: logins", &mut form.burst_logins);
            field(ui, "within seconds", &mut form.burst_secs);
        });
        section(ui, "Programs whose passwordless sudo rule is risky");
        ui.add(egui::TextEdit::multiline(&mut form.risky).desired_rows(3).desired_width(f32::INFINITY));
        if let Some(e) = &d.security.form_error {
            ui.colored_label(usage_color(95.0), il(icons::WARNING, e));
        }
        ui.horizontal(|ui| {
            if act_button(ui, true, Act::Edit, &il(icons::CHECK, "Save")).clicked() {
                out.push(Msg::Security(ScMsg::SettingsSave));
            }
            if ui.button(il(icons::UNDO, "Defaults")).on_hover_text("Fill the form with the defaults (Save still needed)").clicked() {
                out.push(Msg::Security(ScMsg::SettingsDefaults));
            }
        });
        section(ui, "Application rules");
        ui.label(
            RichText::new(
                "Known-unsafe settings checked by the daily application scan where the application is found. \
                 Add your own in security_rules.toml next to telepad.db (same format as the shipped rules; \
                 see the user manual) and reopen this page.",
            )
            .weak(),
        );
        if let Some(e) = &m.security.rules_error {
            ui.colored_label(usage_color(80.0), e);
        }
        for r in &m.security.rules {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&r.id).monospace());
                ui.label(&r.title);
                ui.label(RichText::new(format!("{} · {} · {}", r.profile, r.severity, r.source)).weak().small());
            });
        }
    });
}

// ------------------------------------------------------------------ host page

/// The Security section of a host page (#235).
pub fn host_section(ui: &mut egui::Ui, m: &SecModel, h: &HostState, out: &mut Vec<Msg>) {
    let alias = h.entry.alias.as_str();
    let sm = m.summary(alias);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(color(sm.worst), RichText::new(sm.worst.title()).strong());
        ui.label(format!(
            "{} fail · {} warn · {} need read access · {} accepted",
            sm.fail, sm.warn, sm.needs_access, sm.accepted
        ));
        if ui.button(il(ICON, "Open on the Security page")).clicked() {
            send(out, ScMsg::OpenHost(alias.into()));
        }
    });
    let Some(hs) = m.host(alias) else {
        ui.label(RichText::new("Security facts come with the next read.").weak());
        return;
    };
    for f in hs
        .findings
        .iter()
        .filter(|f| f.severity > Severity::Ok && m.accepted(alias, f).is_none())
        .take(8)
    {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(color(f.severity), f.severity.title());
            ui.label(RichText::new(f.title()).strong());
            ui.label(&f.detail);
        });
    }
    let apps = h
        .shown()
        .and_then(|r| r.sec_slow.as_ref())
        .map(|s| s.apps.clone())
        .unwrap_or_default();
    let opts = m.opts(alias);
    ui.horizontal_wrapped(|ui| {
        let mut mail = opts.mail_sender;
        if ui
            .checkbox(&mut mail, "Sends mail")
            .on_hover_text("Outbound mail (ports 25 / 465 / 587) is expected from this host")
            .changed()
        {
            send(
                out,
                ScMsg::SetMailSender {
                    alias: alias.into(),
                    on: mail,
                },
            );
        }
        let mut profiles: Vec<String> = apps.iter().map(|a| a.profile.clone()).collect();
        profiles.extend(["webroot", "services", "cron"].map(String::from));
        profiles.sort();
        profiles.dedup();
        ui.label(RichText::new("Profiles").weak());
        for p in profiles {
            let mut on = !opts.profiles_off.contains(&p);
            let version = apps
                .iter()
                .find(|a| a.profile == p && !a.version.is_empty())
                .map(|a| format!(" {}", a.version))
                .unwrap_or_default();
            if ui.checkbox(&mut on, format!("{p}{version}")).changed() {
                send(
                    out,
                    ScMsg::SetProfile {
                        alias: alias.into(),
                        profile: p.clone(),
                        on,
                    },
                );
            }
        }
    });
}

/// Host page buttons (top row): open the findings, read access.
pub fn host_buttons(ui: &mut egui::Ui, m: &Model, alias: &str, out: &mut Vec<Msg>) {
    let sm = m.security.summary(alias);
    let text = if sm.fail + sm.warn > 0 {
        format!("Security ({})", sm.fail + sm.warn)
    } else {
        "Security".into()
    };
    if ui
        .button(il(ICON, &text))
        .on_hover_text("This host's security findings")
        .clicked()
    {
        send(out, ScMsg::OpenHost(alias.into()));
    }
}
