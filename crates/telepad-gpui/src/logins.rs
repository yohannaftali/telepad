//! Log info page (#126): a host's SSH logins from its systemd journal,
//! Register / Unregister of journal access, and security events (#239).

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Msg;
use telepad_app::grid::Dir as GridDir;
use telepad_app::logins::{
    Col, Dir, EventsView, LgMsg, LogId, LogTab, LoginDraft, LoginSession, Who, rows,
};
use telepad_core::login_log::{DAYS, JournalAccess, LIMIT, LoginLog};
use telepad_core::seclog::{EventKind, summary as event_summary};
use telepad_core::security::Severity;

use crate::hosts::ago;
use crate::icons::{self, label};
use crate::security::color;
use crate::table::{Col as Column, Controlled, Kind, Table};
use crate::theme::pal;
use crate::ui::{Act, P, wrap};

fn lg(m: LgMsg) -> Msg {
    Msg::Logins(m)
}

pub fn page(p: &P<'_>, id: LogId) -> AnyElement {
    let Some(s) = p.m.logins.iter().find(|s| s.id == id) else {
        return div().into_any_element();
    };
    let d = p.d.logins.get(&id).cloned().unwrap_or_default();
    let head = wrap()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s.alias.clone()),
        )
        .child(
            p.button("lg-refresh", icons::REFRESH, "Refresh")
                .tooltip(format!(
                    "Read the logins of the last {DAYS} days again (journalctl, no sudo)"
                ))
                .disabled(s.loading)
                .on_click(p.send(lg(LgMsg::Refresh(id)))),
        )
        .when(s.loading, |d| {
            d.child(Spinner::new())
                .child(p.note("reading the journal…"))
        })
        .when(!s.loading && s.read_at.is_some(), |d| {
            d.child(p.note(format!("read {}", ago(s.read_at))))
        })
        .children(match &s.log {
            Some(Ok(log)) => access_buttons(p, id, log),
            _ => Vec::new(),
        });
    let warnings = match &s.events {
        Some(Ok(r)) => {
            let n = r
                .findings
                .iter()
                .filter(|f| f.severity >= Severity::Warn)
                .count();
            Some(format!("{n} to look at"))
        }
        _ => None,
    };
    let tab = |t: LogTab, glyph: &'static str, name: &'static str| {
        p.tab(glyph, name, d.tab == t)
            .on_click(p.edit(move |d, _: &ClickEvent| {
                d.logins.entry(id).or_default().tab = t;
            }))
    };
    let tabs = wrap()
        .gap_1()
        .child(tab(LogTab::Logins, icons::KEY, "SSH logins"))
        .child(tab(
            LogTab::Events,
            icons::SHIELD_WARNING,
            "Security events",
        ))
        .children(warnings.map(|w| p.note(w)));
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(head)
        .child(tabs)
        .children(match d.tab {
            LogTab::Logins => logins_tab(p, s, id, &d),
            LogTab::Events => events_tab(p, s, id, &d),
        })
        .into_any_element()
}

fn access_buttons(p: &P<'_>, id: LogId, log: &LoginLog) -> Vec<AnyElement> {
    let mut v = Vec::new();
    let user = &log.user;
    if log.access == JournalAccess::Denied {
        v.push(
            p.act(
                "lg-register",
                Act::Caution,
                icons::TERMINAL,
                "Register Systemd Journal",
            )
            .tooltip(format!(
                "Opens an SSH terminal that shows and runs\n  sudo usermod -aG systemd-journal \
                 {user}\nafter Enter; sudo asks for the password there. Read access to logs only."
            ))
            .on_click(p.send(lg(LgMsg::Access { id, register: true })))
            .into_any_element(),
        );
    }
    if log.access != JournalAccess::NoJournal && log.in_journal_group() {
        v.push(
            p.act("lg-unregister", Act::Caution, icons::TERMINAL, "Unregister")
                .tooltip(format!(
                    "Opens an SSH terminal that shows and runs\n  sudo gpasswd -d {user} \
                     systemd-journal\nafter Enter; sudo asks for the password there."
                ))
                .on_click(p.send(lg(LgMsg::Access {
                    id,
                    register: false,
                })))
                .into_any_element(),
        );
    }
    v
}

