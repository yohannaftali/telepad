//! Update Strategy page (#122): pause, and what Telepad checks by itself and
//! how often. The form is a draft; Save sends it to `update()`.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::{HostState, Model, Msg};
use telepad_core::strategy::{Check, Strategy, human_secs};

use crate::hosts::{ago, status_dot};
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Table};
use crate::theme::pal;
use crate::ui::{Act, P, section, wrap};

/// Units offered next to an interval: (label, seconds).
const UNITS: [(&str, u32); 4] = [("s", 1), ("min", 60), ("h", 3600), ("d", 86400)];

pub fn page(p: &P<'_>) -> AnyElement {
    let (m, d) = (p.m, &p.d.strategy);
    let changed = d.changed(&m.strategy);
    let defaults = Strategy {
        paused: m.strategy.paused,
        ..Default::default()
    };
    div()
        .id("strategy-page")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .pr_2()
        .child(p.note(
            "What Telepad checks by itself and how often. It only reads: it never runs apt-get \
             update or anything else that changes a host — pending updates come from the host's \
             own package lists. Refresh all and a host's Refresh read everything now, also while \
             paused or with a check turned off.",
        ))
        .child(pause_row(p))
        .child(checks(p, &d.form))
        .children(d.error.as_ref().map(|e| p.red(e.clone())))
        .child(
            wrap()
                .child(
                    p.act("st-save", Act::Edit, icons::CHECK, "Save")
                        .tooltip("Applies from the next round, no restart needed")
                        .disabled(!changed)
                        .on_click(p.send(Msg::StrategySave)),
                )
                .child(
                    p.button("st-revert", icons::UNDO, "Revert")
                        .tooltip("Back to what is saved")
                        .disabled(!changed)
                        .on_click(p.send(Msg::StrategyOpen)),
                )
                .child(
                    p.button("st-defaults", icons::REFRESH, "Reset to defaults")
                        .tooltip(
                            "Ping 30 s, live 1 min, network & updates 6 h, system info 1 d, SSH \
                             retry 10 min (Save to keep)",
                        )
                        .disabled(d.form == defaults)
                        .on_click(p.send(Msg::StrategyReset)),
                ),
        )
        .when(!m.strategy_ok, |d| {
            d.child(p.red("update.db could not be opened: changes last until Telepad closes."))
        })
        .child(p.note(status_line(m)).text_size(px(12.)))
        .child(section(p, icons::DESKTOP, "Hosts"))
        .children(hosts(p))
        .into_any_element()
}

fn pause_row(p: &P<'_>) -> Div {
    if p.m.strategy.paused {
        return wrap()
            .child(
                label(icons::PAUSE, paused_text(p.m))
                    .text_color(rgb(pal(p.cx).amber))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                p.act("st-resume", Act::Add, icons::PLAY, "Resume")
                    .on_click(p.send(Msg::SetPaused(false))),
            );
    }
    wrap()
        .child(label(icons::CLOCK, "Automatic checks are running."))
        .child(
            p.button("st-pause", icons::PAUSE, "Pause all")
                .tooltip("Stop every automatic check (SSH and ping) until Resume")
                .on_click(p.send(Msg::SetPaused(true))),
        )
}

/// "Paused 12m — nothing runs by itself".
pub fn paused_text(m: &Model) -> String {
    let since = m.paused_at.map_or(String::new(), |t| {
        let s = t.elapsed().as_secs();
        match s {
            0..60 => format!(" {s}s"),
            60..3600 => format!(" {}m", s / 60),
            _ => format!(" {}h {}m", s / 3600, s % 3600 / 60),
        }
    });
    format!("Paused{since} — nothing runs by itself")
}

