//! Log info page (#126): a host's SSH logins from its systemd journal in one
//! flat table — header click sorts (asc → desc → newest first), one filter
//! box per column, pages — plus Register / Unregister of journal access.

use eframe::egui::{self, RichText};
use egui_extras::Column;
use telepad_app::logins::{
    Col, Dir, EventsView, LgMsg, LogId, LogTab, LoginDraft, LoginSession, Who, page_range, rows,
};
use telepad_app::{Drafts, Model, Msg};
use telepad_core::login_log::{DAYS, JournalAccess, LIMIT, LoginLog};
use telepad_core::seclog::{EventKind, summary as event_summary};
use telepad_core::security::Severity;

use crate::icons::{self, label as il};
use crate::widgets::*;

pub fn logins_page(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, id: LogId, out: &mut Vec<Msg>) {
    let Some(s) = m.logins.iter().find(|s| s.id == id) else {
        return;
    };
    let draft = d.logins.entry(id).or_default();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&s.alias).strong().size(16.0));
        if ui
            .add_enabled(!s.loading, egui::Button::new(il(icons::REFRESH, "Refresh")))
            .on_hover_text(format!(
                "Read the logins of the last {DAYS} days again (journalctl, no sudo)"
            ))
            .clicked()
        {
            out.push(Msg::Logins(LgMsg::Refresh(id)));
        }
        if s.loading {
            ui.spinner();
            ui.label(RichText::new("reading the journal…").weak());
        } else if s.read_at.is_some() {
            ui.label(RichText::new(format!("read {}", ago(s.read_at))).weak());
        }
        if let Some(Ok(log)) = &s.log {
            access_buttons(ui, id, log, out);
        }
    });
    // Logins (#126) and security events (#239).
    tab_bar(ui, |ui| {
        if tab(
            ui,
            draft.tab == LogTab::Logins,
            il(icons::KEY, "SSH logins"),
        )
        .clicked()
        {
            draft.tab = LogTab::Logins;
        }
        let n = match &s.events {
            Some(Ok(r)) => format!(
                " ({})",
                r.findings
                    .iter()
                    .filter(|f| f.severity >= Severity::Warn)
                    .count()
            ),
            _ => String::new(),
        };
        if tab(
            ui,
            draft.tab == LogTab::Events,
            il(icons::SHIELD_WARNING, &format!("Security events{n}")),
        )
        .clicked()
        {
            draft.tab = LogTab::Events;
        }
    });
    if draft.tab == LogTab::Events {
        events_tab(ui, s, id, d, out);
        return;
    }
    let draft = d.logins.entry(id).or_default();
    let log = match &s.log {
        None => return,
        Some(Err(e)) => {
            ui.colored_label(usage_color(95.0), il(icons::WARNING, e));
            return;
        }
        Some(Ok(log)) => log,
    };
    summary(ui, log);
    match log.access {
        JournalAccess::NoJournal => {
            ui.add_space(8.0);
            ui.label("Journal not available on this host (no systemd): Log info needs journalctl.");
            return;
        }
        JournalAccess::Denied => {
            ui.add_space(8.0);
            ui.colored_label(
                usage_color(80.0),
                il(
                    icons::LOCK,
                    &format!(
                        "{} cannot read the system journal, so SSH logins are not visible. \
                         Register Systemd Journal opens a terminal on the host that runs \
                         sudo usermod -aG systemd-journal {} after you press Enter (sudo asks \
                         for your password there). Then click Refresh.",
                        log.user, log.user
                    ),
                ),
            );
            ui.label(
                RichText::new(
                    "The group can only read logs (no root, logs cannot be changed). Logs may \
                     hold sensitive text, e.g. sudo command lines of other users.",
                )
                .weak(),
            );
            return;
        }
        JournalAccess::Readable => {}
    }
    ui.add_space(4.0);
    let mine: Vec<(String, String)> = m
        .my_keys
        .keys
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|keys| {
            keys.iter()
                .filter_map(|k| {
                    let fp = k.fingerprint.clone()?;
                    let file = k.path.file_name()?.to_string_lossy().to_string();
                    Some((fp, file))
                })
                .collect()
        })
        .unwrap_or_default();
    let all = rows(log, &mine, draft);
    controls(ui, draft, all.len(), log.logins.len());
    draft.pager.start_mode(ui.available_width());
    let (start, end, _) = page_range(all.len(), draft);
    // The table scrolls above the pager, which stays at the bottom (#140).
    let h = (ui.available_height() - pager_height(ui.available_width()) - 6.0).max(120.0);
    ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
        ui.set_min_height(h);
        let title = format!("Log info {}", s.alias);
        out.extend(table(ui, draft, &all, start..end, &title));
    });
    ui.separator();
    pager_bar(ui, &mut draft.pager, Some(all.len()), ("logins", id));
}

