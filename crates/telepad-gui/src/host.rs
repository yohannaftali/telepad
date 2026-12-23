//! A host's page and My Computer (#129): buttons, system, maintenance,
//! usage, disks, network, sensors, graphics, Docker, cluster, ports and
//! installed applications.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::db::DbMsg;
use telepad_app::files::FmMsg;
use telepad_app::local::LcMsg;
use telepad_app::local::features::FtMsg;
use telepad_app::security::ScMsg;
use telepad_app::{HostState, Msg, Seen};
use telepad_core::config::Access;
use telepad_core::db::detect::DbTarget;
use telepad_core::features::{Feature, FeatureState};
use telepad_core::model::{
    App, BmcError, HostReport, Security, Sensor, SensorKind, human_kb, human_uptime,
};

use crate::hosts::{ago, bar, flag_chips, os_logo, status_dot};
use crate::icons::{self, icon, label};
use crate::menu::Item;
use crate::table::{Col, Table};
use crate::theme::pal;
use crate::turn::{Fan, Spinner};
use crate::ui::{Act, Dialog, P, copies, facts, section, tool, wrap};
use crate::{cluster, docker};

fn seen(t: Option<Seen>) -> String {
    match t {
        // Same words as `ago`; the time may lie before this run.
        Some(t) => {
            let now = crate::clock::now();
            let age = t.age(now);
            now.checked_sub(age).map_or_else(
                || format!("{}d ago", age.as_secs() / 86400),
                |t| ago(Some(t)),
            )
        }
        None => "never".into(),
    }
}

fn updated(p: &P<'_>, h: &HostState) -> Div {
    let took = h.elapsed.map_or(String::new(), |e| {
        format!(" · took {:.1}s", e.as_secs_f32())
    });
    p.note(format!("updated {}{took}", ago(h.updated)))
}

fn page(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1p5()
        .pr_2()
}

fn title(p: &P<'_>, h: &HostState, name: &str) -> Div {
    wrap()
        .child(status_dot(p, h))
        .child(os_logo(p, h, 26.))
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.to_string()),
        )
}

fn db_buttons(p: &P<'_>, dbs: Vec<DbTarget>, tip: &'static str) -> Vec<AnyElement> {
    dbs.into_iter()
        .enumerate()
        .map(|(n, t)| {
            let text = format!("Open {} :{}", t.engine.title(), t.port);
            p.button(("open-db", n), icons::DATABASE, &text)
                .tooltip(tip)
                .on_click(p.send(Msg::Db(DbMsg::Open(t))))
                .into_any_element()
        })
        .collect()
}

/// The page of the selected host.
pub fn host_page(p: &P<'_>) -> AnyElement {
    let Some(i) = p.m.selected else {
        return div().into_any_element();
    };
    let Some(h) = p.m.hosts.get(i) else {
        return div().into_any_element();
    };
    let e = &h.entry;
    let ssh = e.access == Access::Ssh;
    let head = title(p, h, &e.alias)
        .child(p.mono(e.target()))
        .when(e.port != e.access.default_port(), |d| {
            d.child(format!("port {}", e.port))
        });
    let mut v = page("host-page").child(head).child(buttons(p, h, i));
    if !e.note.is_empty() {
        v = v.child(div().italic().text_size(px(15.)).child(e.note.clone()));
    }
    if e.unmonitored {
        v = v.child(p.note("Not monitored — enable it in Edit"));
    }
    v = v.child(updated(p, h));
    let small = |d: Div| d.text_size(px(12.));
    if h.shown().is_some() && ssh {
        v = v.child(
            small(p.note(format!(
                "OS and CPU info read {} · addresses, ports and updates read {}",
                seen(h.static_at),
                seen(h.slow_at)
            )))
            .id("read-times")
            .tooltip(|w, cx| {
                Tooltip::new(
                    "Live metrics are read every round; OS / CPU info and addresses, listening \
                     ports and pending updates less often, and kept in update.db across restarts \
                     (Update Strategy in the top-right menu). Refresh reads everything now.",
                )
                .build(w, cx)
            }),
        );
    }
    if let Some(ping) = h.ping {
        let when = ago(h.ping_at);
        v = v.child(small(p.note(match ping {
            Some(ms) => format!("ping {ms:.0} ms · {when}"),
            None if h.port_open => format!("no ping reply, SSH port open · {when}"),
            None => format!("no ping reply · {when}"),
        })));
    }
    if h.report.is_none()
        && let Some(k) = &h.known
    {
        let mut parts = vec![k.os_pretty.clone(), k.kernel.clone()];
        if let Some(n) = k.maintenance.updates {
            parts.push(format!("{n} update(s) pending"));
        }
        parts.retain(|p| !p.is_empty());
        v = v.child(p.note(format!("Last known: {}", parts.join(" · "))));
    }
    if let Some(e) = &h.error {
        v = v.child(p.danger(format!("Last check failed: {e}")));
    }
    if !ssh {
        return v.children(rdp_only(p, h)).into_any_element();
    }
    let Some(r) = &h.report else {
        return v
            .when(h.error.is_none(), |d| d.child("Waiting for first result…"))
            .into_any_element();
    };
    v.children(body(p, h, r, Some(i))).into_any_element()
}

