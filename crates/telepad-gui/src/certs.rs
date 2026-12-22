//! Certificates page (#233, #234): every TLS certificate the hosts serve and
//! keep, with kind, expiry and checks; and the section of a host page.

use std::rc::Rc;

use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::security::{CERT_EXPECTED, CERT_WATCH, Job, ScMsg, SecDraft};
use telepad_app::{HostState, Model, Msg};
use telepad_core::certs::{Cert, Mark, Row};
use telepad_core::config::Access;
use telepad_core::security::Severity;

use crate::icons;
use crate::menu::Item;
use crate::security::color;
use crate::table::{Col, Table};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Fold, P, wrap};

fn sc(m: ScMsg) -> Msg {
    Msg::Security(m)
}

fn date(t: Option<i64>) -> String {
    t.map(|t| {
        telepad_core::history::format_utc(t)
            .chars()
            .take(10)
            .collect()
    })
    .unwrap_or_default()
}

/// (alias, certificate, row) of every host, worst first.
fn rows<'a>(m: &'a Model, all: bool, only: Option<&str>) -> Vec<(&'a str, &'a Cert, &'a Row)> {
    let mut v = Vec::new();
    for h in &m.hosts {
        let a = h.entry.alias.as_str();
        if only.is_some_and(|o| o != a) {
            continue;
        }
        let (Some((read, _)), Some(rs)) = (m.security.certs.get(a), m.security.cert_rows.get(a))
        else {
            continue;
        };
        for r in rs {
            if all || r.severity >= Severity::Warn {
                v.push((a, &read.certs[r.index], r));
            }
        }
    }
    v.sort_by(|a, b| {
        b.2.severity
            .cmp(&a.2.severity)
            .then(a.1.not_after.cmp(&b.1.not_after))
    });
    v
}

/// What a right-click on a certificate offers.
fn mark_items(p: &P<'_>, alias: &str, c: &Cert, mark: Mark) -> Vec<Item> {
    let key = c.key();
    let accept = |check: &str, note: &str| {
        sc(ScMsg::Accept {
            alias: alias.into(),
            check: check.into(),
            key: key.clone(),
            note: note.into(),
        })
    };
    let clear = |check: &str| {
        sc(ScMsg::Unaccept {
            alias: alias.into(),
            check: check.into(),
            key: key.clone(),
        })
    };
    let mut v = match mark {
        Mark::Expected => vec![Item::new(
            p,
            icons::X,
            "Clear the expected mark",
            clear(CERT_EXPECTED),
        )],
        Mark::Watch => vec![Item::new(p, icons::X, "Stop watching", clear(CERT_WATCH))],
        Mark::None => {
            let mut v = vec![Item::new(
                p,
                icons::CHECK,
                "Mark expected",
                accept(CERT_EXPECTED, "certificate marked expected"),
            )];
            if c.kind().quiet() {
                v.push(Item::new(
                    p,
                    icons::EYE,
                    "Watch",
                    accept(CERT_WATCH, "certificate watched"),
                ));
            }
            v
        }
    };
    v.push(Item::new(
        p,
        icons::DESKTOP,
        "Open host",
        Msg::SelectAlias(alias.into()),
    ));
    v
}