fn access_buttons(ui: &mut egui::Ui, id: LogId, log: &LoginLog, out: &mut Vec<Msg>) {
    if log.access == JournalAccess::NoJournal {
        return;
    }
    ui.separator();
    if log.access == JournalAccess::Denied
        && act_button(
            ui,
            true,
            Act::Caution,
            &il(icons::TERMINAL, "Register Systemd Journal"),
        )
        .on_hover_text(format!(
            "Opens an SSH terminal that shows and runs\n  sudo usermod -aG systemd-journal {}\n\
                 after Enter; sudo asks for the password there. Read access to logs only.",
            log.user
        ))
        .clicked()
    {
        out.push(Msg::Logins(LgMsg::Access { id, register: true }));
    }
    if log.in_journal_group()
        && act_button(ui, true, Act::Caution, &il(icons::TERMINAL, "Unregister"))
            .on_hover_text(format!(
                "Opens an SSH terminal that shows and runs\n  sudo gpasswd -d {} systemd-journal\n\
                 after Enter; sudo asks for the password there.",
                log.user
            ))
            .clicked()
    {
        out.push(Msg::Logins(LgMsg::Access {
            id,
            register: false,
        }));
    }
}

fn summary(ui: &mut egui::Ui, log: &LoginLog) {
    let mut parts = vec![format!("login user {}", log.user)];
    let readers: Vec<&str> = ["systemd-journal", "adm", "wheel"]
        .into_iter()
        .filter(|g| log.groups.iter().any(|x| x == g))
        .collect();
    if log.user == "root" {
        parts.push("root".into());
    } else if !readers.is_empty() {
        parts.push(format!("reads the journal as {}", readers.join(", ")));
    }
    if log.access == JournalAccess::Readable {
        if let Some(f) = &log.first {
            parts.push(format!("journal holds entries since {f}"));
        }
        parts.push(format!(
            "{} logins in the last {DAYS} days{}",
            log.logins.len(),
            if log.truncated {
                format!(" (newest {LIMIT} only)")
            } else {
                String::new()
            }
        ));
    }
    ui.label(RichText::new(parts.join(" · ")).weak());
    if let Some(l) = log.this_session() {
        let name = log
            .own
            .iter()
            .find(|(fp, _)| *fp == l.fingerprint)
            .map(|(_, n)| format!(" ({n})"))
            .unwrap_or_default();
        ui.label(
            RichText::new(format!(
                "Telepad logged in as {} from {} with {} {}{name}",
                l.user, l.from, l.key_type, l.fingerprint
            ))
            .small(),
        )
        .on_hover_text(
            "The key sshd accepted for this read (its journal line has this session's process id)",
        );
    }
}

fn controls(ui: &mut egui::Ui, d: &mut LoginDraft, shown: usize, total: usize) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .checkbox(&mut d.show_own, "Show this PC's logins")
            .on_hover_text(
                "Logins from this PC's address with a key Telepad logs in with: Telepad's \
                 refreshes (one per round) and your own ssh with that key. Hidden by default.",
            )
            .changed()
        {
            d.pager.reset();
        }
        if d.filters.iter().any(|f| !f.is_empty()) && ui.button("Clear filters").clicked() {
            d.filters = Default::default();
            d.pager.reset();
        }
        let hidden = total - shown;
        if hidden > 0 {
            ui.separator();
            ui.label(
                RichText::new(format!("{hidden} of {total} hidden by filters / this PC")).weak(),
            );
        }
    });
}

fn width(c: Col) -> Column {
    match c {
        Col::Time => Column::initial(150.0).at_least(120.0),
        Col::User => Column::initial(100.0).at_least(60.0).clip(true),
        Col::From => Column::initial(130.0).at_least(80.0).clip(true),
        Col::Method => Column::initial(95.0).at_least(60.0).clip(true),
        Col::KeyType => Column::initial(80.0).at_least(50.0).clip(true),
        Col::KeyName => Column::initial(200.0).at_least(80.0).clip(true),
        Col::Who => Column::initial(75.0).at_least(60.0).clip(true),
        Col::Fingerprint => Column::remainder().at_least(120.0).clip(true),
    }
}