fn buttons(p: &P<'_>, h: &HostState, i: usize) -> Div {
    let e = &h.entry;
    let alias = &e.alias;
    let ssh = e.access == Access::Ssh;
    let paused = p.m.host_paused(h);
    let (glyph, open) = if ssh {
        (icons::TERMINAL, "Open SSH")
    } else {
        (icons::MONITOR, "Open RDP")
    };
    let mut b = wrap().child(
        p.act("open", Act::Caution, glyph, open)
            .on_click(p.send(Msg::Ssh(i))),
    );
    if ssh {
        b = b
            .child(
                p.act("files", Act::Edit, icons::FOLDER, "Open files…")
                    .tooltip("This computer and the host side by side: browse and copy files")
                    .on_click(p.send(Msg::Files(FmMsg::Open(alias.to_string())))),
            )
            .child(
                p.button("copy-ssh", icons::COPY, "Copy ssh command")
                    .on_click(p.send(Msg::CopySsh(i))),
            );
    }
    b = b
        .child(
            p.button("refresh", icons::REFRESH, "Refresh")
                .disabled(h.loading)
                .on_click(p.send(Msg::Refresh(i))),
        )
        .when(h.loading, |d| d.child(Spinner::new()));
    if !e.unmonitored {
        let (glyph, text, tip) = if paused {
            (
                icons::PLAY,
                "Resume updates",
                "Check this host by itself again",
            )
        } else {
            (
                icons::PAUSE,
                "Pause updates",
                "Stop checking this host by itself (no SSH, no ping); Refresh still reads it",
            )
        };
        b = b.child(p.button("pause", glyph, text).tooltip(tip).on_click(p.send(
            Msg::PauseHosts {
                aliases: vec![alias.to_string()],
                paused: !paused,
            },
        )));
    }
    b = b
        .child(
            p.act("edit", Act::Edit, icons::EDIT, "Edit")
                .on_click(p.send(Msg::Edit(i))),
        )
        .child(
            p.button("clone", icons::CLONE, "Clone")
                .tooltip("New host with this User, Port and IdentityFile")
                .on_click(p.send(Msg::Clone(i))),
        )
        .child(
            p.act("delete", Act::Danger, icons::TRASH, "Delete")
                .on_click(p.send(Msg::Delete(i))),
        );
    // Databases on the host itself; container databases are in each
    // container's menu.
    if let Some(r) = &h.report {
        b = b.children(db_buttons(
            p,
            telepad_core::db::detect::host_targets(alias, r),
            "Tables, data and queries through this host's SSH login",
        ));
    }
    if ssh {
        let sm = p.m.security.summary(alias);
        let text = match sm.fail + sm.warn {
            0 => "Security".to_string(),
            n => format!("Security ({n})"),
        };
        b = b
            .child(
                p.button("security", icons::SHIELD, &text)
                    .tooltip("This host's security findings")
                    .on_click(p.send(Msg::Security(ScMsg::OpenHost(alias.to_string())))),
            )
            .child(
                p.button("logins", icons::ROWS, "Log info")
                    .tooltip(
                        "Who logged in over SSH, with which key, from where and when (the host's \
                         systemd journal, read without sudo)",
                    )
                    .on_click(p.send(Msg::Logins(telepad_app::logins::LgMsg::Open(
                        alias.to_string(),
                    )))),
            );
    }
    b
}

/// A Windows host without SSH: only whether it answers.
fn rdp_only(p: &P<'_>, h: &HostState) -> Vec<AnyElement> {
    let c = pal(p.cx);
    let state = match (&h.report, &h.error) {
        (_, Some(e)) => p.danger(e.to_string()),
        (Some(r), None) => {
            let ok = |yes: bool, text: String| {
                p.color(if yes { c.success } else { c.danger }, text)
                    .into_any_element()
            };
            let ping = r.ping_ms.map_or(
                "no reply (ICMP may be blocked by the firewall)".into(),
                |ms| format!("{ms:.0} ms"),
            );
            let port = if r.rdp_open {
                "open"
            } else {
                "closed / filtered"
            };
            facts(vec![
                ("Ping".into(), ok(r.ping_ms.is_some(), ping)),
                (
                    format!("RDP {}", h.entry.port).into(),
                    ok(r.rdp_open, port.into()),
                ),
            ])
        }
        (None, None) => div().child("Checking…"),
    };
    vec![
        section(p, icons::WINDOWS, "Windows (Remote Desktop only)").into_any_element(),
        div()
            .child(
                "This host has no SSH, so there are no metrics. The app checks that the RDP port \
                 accepts connections and opens Remote Desktop (mstsc) on request.",
            )
            .into_any_element(),
        state.into_any_element(),
    ]
}