fn logins_tab(p: &P<'_>, s: &LoginSession, id: LogId, d: &LoginDraft) -> Vec<AnyElement> {
    let log = match &s.log {
        None => return Vec::new(),
        Some(Err(e)) => return vec![p.red(e.clone()).into_any_element()],
        Some(Ok(log)) => log,
    };
    let mut v = summary(p, log);
    match log.access {
        JournalAccess::NoJournal => {
            v.push(
                "Journal not available on this host (no systemd): Log info needs journalctl."
                    .into_any_element(),
            );
            return v;
        }
        JournalAccess::Denied => {
            let user = &log.user;
            v.push(
                p.amber(format!(
                    "{user} cannot read the system journal, so SSH logins are not visible. \
                     Register Systemd Journal opens a terminal on the host that runs sudo usermod \
                     -aG systemd-journal {user} after you press Enter (sudo asks for your \
                     password there). Then click Refresh."
                ))
                .into_any_element(),
            );
            v.push(
                p.note(
                    "The group can only read logs (no root, logs cannot be changed). Logs may \
                     hold sensitive text, e.g. sudo command lines of other users.",
                )
                .into_any_element(),
            );
            return v;
        }
        JournalAccess::Readable => {}
    }
    let mine: Vec<(String, String)> = match &p.m.my_keys.keys {
        Some(Ok(keys)) => keys
            .iter()
            .filter_map(|k| {
                let file = k.path.file_name()?.to_string_lossy().to_string();
                Some((k.fingerprint.clone()?, file))
            })
            .collect(),
        _ => Vec::new(),
    };
    let all = rows(log, &mine, d);
    let text: Rc<Vec<Vec<String>>> = Rc::new(
        all.iter()
            .map(|r| Col::ALL.iter().map(|c| r.cell(*c)).collect())
            .collect(),
    );
    /// This read's own login, a key without a name, the port it came from.
    type Extra = (bool, bool, u16);
    let extra: Vec<Extra> = all
        .iter()
        .map(|r| {
            let unknown = !r.login.fingerprint.is_empty();
            (r.who == Who::ThisRead, unknown, r.login.port)
        })
        .collect();
    let (shown, total) = (all.len(), log.logins.len());
    let filtered = d.filters.iter().any(|f| !f.is_empty());
    v.push(
        wrap()
            .child(
                Checkbox::new("lg-own")
                    .label("Show this PC's logins")
                    .tooltip(
                        "Logins from this PC's address with a key Telepad logs in with: \
                         Telepad's refreshes (one per round) and your own ssh with that key. \
                         Hidden by default.",
                    )
                    .checked(d.show_own)
                    .on_click(p.edit(move |d, on: &bool| {
                        let d = d.logins.entry(id).or_default();
                        d.show_own = *on;
                        d.pager.reset();
                    })),
            )
            .when(filtered, |b| {
                b.child(
                    p.button("lg-clear", icons::ERASER, "Clear filters")
                        .on_click(p.edit(move |d, _: &ClickEvent| {
                            let d = d.logins.entry(id).or_default();
                            d.filters = Default::default();
                            d.pager.reset();
                        })),
                )
            })
            .when(total > shown, |d| {
                d.child(p.note(format!(
                    "{} of {total} hidden by filters / this PC",
                    total - shown
                )))
            })
            .into_any_element(),
    );
    let sort = match d.sort {
        Some((c, Dir::Asc)) => (c.index(), GridDir::Asc),
        Some((c, Dir::Desc)) => (c.index(), GridDir::Desc),
        None => (Col::Time.index(), GridDir::Desc),
    };
    let cols = Col::ALL
        .iter()
        .map(|c| match c {
            Col::Time => Column::new(c.title()).tip("Click: ascending → descending → newest first"),
            Col::Fingerprint => Column::new(c.title()).mono(),
            _ => Column::new(c.title()),
        })
        .collect();
    let (core, cells) = (p.core.clone(), text.clone());
    let every: Rc<Vec<usize>> = Rc::new((0..shown).collect());
    let table = Table::controlled(
        p,
        format!("login-log:{id}"),
        format!("Log info {}", s.alias),
        cols,
        Controlled {
            sort: Some(sort),
            on_sort: Rc::new(move |c, cx| {
                core.update(cx, |core, cx| {
                    let d = core.state.drafts.logins.entry(id).or_default();
                    d.click(Col::ALL[c]);
                    cx.notify();
                });
            }),
            filters: Some(d.filters.to_vec()),
            set_filter: Rc::new(move |d, c, text| {
                let d = d.logins.entry(id).or_default();
                d.filters[c] = text;
                d.pager.reset();
            }),
            rows: every.clone(),
            all: Some(every),
            text: Rc::new(move |r, c, _| text.get(r).map_or(String::new(), |row| row[c].clone())),
        },
    )
    .paged_by(&d.pager, move |d, f| {
        f(&mut d.logins.entry(id).or_default().pager);
    })
    .cell(move |row, col, p| {
        let text = cells.get(row)?.get(col)?.clone();
        let (this_read, has_key, port) = extra[row];
        match Col::ALL[col] {
            Col::Who if this_read => Some(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text)
                    .into_any_element(),
            ),
            Col::KeyName if text.is_empty() && has_key => {
                Some(p.note("unknown key").italic().into_any_element())
            }
            Col::From if port != 0 => Some(
                div()
                    .id(("from", row))
                    .truncate()
                    .child(text)
                    .tooltip(move |w, cx| Tooltip::new(format!("port {port}")).build(w, cx))
                    .into_any_element(),
            ),
            _ => None,
        }
    });
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    v
}