/// The certificates of all hosts, or of one host on its page; with a word
/// when there is nothing to list.
fn table(p: &P<'_>, only: Option<&str>) -> (Option<Div>, Table) {
    let (m, d) = (p.m, p.d);
    let now = m.security.clock;
    let list = rows(m, d.security.cert_all || only.is_some(), only);
    let cols = vec![
        Col::new("Host"),
        Col::new("Status"),
        Col::new("Where"),
        Col::new("Name"),
        Col::new("Subject / SANs"),
        Col::new("Kind"),
        Col::new("Issuer"),
        Col::new("Expires"),
        Col::new("Days left"),
        Col::new("Checks"),
    ];
    let cells: Vec<Vec<String>> = list
        .iter()
        .map(|(a, c, r)| {
            let mut checks = r.checks.join("; ");
            if !r.served.is_empty() {
                let gap = if checks.is_empty() { "" } else { "; " };
                checks = format!("served on {}{gap}{checks}", r.served.join(", "));
            }
            let status = r.severity.title();
            vec![
                a.to_string(),
                match r.mark {
                    Mark::Expected => format!("{status} · expected"),
                    Mark::Watch => format!("{status} · watched"),
                    Mark::None => status.into(),
                },
                c.place_text(),
                if c.sni.is_empty() {
                    "(default)".into()
                } else {
                    c.sni.clone()
                },
                if !c.sans.is_empty() {
                    c.sans.join(", ")
                } else if !c.cn().is_empty() {
                    c.cn()
                } else {
                    c.subject.clone()
                },
                c.kind().title(),
                c.issuer.clone(),
                date(c.not_after),
                c.days_left(now).map(|d| d.to_string()).unwrap_or_default(),
                checks,
            ]
        })
        .collect();
    let read = only.map_or(!m.security.certs.is_empty(), |a| {
        m.security.certs.contains_key(a)
    });
    let empty = list.is_empty().then(|| {
        p.note(if !read {
            "No certificate reads yet: they come with each host's slow read (every 6 hours), or \
             Read now on a host."
        } else if d.security.cert_all {
            "No certificates found."
        } else {
            "Nothing needs a look. Show all lists every certificate."
        })
    });
    let (status, days): (Vec<_>, Vec<_>) = list
        .iter()
        .map(|(_, c, r)| (r.severity, c.days_left(now).unwrap_or(i64::MAX)))
        .unzip();
    let of: Vec<(String, Cert, Mark)> = list
        .iter()
        .map(|(a, c, r)| (a.to_string(), (*c).clone(), r.mark))
        .collect();
    let (of, text) = (Rc::new(of), Rc::new(cells.clone()));
    let limits = m.security.cert_settings;
    let hosts = of.clone();
    let t = Table::new(
        p,
        format!("certs:{}", only.unwrap_or("")),
        match only {
            Some(a) => format!("Certificates {a}"),
            None => "Certificates".into(),
        },
        cols,
        cells,
    )
    .cell(move |row, col, p| {
        let t = text.get(row)?.get(col)?.clone();
        let c = pal(p.cx);
        let color = match col {
            1 => color(p, status[row]),
            8 if days[row] <= limits.fail_days.max(0) => c.danger.into(),
            8 if days[row] <= limits.warn_days => c.warning.into(),
            _ => return None,
        };
        Some(
            div()
                .truncate()
                .text_color(color)
                .child(t)
                .into_any_element(),
        )
    })
    .menu(move |row, _, p| {
        of.get(row)
            .map(|(a, c, mark)| mark_items(p, a, c, *mark))
            .unwrap_or_default()
    });
    let t = match only {
        Some(_) => t,
        None => t
            .paged(p)
            .on_double(move |row, _, _| Some(Msg::SelectAlias(hosts.get(row)?.0.clone()))),
    };
    (empty, t)
}

/// The Certificates page.
pub fn page(p: &P<'_>) -> AnyElement {
    let s = &p.d.security;
    let cs = p.m.security.cert_settings;
    let saved = [
        cs.le_warn_days.to_string(),
        cs.warn_days.to_string(),
        cs.fail_days.to_string(),
    ];
    let now = s.cert_form.clone().unwrap_or_else(|| saved.clone());
    let days = |n: usize| {
        let saved = saved.clone();
        div()
            .w(px(56.))
            .child(p.field(("cert-days", n), &now[n], move |d, text| {
                d.security.cert_form.get_or_insert(saved.clone())[n] = text
            }))
    };
    let (empty, table) = table(p, None);
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(p.note(
            "TLS certificates the hosts serve (local ports with SNI and STARTTLS, container \
             ports) and keep in files (Let's Encrypt, acme.sh, mail suites, Nginx Proxy \
             Manager). Read-only, with each host's slow read. Right-click a row: Mark expected, \
             Watch, Open host.",
        ))
        .child(
            wrap()
                .child(
                    Checkbox::new("cert-all")
                        .label("Show all")
                        .checked(s.cert_all)
                        .on_click(p.edit(|d, on: &bool| d.security.cert_all = *on)),
                )
                .child("Warn at days left: Let's Encrypt")
                .child(days(0))
                .child("others")
                .child(days(1))
                .child("Fail at")
                .child(days(2))
                .child({
                    // Save reads the draft: fill it when nothing was typed.
                    let (core, saved) = (p.core.clone(), saved.clone());
                    p.act("save", Act::Edit, icons::CHECK, "Save")
                        .on_click(move |_, _, cx| {
                            core.update(cx, |c, cx| {
                                let d = &mut c.state.drafts.security;
                                d.cert_form.get_or_insert(saved.clone());
                                c.send(sc(ScMsg::CertSettingsSave), cx);
                            });
                        })
                }),
        )
        .children(s.cert_error.as_ref().map(|e| p.danger(e.clone())))
        .children(empty)
        .child(div().flex_1().min_h_0().child(table))
        .into_any_element()
}

