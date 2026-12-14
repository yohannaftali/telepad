//! Certificates page (#233, #234): every TLS certificate the hosts serve
//! and keep, with kind, expiry and checks; and the host page section.

use eframe::egui::{self, RichText};
use telepad_app::security::{CERT_EXPECTED, CERT_WATCH, Job, ScMsg, SecModel};
use telepad_app::{Drafts, HostState, Model, Msg};
use telepad_core::certs::{Cert, Mark, Row};
use telepad_core::config::Access;
use telepad_core::security::Severity;

use crate::icons::{self, label as il};
use crate::table::{self, Col, Ev, Kind, Spec};
use crate::widgets::*;

pub const ICON: &str = icons::LOCK;

fn send(out: &mut Vec<Msg>, m: ScMsg) {
    out.push(Msg::Security(m));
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

/// (alias, cert, row) of every host, worst first.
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

fn mark_items(ui: &mut egui::Ui, alias: &str, c: &Cert, r: &Row, out: &mut Vec<Msg>) {
    let key = c.key();
    let accept = |check: &str, note: &str| ScMsg::Accept {
        alias: alias.into(),
        check: check.into(),
        key: key.clone(),
        note: note.into(),
    };
    let clear = |check: &str| ScMsg::Unaccept {
        alias: alias.into(),
        check: check.into(),
        key: key.clone(),
    };
    match r.mark {
        Mark::Expected => {
            if ui.button("Clear the expected mark").clicked() {
                send(out, clear(CERT_EXPECTED));
                ui.close();
            }
        }
        Mark::Watch => {
            if ui.button("Stop watching").clicked() {
                send(out, clear(CERT_WATCH));
                ui.close();
            }
        }
        Mark::None => {
            if ui
                .button(il(icons::CHECK, "Mark expected"))
                .on_hover_text("Known and fine: this row never flags")
                .clicked()
            {
                send(out, accept(CERT_EXPECTED, "certificate marked expected"));
                ui.close();
            }
            if c.kind().quiet()
                && ui
                    .button(il(icons::EYE, "Watch"))
                    .on_hover_text("Flag this self-signed / private-CA certificate like any other")
                    .clicked()
            {
                send(out, accept(CERT_WATCH, "certificate watched"));
                ui.close();
            }
        }
    }
    if ui.button(il(icons::DESKTOP, "Open host")).clicked() {
        out.push(Msg::SelectAlias(alias.into()));
        ui.close();
    }
}

/// The certificate table (all hosts, or one host on its page).
fn table_of(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, only: Option<&str>, out: &mut Vec<Msg>) {
    let now = m.security.clock;
    let list = rows(m, d.security.cert_all || only.is_some(), only);
    let cols = [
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
                checks = format!(
                    "served on {}{}{}",
                    r.served.join(", "),
                    if checks.is_empty() { "" } else { "; " },
                    checks
                );
            }
            vec![
                a.to_string(),
                match r.mark {
                    Mark::Expected => format!("{} · expected", r.severity.title()),
                    Mark::Watch => format!("{} · watched", r.severity.title()),
                    Mark::None => r.severity.title().into(),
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
    let title = match only {
        Some(a) => format!("Certificates {a}"),
        None => "Certificates".into(),
    };
    let key = format!("certs:{}", only.unwrap_or(""));
    let spec = Spec::new(("certs", only.unwrap_or("")), &title, &cols).kind(if only.is_some() {
        Kind::Simple
    } else {
        Kind::Paged
    });
    if list.is_empty() {
        ui.label(
            RichText::new(if only.map_or(m.security.certs.is_empty(), |a| !m.security.certs.contains_key(a)) {
                "No certificate reads yet: they come with each host's slow read (every 6 hours), or Read now on a host."
            } else if d.security.cert_all {
                "No certificates found."
            } else {
                "Nothing needs a look. Show all lists every certificate."
            })
            .weak(),
        );
    }
    let st = table::state(d, key);
    let o = table::show(ui, &spec, st, &cells, |ui, ev| match ev {
        Ev::Cell { row, col } => match col {
            1 => {
                ui.colored_label(super::security::color(list[row].2.severity), &cells[row][1]);
            }
            8 => {
                let d = list[row].1.days_left(now).unwrap_or(i64::MAX);
                let s = &cells[row][8];
                if d < 0 || d <= m.security.cert_settings.fail_days {
                    ui.colored_label(usage_color(95.0), s);
                } else if d <= m.security.cert_settings.warn_days {
                    ui.colored_label(usage_color(80.0), s);
                } else {
                    table::text(ui, s);
                }
            }
            c => table::text(ui, &cells[row][c]),
        },
        Ev::Menu { row, .. } => {
            let (a, c, r) = list[row];
            mark_items(ui, a, c, r, out);
        }
        Ev::HeaderMenu => {}
    });
    if let Some((r, _)) = o.double_clicked
        && only.is_none()
    {
        out.push(Msg::SelectAlias(list[r].0.to_string()));
    }
    out.extend(o.msgs);
}

pub fn certs_page(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    ui.label(
        RichText::new(
            "TLS certificates the hosts serve (local ports with SNI and STARTTLS, container ports) and keep \
             in files (Let's Encrypt, acme.sh, mail suites, Nginx Proxy Manager). Read-only, with each host's \
             slow read. Right-click a row: Mark expected, Watch, Open host.",
        )
        .weak(),
    );
    let cs = m.security.cert_settings;
    let form = d.security.cert_form.get_or_insert_with(|| {
        [
            cs.le_warn_days.to_string(),
            cs.warn_days.to_string(),
            cs.fail_days.to_string(),
        ]
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut d.security.cert_all, "Show all");
        ui.separator();
        ui.label("Warn at days left: Let's Encrypt");
        ui.add(egui::TextEdit::singleline(&mut form[0]).desired_width(40.0));
        ui.label("others");
        ui.add(egui::TextEdit::singleline(&mut form[1]).desired_width(40.0));
        ui.label("Fail at");
        ui.add(egui::TextEdit::singleline(&mut form[2]).desired_width(40.0));
        if act_button(ui, true, Act::Edit, &il(icons::CHECK, "Save")).clicked() {
            send(out, ScMsg::CertSettingsSave);
        }
    });
    if let Some(e) = &d.security.cert_error {
        ui.colored_label(usage_color(95.0), il(icons::WARNING, e));
    }
    ui.add_space(4.0);
    table_of(ui, m, d, None, out);
}

/// The Certificates section of a host page.
pub fn host_section(
    ui: &mut egui::Ui,
    m: &Model,
    d: &mut Drafts,
    h: &HostState,
    out: &mut Vec<Msg>,
) {
    let alias = h.entry.alias.clone();
    let s: &SecModel = &m.security;
    let running = s
        .host(&alias)
        .is_some_and(|x| x.running.contains(&Job::Certs));
    ui.horizontal_wrapped(|ui| {
        match s.certs.get(&alias) {
            Some((r, at)) => {
                ui.label(format!(
                    "{} certificates · read {}",
                    r.certs.len(),
                    telepad_core::history::format_utc(*at)
                ));
                if r.no_openssl {
                    ui.colored_label(usage_color(80.0), "openssl is not installed on this host");
                }
                if !r.noaccess.is_empty() {
                    ui.colored_label(
                        usage_color(80.0),
                        format!("not readable: {}", r.noaccess.join(", ")),
                    )
                    .on_hover_text(
                        "Set up security read access (Security page) to read them as root",
                    );
                }
            }
            None => {
                ui.label(RichText::new("Not read yet (with the slow read, every 6 hours)").weak());
            }
        }
        if ui
            .add_enabled(
                h.entry.access == Access::Ssh && !running,
                egui::Button::new(il(icons::REFRESH, "Read now")),
            )
            .clicked()
        {
            send(
                out,
                ScMsg::RunJob {
                    alias: alias.clone(),
                    job: Job::Certs,
                },
            );
        }
        if running {
            ui.spinner();
        }
        if ui.button(il(ICON, "Certificates page")).clicked() {
            send(out, ScMsg::CertOpen);
        }
    });
    if s.certs.contains_key(&alias) {
        table_of(ui, m, d, Some(&alias), out);
    }
    let o = s.cert_opts.get(&alias).cloned().unwrap_or_default();
    let f = d
        .security
        .cert_host
        .entry(alias.clone())
        .or_insert_with(|| {
            [
                o.ports
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
                o.names.join(" "),
                o.paths.join("\n"),
            ]
        });
    egui::CollapsingHeader::new("Extra ports, names and certificate files")
        .id_salt(("cert-host", &alias))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Ports");
                ui.add(
                    egui::TextEdit::singleline(&mut f[0])
                        .hint_text("8443 10443")
                        .desired_width(140.0),
                );
                ui.label("SNI names");
                ui.add(
                    egui::TextEdit::singleline(&mut f[1])
                        .hint_text("portal.example.com")
                        .desired_width(260.0),
                );
            });
            ui.label("Certificate files (one absolute path or glob per line)");
            ui.add(
                egui::TextEdit::multiline(&mut f[2])
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if act_button(ui, true, Act::Edit, &il(icons::CHECK, "Save and read")).clicked() {
                send(out, ScMsg::CertHostSave(alias.clone()));
            }
            if let Some((a, e)) = &d.security.cert_host_error
                && *a == alias
            {
                ui.colored_label(usage_color(95.0), e);
            }
        });
}