fn summary(p: &P<'_>, log: &LoginLog) -> Vec<AnyElement> {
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
        let cut = if log.truncated {
            format!(" (newest {LIMIT} only)")
        } else {
            String::new()
        };
        parts.push(format!(
            "{} logins in the last {DAYS} days{cut}",
            log.logins.len()
        ));
    }
    let mut v = vec![p.note(parts.join(" · ")).into_any_element()];
    if let Some(l) = log.this_session() {
        let name = log
            .own
            .iter()
            .find(|(fp, _)| *fp == l.fingerprint)
            .map(|(_, n)| format!(" ({n})"))
            .unwrap_or_default();
        v.push(
            div()
                .id("this-session")
                .text_size(px(12.))
                .child(format!(
                    "Telepad logged in as {} from {} with {} {}{name}",
                    l.user, l.from, l.key_type, l.fingerprint
                ))
                .tooltip(|w, cx| {
                    Tooltip::new(
                        "The key sshd accepted for this read (its journal line has this \
                         session's process id)",
                    )
                    .build(w, cx)
                })
                .into_any_element(),
        );
    }
    v
}

/// Findings of the host's logs (#239), then the events or their summary by
/// account / by address.
fn events_tab(p: &P<'_>, s: &LoginSession, id: LogId, d: &LoginDraft) -> Vec<AnyElement> {
    let days = [1, 7, 30].map(|n| {
        let core = p.core.clone();
        Radio::new(("days", n as usize))
            .label(n.to_string())
            .checked(d.days == n)
            .on_click(move |_, _, cx| {
                core.update(cx, |c, cx| {
                    let d = c.state.drafts.logins.entry(id).or_default();
                    if d.days != n {
                        d.days = n;
                        c.send(lg(LgMsg::ReadEvents(id)), cx);
                    }
                });
            })
    });
    let views = [
        (EventsView::Events, "Events"),
        (EventsView::ByAccount, "By account"),
        (EventsView::ByAddress, "By address"),
    ]
    .map(|(view, name)| {
        Radio::new(name)
            .label(name)
            .checked(d.events_view == view)
            .on_click(p.edit(move |d, _: &bool| {
                d.logins.entry(id).or_default().events_view = view;
            }))
    });
    let mut v = vec![
        wrap()
            .child("Days")
            .children(days)
            .child(div().w(px(1.)).h(px(18.)).bg(p.cx.theme().border))
            .children(views)
            .when(s.events_loading, |d| {
                d.child(Spinner::new()).child(p.note("reading the logs…"))
            })
            .when(!s.events_loading && s.events_at.is_some(), |d| {
                d.child(p.note(format!("read {}", ago(s.events_at))))
            })
            .into_any_element(),
    ];
    let read = match &s.events {
        None => return v,
        Some(Err(e)) => {
            v.push(p.red(e.clone()).into_any_element());
            return v;
        }
        Some(Ok(r)) => r,
    };
    v.push(
        p.note(
            "SSH, mail and web server logs, fail2ban: read on open and Refresh only, as the \
             login user or through the security read helper. Findings also show on the Security \
             page.",
        )
        .into_any_element(),
    );
    if !read.noaccess.is_empty() {
        v.push(
            label(
                icons::LOCK,
                format!("Not readable: {}", read.noaccess.join(", ")),
            )
            .text_color(rgb(pal(p.cx).amber))
            .into_any_element(),
        );
    }
    v.extend(
        read.findings
            .iter()
            .filter(|f| f.severity >= Severity::Info)
            .take(12)
            .map(|f| {
                let evidence = f
                    .evidence
                    .iter()
                    .filter(|e| e.starts_with("IOC candidate"))
                    .map(|e| p.mono(e.clone()).text_size(px(12.)));
                wrap()
                    .child(
                        div()
                            .text_color(color(p, f.severity))
                            .child(f.severity.title()),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(f.title()))
                    .child(f.detail.clone())
                    .children(evidence)
                    .into_any_element()
            }),
    );
    if read.findings.iter().any(|f| f.check == "log_webshell") {
        v.push(
            wrap()
                .child(
                    p.act("lg-approve", Act::Add, icons::CHECK, "Approve all pages")
                        .tooltip(
                            "Every script page that answered in this read becomes a known page",
                        )
                        .on_click(p.send(lg(LgMsg::ApprovePages(id)))),
                )
                .into_any_element(),
        );
    }
    let table = match d.events_view {
        EventsView::Events => Table::new(
            p,
            format!("sec-events:{id}"),
            format!("Security events {}", s.alias),
            vec![
                Column::new("Time"),
                Column::new("Source"),
                Column::new("Event"),
                Column::new("Account"),
                Column::new("Address"),
                Column::new("Line").mono().grow(),
            ],
            read.events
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
                .collect(),
        ),
        view => {
            let by_account = view == EventsView::ByAccount;
            let (word, short, first, last) = if by_account {
                ("account", "acct", "Account", "Addresses")
            } else {
                ("address", "addr", "Address", "Accounts")
            };
            Table::new(
                p,
                format!("sec-events-{short}:{id}"),
                format!("Logins by {word} {}", s.alias),
                vec![
                    Column::new(first),
                    Column::new("Failed"),
                    Column::new("Succeeded"),
                    Column::new(last),
                ],
                event_summary(&read.events, by_account)
                    .into_iter()
                    .map(|(k, f, ok, n)| vec![k, f.to_string(), ok.to_string(), n.to_string()])
                    .collect(),
            )
        }
    };
    v.push(
        div()
            .flex_1()
            .min_h_0()
            .child(table.kind(Kind::Fill).paged(p))
            .into_any_element(),
    );
    v
}