/// The table (#153 component) in a horizontal scroll area, so every column
/// stays reachable in a narrow window; sort and filters stay in the draft.
fn table(
    ui: &mut egui::Ui,
    d: &mut LoginDraft,
    all: &[telepad_app::logins::Row],
    page: std::ops::Range<usize>,
    title: &str,
) -> Vec<Msg> {
    use crate::table::{self, Col as TCol, Controlled, Ev, Kind, Spec};
    use telepad_app::grid::Dir as GDir;
    let cols: Vec<TCol> = Col::ALL
        .iter()
        .map(|c| {
            let t = TCol::new(c.title()).width(width(*c));
            if *c == Col::Time {
                t.tip("Click: ascending → descending → newest first")
            } else {
                t
            }
        })
        .collect();
    let sort = match d.sort {
        Some((c, Dir::Asc)) => Some((c.index(), GDir::Asc)),
        Some((c, Dir::Desc)) => Some((c.index(), GDir::Desc)),
        None => Some((Col::Time.index(), GDir::Desc)),
    };
    let rows: Vec<usize> = page.collect();
    // Every row of every page for the value dropdowns (#170).
    let every: Vec<usize> = (0..all.len()).collect();
    let text = |r: usize, c: usize| all[r].cell(Col::ALL[c]);
    let spec = Spec::new("login-log-table", title, &cols)
        .kind(Kind::Fill)
        .min_width(1250.0);
    let mut filters = d.filters.clone();
    let o = table::controlled(
        ui,
        &spec,
        Controlled {
            sort,
            filters: Some(&mut filters[..]),
            rows: &rows,
            text: &text,
            all: Some(&every),
        },
        &mut |ui, ev| {
            if let Ev::Cell { row, col } = ev {
                let r = &all[row];
                let c = Col::ALL[col];
                let text = r.cell(c);
                let rt = match (c, r.who) {
                    (Col::Who, Who::ThisRead) => RichText::new(text).strong(),
                    (Col::Fingerprint, _) => RichText::new(text).monospace().small(),
                    (Col::KeyName, _) if text.is_empty() && !r.login.fingerprint.is_empty() => {
                        RichText::new("unknown key").weak().italics()
                    }
                    _ => RichText::new(text),
                };
                let resp = ui.add(egui::Label::new(rt).truncate().selectable(false));
                if c == Col::From && r.login.port != 0 {
                    resp.on_hover_text(format!("port {}", r.login.port));
                }
            }
        },
    );
    d.filters = filters;
    if let Some(c) = o.sort {
        d.click(Col::ALL[c]);
    }
    if o.filter_changed {
        d.pager.reset();
    }
    // Continuous mode (#152): more rows at the bottom.
    if d.pager.wants_more(all.len(), o.near_bottom, o.fits) {
        d.pager.more(all.len());
        ui.ctx().request_repaint();
    }
    let mut msgs = o.msgs;
    if let Some(fmt) = o.export {
        let cells: Vec<Vec<String>> = all
            .iter()
            .map(|r| Col::ALL.iter().map(|c| r.cell(*c)).collect())
            .collect();
        msgs.push(table::export_rows(title, &cols, cells, fmt));
    }
    msgs
}