/// One row per check: on, what it reads, how often.
fn checks(p: &P<'_>, form: &Strategy) -> Div {
    let t = p.cx.theme();
    let col = |w: f32| div().w(px(w)).flex_none();
    let head = div()
        .flex()
        .gap_3()
        .px_2()
        .py_1()
        .bg(t.table_head)
        .text_color(t.table_head_foreground)
        .font_weight(FontWeight::SEMIBOLD)
        .child(col(30.).child("On"))
        .child(col(150.).child("Check"))
        .child(div().flex_1().child("Reads"))
        .child(col(170.).child("Every"))
        .child(col(130.).child("Allowed"));
    div()
        .flex()
        .flex_none()
        .flex_col()
        .border_1()
        .border_color(t.border)
        .child(head)
        .children(Check::ALL.into_iter().enumerate().map(|(n, c)| {
            let (on, secs) = value(form, c);
            let (lo, hi) = c.range();
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_2()
                .py_1()
                .when(n % 2 == 1, |d| d.bg(t.table_even))
                .child(col(30.).children(on.map(|on| {
                    Checkbox::new(("check", n))
                        .accessibility_label(c.title())
                        .checked(on)
                        .on_click(p.edit(move |d, on: &bool| {
                            if let (Some(to), _) = slot(&mut d.strategy.form, c) {
                                *to = *on;
                            }
                        }))
                })))
                .child(col(150.).font_weight(FontWeight::SEMIBOLD).child(c.title()))
                .child(div().flex_1().min_w_0().child(p.note(reads(c))))
                .child(if on.unwrap_or(true) {
                    col(170.).child(every(p, n, c, secs))
                } else {
                    col(170.).child(p.note("off"))
                })
                .child(col(130.).child(p.note(format!("{} – {}", human_secs(lo), human_secs(hi)))))
        }))
}

fn slot(form: &mut Strategy, c: Check) -> (Option<&mut bool>, &mut u32) {
    match c {
        Check::Ping => (Some(&mut form.ping.on), &mut form.ping.secs),
        Check::Live => (Some(&mut form.live.on), &mut form.live.secs),
        Check::Slow => (Some(&mut form.slow.on), &mut form.slow.secs),
        Check::Static => (Some(&mut form.static_info.on), &mut form.static_info.secs),
        Check::SshRetry => (None, &mut form.ssh_retry),
    }
}

fn value(form: &Strategy, c: Check) -> (Option<bool>, u32) {
    let mut f = form.clone();
    let (on, secs) = slot(&mut f, c);
    (on.map(|b| *b), *secs)
}

fn reads(c: Check) -> &'static str {
    match c {
        Check::Ping => "Host up or down, without SSH (RDP-only hosts: ping + port probe)",
        Check::Live => "CPU, memory, disks, sensors, Docker, Kubernetes / Swarm",
        Check::Slow => "IP addresses, listening ports, pending updates, reboot needed",
        Check::Static => "Hostname, OS release, kernel, architecture, CPU model",
        Check::SshRetry => {
            "Down hosts (no ping, SSH port closed) are only checked; SSH again after"
        }
    }
}

/// The largest unit that divides `secs`.
fn unit_of(secs: u32) -> (&'static str, u32) {
    UNITS
        .into_iter()
        .rev()
        .find(|(_, u)| secs >= *u && secs.is_multiple_of(*u))
        .unwrap_or(UNITS[0])
}

/// Number and unit.
fn every(p: &P<'_>, n: usize, c: Check, secs: u32) -> Div {
    let (name, unit) = unit_of(secs);
    let count = secs / unit;
    let units = UNITS
        .into_iter()
        .map(|(text, u)| {
            Item::edit(p, text, u == unit, move |d| {
                *slot(&mut d.strategy.form, c).1 = count.saturating_mul(u);
            })
        })
        .collect();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div().w(px(76.)).child(
                p.field(("every", n), &count.to_string(), move |d, t| {
                    // Not a number: the field shows the old one again.
                    if let Ok(v) = t.trim().parse::<u32>() {
                        let v = v.clamp(1, 9999);
                        *slot(&mut d.strategy.form, c).1 = v.saturating_mul(unit);
                    }
                })
                .lazy(),
            ),
        )
        .child(p.choice(("unit", n), name, units))
}

fn status_line(m: &Model) -> String {
    let ping = match m.last_ping {
        _ if !m.strategy.ping.on => "ping check off".to_string(),
        Some(t) => format!("last ping round {}", ago(Some(t))),
        None => "no ping round yet".to_string(),
    };
    let live = match m.last_refresh {
        _ if !m.strategy.live.on => "live metrics off".to_string(),
        Some(t) => format!("last live round {}", ago(Some(t))),
        None => "no live round yet".to_string(),
    };
    format!("{live} · {ping} · saved in update.db next to telepad.db")
}

fn ping(h: &HostState) -> String {
    match h.ping {
        Some(Some(ms)) => format!("{ms:.0} ms"),
        Some(None) if h.port_open => "no reply, SSH port open".into(),
        Some(None) => "no reply".into(),
        None => String::new(),
    }
}