/// My Computer: this computer, read without SSH; it is not in the inventory.
pub fn local_page(p: &P<'_>) -> AnyElement {
    let h = &p.m.local;
    let mut head = title(p, h, "My Computer");
    let mut dbs = Vec::new();
    if let Some(r) = &h.report {
        if !r.hostname.is_empty() {
            head = head.child(p.mono(r.hostname.clone()));
        }
        head = head.children(flag_chips(p, telepad_app::host_flags(r)));
        dbs = telepad_core::local::db_targets(r);
        dbs.retain(|t| t.container.is_empty());
    }
    let files = Msg::Files(FmMsg::Open(telepad_core::config::LOCAL_ALIAS.to_string()));
    let mut v = page("local-page")
        .child(head)
        .child(
            wrap()
                .child(
                    p.act("open", Act::Caution, icons::TERMINAL, "Open Terminal")
                        .tooltip("A shell of this computer in a new terminal window")
                        .on_click(p.send(Msg::LocalTerminal)),
                )
                .child(
                    p.act("files", Act::Edit, icons::FOLDER, "Open files…")
                        .tooltip(
                            "This computer on both sides: browse folders side by side and copy \
                             between them",
                        )
                        .on_click(p.send(files)),
                )
                .child(
                    p.button("refresh", icons::REFRESH, "Refresh")
                        .disabled(h.loading)
                        .on_click(p.send(Msg::LocalRefresh)),
                )
                .when(h.loading, |d| d.child(Spinner::new()))
                .children(db_buttons(
                    p,
                    dbs,
                    "Tables, data and queries on 127.0.0.1 of this computer",
                )),
        )
        .child(updated(p, h).id("local-updated").tooltip(|w, cx| {
            Tooltip::new(
                "Read while this page is open, at the live interval of Update Strategy (top-right \
                 menu); read-only, without admin rights",
            )
            .build(w, cx)
        }));
    if let Some(e) = &h.error {
        v = v.child(p.danger(format!("Last read failed: {e}")));
    }
    match &h.report {
        Some(r) => v.children(body(p, h, r, None)),
        None => v.when(h.error.is_none(), |d| d.child("Reading this computer…")),
    }
    .into_any_element()
}

/// Everything below the header. `host`: the inventory index, `None` for My
/// Computer (no host actions).
fn body(p: &P<'_>, h: &HostState, r: &HostReport, host: Option<usize>) -> Vec<AnyElement> {
    let alias = h.entry.alias.as_str();
    let mut v: Vec<AnyElement> = Vec::new();
    let mut add = |glyph, title: &str, parts: Vec<AnyElement>| {
        v.push(section(p, glyph, title).into_any_element());
        v.extend(parts);
    };
    add(icons::INFO, "System", vec![system(r).into_any_element()]);
    add(
        icons::WARNING,
        "Maintenance",
        vec![maintenance(p, r).into_any_element()],
    );
    if host.is_some() {
        add(
            icons::SHIELD,
            "Security",
            crate::security::host_section(p, h),
        );
        add(
            icons::CERTIFICATE,
            "Certificates",
            crate::certs::host_section(p, h),
        );
    }
    add(icons::GAUGE, "Usage", vec![usage(p, r).into_any_element()]);
    add(
        icons::DISKS,
        "Disks",
        vec![if r.disks.is_empty() {
            p.note("No disk data").into_any_element()
        } else {
            disks(p, r, alias).into_any_element()
        }],
    );
    add(
        icons::NETWORK,
        "Network",
        vec![network(p, r, alias).into_any_element()],
    );
    // My Computer lists its ports right after the network (#211).
    if host.is_none() {
        add(icons::PLUGS, "Ports in use", ports(p, r, alias));
    }
    add(icons::THERMOMETER, "Sensors", sensors(p, r, host, alias));
    let gpus = r.graphics();
    if !gpus.is_empty() {
        add(
            icons::MONITOR,
            "Graphics",
            vec![graphics(p, &gpus, alias).into_any_element()],
        );
    }
    add(
        icons::CONTAINER,
        "Docker",
        match &r.docker.unavailable {
            Some(why) => vec![p.note(format!("Docker: {why}")).into_any_element()],
            None => {
                let address = if h.entry.hostname.is_empty() {
                    alias
                } else {
                    &h.entry.hostname
                };
                let mut d = vec![docker::summary(p, r, &h.entry.hostname).into_any_element()];
                if r.docker.containers.is_empty() {
                    d.push(p.note("No containers").into_any_element());
                }
                d.extend(docker::stacks(p, r, host, alias, address));
                d
            }
        },
    );
    if let Some(i) = host
        && cluster::has_cluster(r)
    {
        let shown_by = telepad_app::cluster_shown_by(p.m, i)
            .and_then(|j| p.m.hosts.get(j))
            .map(|o| o.entry.alias.as_str());
        add(
            icons::STACK,
            "Cluster",
            cluster::section(p, r, i, alias, shown_by),
        );
    }
    if host.is_some() {
        add(icons::PLUGS, "Ports in use", ports(p, r, alias));
    }
    if let Some(apps) = &r.apps {
        add(
            icons::APP_WINDOW,
            "Installed applications",
            vec![installed(p, apps, alias)],
        );
    }
    if r.features.is_some() || r.features_error.is_some() {
        add(icons::WINDOWS, "Windows features", features(p, r, alias));
    }
    v.push(div().flex_none().h(px(20.)).into_any_element());
    v
}