/// Security events of the host's logs (#239): findings, then the events or
/// their summary by account / by address.
fn events_tab(ui: &mut egui::Ui, s: &LoginSession, id: LogId, d: &mut Drafts, out: &mut Vec<Msg>) {
    let draft = d.logins.entry(id).or_default();
    ui.horizontal_wrapped(|ui| {
        ui.label("Days");
        let before = draft.days;
        for n in [1, 7, 30] {
            ui.selectable_value(&mut draft.days, n, n.to_string());
        }
        if draft.days != before {
            out.push(Msg::Logins(LgMsg::ReadEvents(id)));
        }
        ui.separator();
        ui.selectable_value(&mut draft.events_view, EventsView::Events, "Events");
        ui.selectable_value(&mut draft.events_view, EventsView::ByAccount, "By account");
        ui.selectable_value(&mut draft.events_view, EventsView::ByAddress, "By address");
        if s.events_loading {
            ui.spinner();
            ui.label(RichText::new("reading the logs…").weak());
        } else if s.events_at.is_some() {
            ui.label(RichText::new(format!("read {}", ago(s.events_at))).weak());
        }
    });
    let read = match &s.events {
        None => return,
        Some(Err(e)) => {
            ui.colored_label(usage_color(95.0), il(icons::WARNING, e));
            return;
        }
        Some(Ok(r)) => r,
    };
    ui.label(
        RichText::new(
            "SSH, mail and web server logs, fail2ban: read on open and Refresh only, as the login user \
             or through the security read helper. Findings also show on the Security page.",
        )
        .weak(),
    );
    if !read.noaccess.is_empty() {
        ui.colored_label(
            usage_color(80.0),
            il(
                icons::LOCK,
                &format!("Not readable: {}", read.noaccess.join(", ")),
            ),
        );
    }
    for f in read
        .findings
        .iter()
        .filter(|f| f.severity >= Severity::Info)
        .take(12)
    {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(super::security::color(f.severity), f.severity.title());
            ui.label(RichText::new(f.title()).strong());
            ui.label(&f.detail);
            for e in f.evidence.iter().filter(|e| e.starts_with("IOC candidate")) {
                ui.label(RichText::new(e).monospace().small());
            }
        });
    }
    if read.findings.iter().any(|f| f.check == "log_webshell")
        && act_button(ui, true, Act::Add, &il(icons::CHECK, "Approve all pages"))
            .on_hover_text("Every script page that answered in this read becomes a known page")
            .clicked()
    {
        out.push(Msg::Logins(LgMsg::ApprovePages(id)));
    }
    ui.add_space(4.0);
    let view = draft.events_view;
    match view {
        EventsView::Events => {
            let cols = [
                crate::table::Col::new("Time"),
                crate::table::Col::new("Source"),
                crate::table::Col::new("Event"),
                crate::table::Col::new("Account"),
                crate::table::Col::new("Address"),
                crate::table::Col::new("Line").mono().remainder(),
            ];
            let cells: Vec<Vec<String>> = read
                .events
                .iter()
                .rev()
                .map(|e| {
                    let what = if e.kind == EventKind::WebScript {
                        format!("{} {} {}", e.method, e.path, e.status)
                    } else {
                        e.kind.title().to_string()
                    };
                    vec![
                        e.at.map(telepad_core::history::format_utc)
                            .unwrap_or_default(),
                        e.source.clone(),
                        what,
                        e.account.clone(),
                        e.address.clone(),
                        e.line.clone(),
                    ]
                })
                .collect();
            let title = format!("Security events {}", s.alias);
            let spec = crate::table::Spec::new(("sec-events", id), &title, &cols)
                .kind(crate::table::Kind::Paged);
            let st = crate::table::state(d, format!("sec-events:{id}"));
            let o = crate::table::show(ui, &spec, st, &cells, |ui, ev| {
                if let crate::table::Ev::Cell { row, col } = ev {
                    crate::table::text(ui, &cells[row][col]);
                }
            });
            out.extend(o.msgs);
        }
        EventsView::ByAccount | EventsView::ByAddress => {
            let by_account = view == EventsView::ByAccount;
            let cols = [
                crate::table::Col::new(if by_account { "Account" } else { "Address" }),
                crate::table::Col::new("Failed"),
                crate::table::Col::new("Succeeded"),
                crate::table::Col::new(if by_account { "Addresses" } else { "Accounts" }),
            ];
            let cells: Vec<Vec<String>> = event_summary(&read.events, by_account)
                .into_iter()
                .map(|(k, f, ok, n)| vec![k, f.to_string(), ok.to_string(), n.to_string()])
                .collect();
            let title = format!(
                "Logins by {} {}",
                if by_account { "account" } else { "address" },
                s.alias
            );
            let key = format!(
                "sec-events-{}:{id}",
                if by_account { "acct" } else { "addr" }
            );
            let spec = crate::table::Spec::new((key.clone(), id), &title, &cols)
                .kind(crate::table::Kind::Paged);
            let st = crate::table::state(d, key);
            let o = crate::table::show(ui, &spec, st, &cells, |ui, ev| {
                if let crate::table::Ev::Cell { row, col } = ev {
                    crate::table::text(ui, &cells[row][col]);
                }
            });
            out.extend(o.msgs);
        }
    }
}