/// Every monitored host: paused or not, last checked, ping; Pause / Resume
/// and Refresh one by one or for the listed hosts.
fn hosts(p: &P<'_>) -> Vec<AnyElement> {
    let m = p.m;
    let filter = &p.d.strategy.host_filter;
    let listed: Rc<Vec<usize>> = Rc::new(
        (0..m.hosts.len())
            .filter(|&i| !m.hosts[i].entry.unmonitored)
            .filter(|&i| telepad_app::matches_filter(filter.trim(), &m.hosts[i]))
            .collect(),
    );
    let bulk = |paused: bool| {
        let aliases: Vec<String> = listed
            .iter()
            .map(|&i| &m.hosts[i])
            .filter(|h| m.host_paused(h) != paused)
            .map(|h| h.entry.alias.clone())
            .collect();
        let (glyph, word) = if paused {
            (icons::PAUSE, "Pause")
        } else {
            (icons::PLAY, "Resume")
        };
        p.button(word, glyph, &format!("{word} {} listed", aliases.len()))
            .disabled(aliases.is_empty())
            .on_click(p.send(Msg::PauseHosts { aliases, paused }))
    };
    let bar = wrap()
        .child(
            div().w(px(220.)).child(
                p.field("st-filter", filter, |d, t| d.strategy.host_filter = t)
                    .placeholder("Search host, IP, OS"),
            ),
        )
        .child(bulk(true))
        .child(bulk(false))
        .child(p.note(format!("{} paused", m.paused_hosts.len())));
    let cells = listed
        .iter()
        .map(|&i| {
            let h = &m.hosts[i];
            vec![
                if h.error.is_some() { "down" } else { "up" }.to_string(),
                h.entry.alias.clone(),
                ago(h.updated),
                ping(h),
                if m.host_paused(h) { "yes" } else { "no" }.to_string(),
                String::new(),
            ]
        })
        .collect();
    let empty = listed
        .is_empty()
        .then(|| p.note("No matching monitored hosts").into_any_element());
    let table = Table::new(
        p,
        "strategy-hosts",
        "Update Strategy hosts",
        vec![
            Col::action("", 30.),
            Col::new("Host").keep(),
            Col::new("Updated").beside(70.),
            Col::new("Ping"),
            Col::new("Paused"),
            Col::action("", 230.),
        ],
        cells,
    )
    .row_h(30.)
    .cell(move |row, col, p| {
        let i = *listed.get(row)?;
        let h = p.m.hosts.get(i)?;
        let paused = p.m.host_paused(h);
        Some(match col {
            0 => status_dot(p, h).into_any_element(),
            1 => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(h.entry.alias.clone())
                .into_any_element(),
            2 if paused => label(icons::PAUSE, format!("paused · {}", ago(h.updated)))
                .text_color(rgb(pal(p.cx).amber))
                .into_any_element(),
            5 => {
                let (glyph, text) = if paused {
                    (icons::PLAY, "Resume")
                } else {
                    (icons::PAUSE, "Pause")
                };
                let msg = Msg::PauseHosts {
                    aliases: vec![h.entry.alias.clone()],
                    paused: !paused,
                };
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        p.button(("pause", row), glyph, text)
                            .compact()
                            .h(px(24.))
                            .on_click(p.send(msg)),
                    )
                    .child(
                        p.button(("refresh", row), icons::REFRESH, "Refresh")
                            .compact()
                            .h(px(24.))
                            .disabled(h.loading)
                            .on_click(p.send(Msg::Refresh(i))),
                    )
                    .when(h.loading, |d| d.child(Spinner::new()))
                    .into_any_element()
            }
            _ => return None,
        })
    });
    let mut v = vec![
        p.note(
            "A paused host is not checked by itself (no SSH, no ping) and Refresh all skips it; \
             its own Refresh still reads it.",
        )
        .into_any_element(),
        bar.into_any_element(),
        table.into_any_element(),
    ];
    v.extend(empty);
    v
}

#[cfg(test)]
mod tests {
    use super::unit_of;

    #[test]
    fn an_interval_shows_in_its_largest_unit() {
        assert_eq!(unit_of(30), ("s", 1));
        assert_eq!(unit_of(90), ("s", 1));
        assert_eq!(unit_of(600), ("min", 60));
        assert_eq!(unit_of(21_600), ("h", 3600));
        assert_eq!(unit_of(86_400), ("d", 86400));
    }
}