fn system(r: &HostReport) -> Div {
    let mut rows = vec![
        ("Hostname", Some(r.hostname.clone())),
        ("OS", Some(r.os_pretty.clone())),
        (
            "Type",
            Some(format!("{} {} ({})", r.os_type, r.kernel, r.arch)),
        ),
        ("Uptime", r.uptime_secs.map(human_uptime)),
        ("CPU", r.cpu_text()),
    ];
    if let Some(l) = r.load_avg {
        rows.push((
            "Load avg",
            Some(format!("{:.2}  {:.2}  {:.2}", l[0], l[1], l[2])),
        ));
    }
    facts(
        rows.into_iter()
            .map(|(k, v)| (k.into(), fact(k, v)))
            .collect(),
    )
}

/// One value of the System section on one line, whole in its tooltip; a dash
/// that says why when the host did not report it (#306).
fn fact(name: &'static str, value: Option<String>) -> AnyElement {
    let value = value.filter(|v| !v.trim().is_empty());
    let tip: SharedString = match &value {
        Some(v) => v.clone().into(),
        None => format!("{name}: not reported by this host").into(),
    };
    div()
        .id(name)
        .role(Role::Label)
        .test_support()
        .aria_label(tip.clone())
        .truncate()
        .child(value.unwrap_or_else(|| "—".into()))
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .into_any_element()
}

/// Reboot, pending updates and end of vendor support, with what to do; on My
/// Computer (Windows) also Windows Update and Windows Security (#211).
fn maintenance(p: &P<'_>, r: &HostReport) -> Div {
    use telepad_core::eol::Support;
    let m = &r.maintenance;
    let windows = r.os_id == "windows";
    let unknown = || p.note("unknown");
    let plain = |s: String| div().child(s);
    let reboot = match m.reboot_required {
        Some(true) if m.reboot_packages.is_empty() => p.warning("required"),
        Some(true) => p.warning(format!("required ({})", m.reboot_packages.join(", "))),
        Some(false) => plain("not needed".into()),
        None => unknown(),
    };
    let last = m
        .last_update
        .as_ref()
        .map_or(String::new(), |d| format!(" · last installed {d}"));
    let updates = match (m.updates, m.security_updates) {
        (Some(0), _) if windows => {
            plain(format!("up to date (Windows Update's local cache){last}"))
        }
        (Some(n), _) if windows => p.warning(format!("{n} pending{last}")),
        (None, _) if windows && !last.is_empty() => plain(format!("pending unknown{last}")),
        (Some(0), _) => plain("up to date (local package cache)".into()),
        (Some(n), Some(s)) if s > 0 => p.danger(format!("{n} pending, {s} security")),
        (Some(n), _) => plain(format!("{n} pending")),
        (None, _) => unknown(),
    };
    let date = m.end_of_support.as_deref().unwrap_or_default();
    let support = match m.support() {
        Some(Support::Ended { days_ago }) => p.danger(format!(
            "ended {date} ({days_ago} days ago) — upgrade the OS release"
        )),
        Some(Support::EndingSoon { days_left }) => {
            p.warning(format!("ends {date} (in {days_left} days)"))
        }
        Some(Support::Supported { .. }) => plain(format!("supported until {date}")),
        None => unknown(),
    };
    let mut rows: Vec<(SharedString, AnyElement)> = vec![
        ("Reboot".into(), reboot.into_any_element()),
        (
            if windows { "Windows Update" } else { "Updates" }.into(),
            updates.into_any_element(),
        ),
        ("OS support".into(), support.into_any_element()),
    ];
    if let Some(s) = &r.security {
        rows.extend(windows_security(p, s));
    }
    facts(rows)
}

fn windows_security(p: &P<'_>, s: &Security) -> Vec<(SharedString, AnyElement)> {
    let success: Hsla = pal(p.cx).success.into();
    let on_off = |v: Option<bool>, off: String| {
        match v {
            Some(true) => label(icons::SHIELD, "On").text_color(success),
            Some(false) => p.danger(off),
            None => p.note("unknown"),
        }
        .into_any_element()
    };
    let antivirus = match s.active_antivirus() {
        Some(a) => {
            let mut t = a.name.clone();
            if let Some(v) = &a.version {
                t.push_str(&format!(" · definitions {v}"));
            }
            match (&a.updated, a.age_days) {
                (Some(u), Some(0)) => t.push_str(&format!(" · updated {u} (less than a day ago)")),
                (Some(u), Some(n)) => t.push_str(&format!(" · updated {u} ({n} days ago)")),
                (Some(u), None) => t.push_str(&format!(" · updated {u}")),
                (None, _) => {}
            }
            if s.definitions_stale() {
                p.warning(format!("{t} — out of date"))
            } else {
                div().child(t)
            }
        }
        None => p.note("unknown"),
    };
    vec![
        ("Antivirus update".into(), antivirus.into_any_element()),
        (
            "Virus & threat protection".into(),
            on_off(
                s.virus_protection(),
                "Off — real-time protection is off".into(),
            ),
        ),
        (
            "Firewall & network protection".into(),
            on_off(
                s.firewall(),
                format!("Off for {}", s.firewall_off().join(", ")),
            ),
        ),
        (
            "App & browser control".into(),
            on_off(s.app_control, "Off — SmartScreen is off".into()),
        ),
    ]
}