/// The extra ports, names and files of a host, as its form shows them.
fn host_form(m: &Model, d: &SecDraft, alias: &str) -> [String; 3] {
    d.cert_host.get(alias).cloned().unwrap_or_else(|| {
        let o = m.security.cert_opts.get(alias).cloned().unwrap_or_default();
        [
            o.ports
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(" "),
            o.names.join(" "),
            o.paths.join("\n"),
        ]
    })
}

/// The Certificates section of a host page.
pub fn host_section(p: &P<'_>, h: &HostState) -> Vec<AnyElement> {
    let alias = &h.entry.alias;
    let s = &p.m.security;
    let running = s
        .host(alias)
        .is_some_and(|x| x.running.contains(&Job::Certs));
    let mut line = wrap();
    line = match s.certs.get(alias.as_str()) {
        Some((r, at)) => line
            .child(format!(
                "{} certificates · read {}",
                r.certs.len(),
                telepad_core::history::format_utc(*at)
            ))
            .when(r.no_openssl, |d| {
                d.child(p.warning("openssl is not installed on this host"))
            })
            .when(!r.noaccess.is_empty(), |d| {
                d.child(p.warning(format!(
                    "not readable: {} (Set up security read access on the Security page reads \
                     them as root)",
                    r.noaccess.join(", ")
                )))
            }),
        None => line.child(p.note("Not read yet (with the slow read, every 6 hours)")),
    };
    line = line
        .child(
            p.button("certs-read", icons::REFRESH, "Read now")
                .disabled(h.entry.access != Access::Ssh || running)
                .on_click(p.send(sc(ScMsg::RunJob {
                    alias: alias.to_string(),
                    job: Job::Certs,
                }))),
        )
        .when(running, |d| d.child(Spinner::new()))
        .child(
            p.button("certs-page", icons::CERTIFICATE, "Certificates page")
                .on_click(p.send(sc(ScMsg::CertOpen))),
        );
    let mut v = vec![line.into_any_element()];
    if s.certs.contains_key(alias.as_str()) {
        let (empty, table) = table(p, Some(alias));
        v.extend(empty.map(IntoElement::into_any_element));
        v.push(table.into_any_element());
    }
    let now = host_form(p.m, &p.d.security, alias);
    let field = |n: usize| {
        let (alias, first) = (alias.clone(), now.clone());
        p.field(("cert-host", n), &now[n], move |d, text| {
            let f = d.security.cert_host.entry(alias.to_string());
            f.or_insert_with(|| first.clone())[n] = text;
        })
    };
    let error =
        p.d.security
            .cert_host_error
            .as_ref()
            .filter(|(a, _)| a == alias)
            .map(|(_, e)| p.danger(e.clone()));
    let (core, first, name) = (p.core.clone(), now.clone(), alias.clone());
    v.push(
        Fold::new("cert-extra", false, |_| {
            "Extra ports, names and certificate files".into_any_element()
        })
        .child(
            wrap()
                .child("Ports")
                .child(div().w(px(150.)).child(field(0).placeholder("8443 10443")))
                .child("SNI names")
                .child(
                    div()
                        .w(px(270.))
                        .child(field(1).placeholder("portal.example.com")),
                ),
        )
        .child("Certificate files (one absolute path or glob per line)")
        .child(field(2).rows(2))
        .child(
            wrap().child(
                p.act("certs-save", Act::Edit, icons::CHECK, "Save and read")
                    .on_click(move |_, _, cx| {
                        core.update(cx, |c, cx| {
                            let forms = &mut c.state.drafts.security.cert_host;
                            forms
                                .entry(name.to_string())
                                .or_insert_with(|| first.clone());
                            c.send(sc(ScMsg::CertHostSave(name.to_string())), cx);
                        });
                    }),
            ),
        )
        .children(error)
        .into_any_element(),
    );
    v
}