fn usage(p: &P<'_>, r: &HostReport) -> Div {
    let row = |name: &'static str, pct: f32, text: String| {
        (
            SharedString::from(name),
            div()
                .w(px(360.))
                .child(bar(p, pct, text))
                .into_any_element(),
        )
    };
    let mut rows = Vec::new();
    if let Some(c) = r.cpu_usage_pct {
        rows.push(row("CPU", c, format!("{c:.1}%")));
    }
    if let Some(m) = &r.memory {
        rows.push(row(
            "Memory",
            m.used_pct(),
            format!(
                "{} used of {} ({:.1}%)",
                human_kb(m.used_kb()),
                human_kb(m.total_kb),
                m.used_pct()
            ),
        ));
        if m.swap_total_kb > 0 {
            rows.push(row(
                "Swap",
                m.swap_used_pct(),
                format!(
                    "{} used of {}",
                    human_kb(m.swap_used_kb()),
                    human_kb(m.swap_total_kb)
                ),
            ));
        }
    }
    facts(rows)
}

fn disks(p: &P<'_>, r: &HostReport, alias: &str) -> Table {
    let cols = vec![
        Col::new("Mount").mono(),
        Col::new("Filesystem"),
        Col::new("Usage").width(300.).least(120.),
        Col::new("Used"),
        Col::new("Size"),
        Col::new("Free"),
    ];
    let pct: Vec<f32> = r.disks.iter().map(|d| d.used_pct()).collect();
    let cells = r
        .disks
        .iter()
        .map(|d| {
            vec![
                d.mount.clone(),
                d.filesystem.clone(),
                format!("{:.1}%", d.used_pct()),
                human_kb(d.used_kb),
                human_kb(d.total_kb),
                human_kb(d.available_kb),
            ]
        })
        .collect();
    Table::new(
        p,
        format!("disks:{alias}"),
        format!("Disks of {alias}"),
        cols,
        cells,
    )
    .cell(move |row, col, p| {
        let u = *pct.get(row)?;
        (col == 2).then(|| bar(p, u, format!("{u:.1}%")).into_any_element())
    })
}

fn network(p: &P<'_>, r: &HostReport, alias: &str) -> Table {
    Table::new(
        p,
        format!("net:{alias}"),
        format!("Network of {alias}"),
        vec![
            Col::new("Interface"),
            Col::new("Family"),
            Col::new("Address").mono(),
        ],
        r.addresses
            .iter()
            .map(|a| vec![a.interface.clone(), a.family.clone(), a.address.clone()])
            .collect(),
    )
}

/// Graphics adapters (#216); a cell stays empty when its source does not
/// report it.
fn graphics(p: &P<'_>, gpus: &[telepad_core::gpu::Gpu], alias: &str) -> Table {
    let live = "NVIDIA (nvidia-smi) and AMD on Linux (amdgpu) only";
    Table::new(
        p,
        format!("gpus:{alias}"),
        format!("Graphics of {alias}"),
        vec![
            Col::new("Name").grow(),
            Col::new("Driver").mono(),
            Col::new("VRAM").tip("Memory on the graphics card"),
            Col::new("VRAM used").tip(live),
            Col::new("GPU load").tip(live),
            Col::new("Power").tip("Draw / limit (NVIDIA)"),
        ],
        gpus.iter()
            .map(|g| {
                vec![
                    g.name.clone(),
                    g.driver.clone(),
                    g.vram_text(),
                    g.used_text(),
                    g.load_text(),
                    g.power_text(),
                ]
            })
            .collect(),
    )
}

/// Installed programs of My Computer (#211).
fn installed(p: &P<'_>, apps: &[App], alias: &str) -> AnyElement {
    if apps.is_empty() {
        return p.note("No installed applications found").into_any_element();
    }
    let cells: Rc<[App]> = apps.into();
    let menu = cells.clone();
    Table::new(
        p,
        format!("apps:{alias}"),
        format!("Installed applications of {alias}"),
        vec![
            Col::new("Application Name").grow(),
            Col::new("Version").mono(),
            Col::new("Developer"),
            Col::new("Installed").tip("Date the program recorded when it was installed"),
            Col::new("Size").keep().tip("As the program reports it"),
            Col::action("", 36.),
        ],
        apps.iter()
            .map(|a| {
                vec![
                    a.name.clone(),
                    a.version.clone(),
                    a.publisher.clone(),
                    a.installed.clone().unwrap_or_default(),
                    a.size_kb.map(human_kb).unwrap_or_default(),
                    String::new(),
                ]
            })
            .collect(),
    )
    .cell(move |row, col, p| {
        let a = cells.get(row).filter(|_| col == 5)?;
        let work = &p.m.local_work;
        let of = |a: &Option<App>| a.as_ref().map(|a| a.key.clone());
        let id = ("uninstall", row);
        Some(if work.removing(&a.key) {
            div()
                .id(id)
                .child(Spinner::new())
                .tooltip(|w, cx| Tooltip::new("Its uninstaller is running").build(w, cx))
                .into_any_element()
        } else if let Some(why) = a.blocked {
            let tip = format!("Cannot be uninstalled from here: {why}");
            div()
                .id(id)
                .px_1()
                .text_color(p.cx.theme().muted_foreground)
                .opacity(0.5)
                .child(icon(icons::TRASH))
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .into_any_element()
        } else {
            tool(id, icons::TRASH, format!("Uninstall {}…", a.name))
                .text_color(pal(p.cx).danger)
                .when(of(&work.looking).as_ref() == Some(&a.key), |d| {
                    d.opacity(0.5)
                })
                .on_click(p.send(Msg::Local(LcMsg::Uninstall(a.key.clone()))))
                .into_any_element()
        })
    })
    .menu(move |row, _, p| {
        let Some(a) = menu.get(row) else {
            return Vec::new();
        };
        let msg = Msg::Local(LcMsg::Uninstall(a.key.clone()));
        vec![
            Item::new(p, icons::TRASH, "Uninstall…", msg)
                .color(pal(p.cx).danger)
                .enabled(a.blocked.is_none() && !p.m.local_work.removing(&a.key)),
        ]
    })
    .into_any_element()
}

/// Windows' optional features (#333).
fn features(p: &P<'_>, r: &HostReport, alias: &str) -> Vec<AnyElement> {
    let work = &p.m.local_work.features;
    let mut v = vec![
        wrap()
            .child(
                p.button("windows-features", icons::WINDOWS, "Open Windows Features…")
                    .tooltip("Windows' own dialog")
                    .on_click(p.send(ft(FtMsg::OpenDialog))),
            )
            .when_some(work.running.as_ref(), |d, c| {
                let to = if c.change.on { "on" } else { "off" };
                d.child(Spinner::new())
                    .child(format!("Turning {to} {}…", c.feature.title))
            })
            .into_any_element(),
    ];
    if let Some(n) = &work.note {
        let text = if n.ok {
            p.note(n.text.clone())
        } else {
            p.danger(n.text.clone())
        };
        v.push(text.into_any_element());
    }
    if work.restart {
        let text = "Restart Windows to finish the changes; Telepad does not restart it";
        v.push(p.warning(text).into_any_element());
    }
    if let Some(e) = &r.features_error {
        let text = format!("The features could not be read: {e}. Refresh tries again");
        v.push(p.danger(text).into_any_element());
    }
    let Some(all) = &r.features else { return v };
    if all.is_empty() {
        v.push(
            p.note("Windows lists no optional features")
                .into_any_element(),
        );
        return v;
    }
    let cells: Rc<[Feature]> = all.as_slice().into();
    let table = Table::new(
        p,
        format!("features:{alias}"),
        format!("Windows features of {alias}"),
        vec![
            Col::new("Feature").grow().beside(24.),
            Col::new("State").keep(),
            Col::new("Technical name").mono(),
            Col::new("Note"),
        ],
        all.iter()
            .map(|f| {
                vec![
                    f.title.clone(),
                    f.state.label().to_string(),
                    f.name.as_str().to_string(),
                    f.risk().unwrap_or_default().to_string(),
                ]
            })
            .collect(),
    )
    .cell(move |row, col, p| {
        let f = cells.get(row)?;
        match col {
            0 => {
                let name = f.name.as_str().to_string();
                let core = p.core.clone();
                let fixed = f.state == FeatureState::Unknown;
                let on = f.state == FeatureState::On;
                let to = if on { "off" } else { "on" };
                let title = SharedString::from(f.title.clone());
                let check = Checkbox::new(("feature", row))
                    .accessibility_label(format!("Turn {to} {title}…"))
                    .checked(on)
                    .disabled(fixed || p.m.local_work.features.running.is_some())
                    .on_click(move |_, _, cx| {
                        let msg = ft(FtMsg::Toggle(name.clone()));
                        core.update(cx, |c, cx| c.send(msg, cx));
                    });
                let text = div()
                    .id(("feature-title", row))
                    .min_w_0()
                    .truncate()
                    .child(title.clone())
                    .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx));
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(check)
                        .child(text)
                        .into_any_element(),
                )
            }
            3 => Some(p.warning(f.risk()?).truncate().into_any_element()),
            _ => None,
        }
    });
    v.push(table.into_any_element());
    v
}

fn ft(m: FtMsg) -> Msg {
    Msg::Local(LcMsg::Feature(m))
}

/// Questions before this computer is changed.
pub fn dialogs(p: &P<'_>) -> Option<Dialog> {
    uninstall(p).or_else(|| change_feature(p))
}

/// Before a Windows feature is turned on or off (#333).
fn change_feature(p: &P<'_>) -> Option<Dialog> {
    let c = p.m.local_work.features.ask.as_ref()?;
    let no = || ft(FtMsg::Answer(false));
    let (title, verb, act, what) = if c.change.on {
        (
            "Turn on a Windows feature",
            "Turn on",
            Act::Caution,
            "This also turns on the features it needs.",
        )
    } else {
        (
            "Turn off a Windows feature",
            "Turn off",
            Act::Danger,
            "Features that need it are turned off too, and programs that use it stop working. \
             Its files stay on the disk, so it can be turned on again.",
        )
    };
    let removed = c.feature.state == FeatureState::Removed;
    Some(
        Dialog::new(p, "feature", icons::WINDOWS, title, no())
            .width(560.)
            .child(format!("{verb} {}?", c.feature.title))
            .child(p.note("Windows asks for administrator rights and runs only this:"))
            .child(p.mono(c.change.to_string()))
            .child(p.note(what))
            .when(removed, |d| {
                d.child(p.note("Its files are not on this disk: Windows downloads them."))
            })
            .child(p.note("It can take minutes. If a restart is needed, Telepad says so."))
            .child(
                wrap()
                    .child(
                        p.act("yes", act, icons::WINDOWS, verb)
                            .on_click(p.send(ft(FtMsg::Answer(true)))),
                    )
                    .child(p.button("no", icons::X, "Cancel").on_click(p.send(no()))),
            ),
    )
}

/// Before a program's own uninstaller starts (#332).
fn uninstall(p: &P<'_>) -> Option<Dialog> {
    let r = p.m.local_work.ask.as_ref()?;
    let no = || Msg::Local(LcMsg::Answer(false));
    let by = match r.app.publisher.as_str() {
        "" => String::new(),
        by => format!(" by {by}"),
    };
    Some(
        Dialog::new(p, "uninstall", icons::TRASH, "Uninstall a program", no())
            .width(560.)
            .child(format!("Uninstall {}{by}?", r.app.title()))
            .child(p.note("This starts the program's own uninstaller:"))
            .child(p.mono(r.command.to_string()))
            .child(p.note(
                "It opens its own windows, and Windows may ask for administrator rights. What it \
                 removes is up to the program; Telepad cannot undo it.",
            ))
            .child(
                wrap()
                    .child(
                        p.act("yes", Act::Danger, icons::TRASH, "Start uninstaller")
                            .on_click(p.send(Msg::Local(LcMsg::Answer(true)))),
                    )
                    .child(p.button("no", icons::X, "Cancel").on_click(p.send(no()))),
            ),
    )
}

/// Rotations per second of a fan at `frac` of the fastest one.
fn turns_per_sec(frac: f32) -> f32 {
    0.25 + 2.25 * frac.clamp(0.0, 1.0)
}

/// Fans first, then temperatures and power; says why readings are missing.
fn sensors(p: &P<'_>, r: &HostReport, host: Option<usize>, alias: &str) -> Vec<AnyElement> {
    let mut v = Vec::new();
    if let (Some(e), Some(i)) = (&r.bmc_error, host) {
        let fix = match e {
            BmcError::NoTool => "install it on this host: sudo apt install ipmitool",
            BmcError::NoAccess(_) => {
                "add the sudoers rule for 'ipmitool sdr type Fan' and 'ipmitool sdr type Temperature' \
             (see README)"
            }
        };
        v.push(
            p.warning(format!("BMC found but not readable: {e} — {fix}"))
                .into_any_element(),
        );
        v.push(
            wrap()
                .child(
                    p.button("bmc", icons::TERMINAL, "Set up BMC access…")
                        .tooltip(
                            "Opens a terminal on this host showing the sudo commands. Press Enter \
                             to run them and type your sudo password; Ctrl+C cancels.",
                        )
                        .on_click(p.send(Msg::BmcSetup(i))),
                )
                .into_any_element(),
        );
    }
    if r.sensors.is_empty() {
        let why = if let Some(n) = &r.sensors_note {
            format!("not available — {n}")
        } else if host.is_none() {
            "not available — no temperature or fan sensors readable on this computer".into()
        } else if r.has_bmc {
            "No sensor readings".into()
        } else {
            "No temperature or fan sensors exposed (typical for VMs)".into()
        };
        v.push(p.note(why).into_any_element());
        return v;
    }
    if let Some(n) = &r.sensors_note {
        v.push(
            label(icons::INFO, n.clone())
                .text_color(p.weak())
                .into_any_element(),
        );
    }
    let of = |kinds: &[SensorKind]| -> Rc<Vec<Sensor>> {
        Rc::new(
            r.sensors
                .iter()
                .filter(|s| kinds.contains(&s.kind))
                .cloned()
                .collect(),
        )
    };
    let head = |glyph, text: &'static str| {
        label(glyph, text)
            .pt_1()
            .font_weight(FontWeight::SEMIBOLD)
            .into_any_element()
    };
    let list = |key: &str, title: &str, last: Col, s: &Rc<Vec<Sensor>>| {
        Table::new(
            p,
            format!("{key}:{alias}"),
            format!("{title} of {alias}"),
            vec![
                Col::action("", 30.),
                Col::new("Chip"),
                Col::new("Sensor"),
                last,
            ],
            s.iter()
                .map(|s| {
                    vec![
                        String::new(),
                        s.chip.clone(),
                        s.label.clone(),
                        s.kind.format(s.value),
                    ]
                })
                .collect(),
        )
    };
    let fans = of(&[SensorKind::Fan, SensorKind::FanPercent]);
    if !fans.is_empty() {
        let max = fans
            .iter()
            .filter(|s| s.kind == SensorKind::Fan)
            .map(|s| s.value)
            .fold(1.0_f32, f32::max);
        v.push(head(icons::FAN, "Fans"));
        let speed = Col::new("Speed").width(230.);
        let t = list("fans", "Fans", speed, &fans).cell(move |row, col, p| {
            let s = fans.get(row)?;
            // GPUs report a share of full speed, BMC / board fans RPM (#193).
            let share = match s.kind {
                SensorKind::FanPercent => s.value / 100.0,
                _ => s.value / max,
            }
            .clamp(0.0, 1.0);
            match col {
                0 => Some(
                    Fan {
                        turns: turns_per_sec(share),
                    }
                    .into_any_element(),
                ),
                3 => {
                    let fill: Hsla = pal(p.cx).progress.into();
                    Some(
                        div()
                            .w(px(218.))
                            .child(crate::hosts::bar_of(
                                p,
                                share * 100.0,
                                fill,
                                s.kind.format(s.value),
                            ))
                            .into_any_element(),
                    )
                }
                _ => None,
            }
        });
        v.push(t.into_any_element());
    }
    let temps = of(&[SensorKind::Temperature]);
    if !temps.is_empty() {
        v.push(head(icons::THERMOMETER, "Temperatures"));
        let t = list("temps", "Temperatures", Col::new("Temperature"), &temps).cell(
            move |row, col, p| {
                let s = temps.get(row)?;
                let color = pal(p.cx).temp(s.value);
                let level = match s.value {
                    v if v >= 85.0 => "Hot (85 °C or more)",
                    v if v >= 70.0 => "Warm (70–85 °C)",
                    _ => "Normal (below 70 °C)",
                };
                match col {
                    0 => Some(
                        icon(icons::THERMOMETER)
                            .id(("level", row))
                            .text_size(px(16.))
                            .text_color(color)
                            .tooltip(move |w, cx| Tooltip::new(level).build(w, cx))
                            .into_any_element(),
                    ),
                    3 => Some(
                        div()
                            .text_color(color)
                            .child(s.kind.format(s.value))
                            .into_any_element(),
                    ),
                    _ => None,
                }
            },
        );
        v.push(t.into_any_element());
    }
    let power = of(&[SensorKind::Power]);
    if !power.is_empty() {
        v.push(head(icons::GAUGE, "Power"));
        v.push(list("power", "Power", Col::new("Power"), &power).into_any_element());
    }
    v
}

fn ports(p: &P<'_>, r: &HostReport, alias: &str) -> Vec<AnyElement> {
    let all = r.port_usage();
    if all.is_empty() {
        return vec![
            p.note("No listening ports reported (ss/netstat not available)")
                .into_any_element(),
        ];
    }
    let info = pal(p.cx).info;
    let only = p.d.ports_nginx_only;
    let mut nginx: Vec<u16> = all
        .iter()
        .filter(|u| u.nginx && u.proto == "tcp")
        .map(|u| u.port)
        .collect();
    nginx.dedup();
    let list = nginx
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let first = wrap().child(
        p.color(info, "nginx host ports:")
            .font_weight(FontWeight::SEMIBOLD),
    );
    let first = if nginx.is_empty() {
        first.child(p.note("none"))
    } else {
        first
            .child(p.mono(list.clone()).text_color(info))
            .child(p.link("copy-ports", "copy").on_click(copies(list)))
    };
    let tcp = all.iter().filter(|u| u.proto == "tcp").count();
    let mut v = vec![
        first.into_any_element(),
        wrap()
            .child(format!("{tcp} TCP · {} UDP ports in use", all.len() - tcp))
            .child(
                Checkbox::new("nginx-only")
                    .label("nginx only")
                    .checked(only)
                    .on_click(p.edit(|d, on: &bool| d.ports_nginx_only = *on)),
            )
            .into_any_element(),
    ];
    if !r.listeners.iter().any(|l| !l.process.is_empty()) {
        v.push(
            p.note(
                "Process names need passwordless sudo on this host; only Docker-published ports \
                 show an owner.",
            )
            .text_size(px(12.))
            .into_any_element(),
        );
    }
    let shown: Vec<_> = all.into_iter().filter(|u| !only || u.nginx).collect();
    let is_nginx: Vec<bool> = shown.iter().map(|u| u.nginx).collect();
    let cells: Vec<Vec<String>> = shown
        .iter()
        .map(|u| {
            vec![
                u.port.to_string(),
                u.proto.clone(),
                u.addresses.join(", "),
                u.owner.clone(),
                u.stack.clone(),
                u.container_port.map_or(String::new(), |p| p.to_string()),
            ]
        })
        .collect();
    let text = Rc::new(cells.clone());
    let cols = ["Port", "Proto", "Bind", "Used by", "Stack", "→ Container"]
        .map(|t| Col::new(t).mono())
        .to_vec();
    v.push(
        Table::new(
            p,
            format!("ports:{alias}"),
            format!("Ports in use on {alias}"),
            cols,
            cells,
        )
        .cell(move |row, col, p| {
            let t = text.get(row)?.get(col)?;
            let t = if col == 3 && t.is_empty() { "—" } else { t };
            Some(
                p.mono(t.to_string())
                    .truncate()
                    .when(is_nginx[row], |d| d.text_color(info))
                    .when(col == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .into_any_element(),
            )
        })
        .into_any_element(),
    );
    v
}
