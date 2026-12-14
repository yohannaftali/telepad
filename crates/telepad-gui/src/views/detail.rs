//! Host detail page.

use eframe::egui::{self, RichText};
use telepad_app::Msg;

use crate::icons::{self, label as il};
use crate::widgets::*;
use telepad_app::HostState;
use telepad_core::config::Access;
use telepad_core::model::{human_kb, human_uptime};

use super::docker::*;
use super::ports::*;
use super::sensors::*;

pub fn detail(
    ui: &mut egui::Ui,
    m: &telepad_app::Model,
    h: &HostState,
    i: usize,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    let shown_by = telepad_app::cluster_shown_by(m, i)
        .and_then(|j| m.hosts.get(j))
        .map(|o| o.entry.alias.clone());
    let cluster_shown_by = shown_by.as_deref();
    let paused = m.host_paused(h);
    // Two wrapping rows: on a narrow window the buttons move to the next line
    // instead of running off the right edge.
    ui.horizontal_wrapped(|ui| {
        status_dot(ui, h);
        icons::os_logo(ui, host_os(h), 26.0);
        ui.heading(&h.entry.alias);
        ui.label(RichText::new(h.entry.target()).monospace());
        if h.entry.port != h.entry.access.default_port() {
            ui.label(format!("port {}", h.entry.port));
        }
    });
    ui.horizontal_wrapped(|ui| {
        let rdp = h.entry.access == Access::Rdp;
        let open = if rdp { "Open RDP" } else { "Open SSH" };
        if act_button(ui, true, Act::Caution, &il(connect_icon(&h.entry), open)).clicked() {
            out.push(Msg::Ssh(i));
        }
        if !rdp
            && act_button(ui, true, Act::Edit, &il(icons::FOLDER, "Open files…"))
                .on_hover_text("This computer and the host side by side: browse and copy files")
                .clicked()
        {
            out.push(Msg::Files(telepad_app::files::FmMsg::Open(
                h.entry.alias.clone(),
            )));
        }
        if !rdp && ui.button(il(icons::COPY, "Copy ssh command")).clicked() {
            out.push(Msg::CopySsh(i));
        }
        if ui
            .add_enabled(!h.loading, egui::Button::new(il(icons::REFRESH, "Refresh")))
            .clicked()
        {
            out.push(Msg::Refresh(i));
        }
        if h.loading {
            ui.spinner();
        }
        // Pause this host's automatic checks (#122); Refresh still reads it.
        if !h.entry.unmonitored {
            let (icon, text, tip) = if paused {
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
            if ui.button(il(icon, text)).on_hover_text(tip).clicked() {
                out.push(Msg::PauseHosts {
                    aliases: vec![h.entry.alias.clone()],
                    paused: !paused,
                });
            }
        }
        ui.separator();
        if act_button(ui, true, Act::Edit, &il(icons::EDIT, "Edit")).clicked() {
            out.push(Msg::Edit(i));
        }
        if ui
            .button(il(icons::CLONE, "Clone"))
            .on_hover_text("New host with this User, Port and IdentityFile")
            .clicked()
        {
            out.push(Msg::Clone(i));
        }
        if act_button(ui, true, Act::Danger, &il(icons::TRASH, "Delete")).clicked() {
            out.push(Msg::Delete(i));
        }
        // Databases installed on the host itself; container databases are in
        // each container's menu.
        if let Some(r) = &h.report {
            let local = telepad_core::db::detect::host_targets(&h.entry.alias, r);
            if !local.is_empty() {
                ui.separator();
            }
            for t in local {
                if ui
                    .button(il(
                        icons::DATABASE,
                        &format!("Open {} :{}", t.engine.title(), t.port),
                    ))
                    .on_hover_text("Tables, data and queries through this host's SSH login")
                    .clicked()
                {
                    out.push(Msg::Db(telepad_app::db::DbMsg::Open(t)));
                }
            }
        }
        if h.entry.access == Access::Ssh {
            ui.separator();
            super::security::host_buttons(ui, m, &h.entry.alias, out);
            if ui
                .button(il(icons::ROWS, "Log info"))
                .on_hover_text(
                    "Who logged in over SSH, with which key, from where and when                      (the host's systemd journal, read without sudo)",
                )
                .clicked()
            {
                out.push(Msg::Logins(telepad_app::logins::LgMsg::Open(
                    h.entry.alias.clone(),
                )));
            }
        }
    });
    if !h.entry.note.is_empty() {
        ui.label(RichText::new(&h.entry.note).size(15.0).italics());
    }
    if h.entry.unmonitored {
        ui.label(RichText::new("Not monitored — enable it in Edit").weak());
    }
    ui.label(
        RichText::new(format!(
            "updated {}{}",
            ago(h.updated),
            h.elapsed.map_or(String::new(), |e| format!(
                " · took {:.1}s",
                e.as_secs_f32()
            ))
        ))
        .weak(),
    );
    if h.shown().is_some() && h.entry.access == Access::Ssh {
        ui.label(
            RichText::new(format!(
                "OS and CPU info read {} · addresses, ports and updates read {}",
                ago_seen(h.static_at),
                ago_seen(h.slow_at)
            ))
            .weak()
            .small(),
        )
        .on_hover_text(
            "Live metrics are read every round; OS / CPU info and addresses, \
             listening ports and pending updates less often, and kept in update.db \
             across restarts (Update Strategy in the top-right menu). Refresh reads everything now.",
        );
    }
    if let Some(ping) = h.ping {
        let text = match ping {
            Some(ms) => format!("ping {ms:.0} ms · {}", ago(h.ping_at)),
            None if h.port_open => format!("no ping reply, SSH port open · {}", ago(h.ping_at)),
            None => format!("no ping reply · {}", ago(h.ping_at)),
        };
        ui.label(RichText::new(text).weak().small());
    }
    if h.report.is_none()
        && let Some(k) = &h.known
    {
        let mut parts = vec![k.os_pretty.clone(), k.kernel.clone()];
        if let Some(n) = k.maintenance.updates {
            parts.push(format!("{n} update(s) pending"));
        }
        parts.retain(|p| !p.is_empty());
        ui.label(RichText::new(format!("Last known: {}", parts.join(" · "))).weak())
            .on_hover_text(
                "Saved from an earlier run; read again from the host on the next collection",
            );
    }
    if let Some(e) = &h.error {
        ui.colored_label(usage_color(95.0), format!("Last check failed: {e}"));
    }
    if h.entry.access == Access::Rdp {
        section(ui, &il(icons::WINDOWS, "Windows (Remote Desktop only)"));
        ui.label(
            "This host has no SSH, so there are no metrics. The app checks that the RDP \
             port accepts connections and opens Remote Desktop (mstsc) on request.",
        );
        ui.add_space(4.0);
        match (&h.report, &h.error) {
            (_, Some(e)) => ui.colored_label(usage_color(95.0), e),
            (Some(r), None) => {
                let ok = |b: bool| {
                    if b {
                        usage_color(0.0)
                    } else {
                        usage_color(95.0)
                    }
                };
                egui::Grid::new("rdp-status")
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Ping").strong());
                        ui.colored_label(
                            ok(r.ping_ms.is_some()),
                            r.ping_ms.map_or(
                                "no reply (ICMP may be blocked by the firewall)".into(),
                                |ms| format!("{ms:.0} ms"),
                            ),
                        );
                        ui.end_row();
                        ui.label(RichText::new(format!("RDP {}", h.entry.port)).strong());
                        ui.colored_label(
                            ok(r.rdp_open),
                            if r.rdp_open {
                                "open"
                            } else {
                                "closed / filtered"
                            },
                        );
                        ui.end_row();
                    });
                ui.label("")
            }
            (None, None) => ui.label("Checking…"),
        };
        return;
    }
    let Some(r) = &h.report else {
        if h.error.is_none() {
            ui.label("Waiting for first result…");
        }
        return;
    };
    report_body(ui, h, r, Some(i), cluster_shown_by, Some(m), d, out);
}

/// My Computer (#129): the host page of this computer, read without SSH.
/// No Copy ssh command, Edit, Clone, Delete, Log info or Remote Desktop:
/// it is not in the inventory.
pub fn local_page(
    ui: &mut egui::Ui,
    h: &HostState,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    ui.horizontal_wrapped(|ui| {
        status_dot(ui, h);
        icons::os_logo(ui, host_os(h), 26.0);
        ui.heading("My Computer");
        if let Some(r) = &h.report {
            if !r.hostname.is_empty() {
                ui.label(RichText::new(&r.hostname).monospace());
            }
            crate::widgets::flag_chips(ui, &telepad_app::host_flags(r));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if act_button(
            ui,
            true,
            Act::Caution,
            &il(icons::TERMINAL, "Open Terminal"),
        )
        .on_hover_text("A shell of this computer in a new terminal window")
        .clicked()
        {
            out.push(Msg::LocalTerminal);
        }
        if act_button(ui, true, Act::Edit, &il(icons::FOLDER, "Open files…"))
            .on_hover_text(
                "This computer on both sides: browse folders side by side and copy between them",
            )
            .clicked()
        {
            out.push(Msg::Files(telepad_app::files::FmMsg::Open(
                telepad_core::config::LOCAL_ALIAS.to_string(),
            )));
        }
        if ui
            .add_enabled(!h.loading, egui::Button::new(il(icons::REFRESH, "Refresh")))
            .clicked()
        {
            out.push(Msg::LocalRefresh);
        }
        if h.loading {
            ui.spinner();
        }
        if let Some(r) = &h.report {
            let dbs = telepad_core::local::db_targets(r);
            let own: Vec<_> = dbs.iter().filter(|t| t.container.is_empty()).collect();
            if !own.is_empty() {
                ui.separator();
            }
            for t in own {
                if ui
                    .button(il(
                        icons::DATABASE,
                        &format!("Open {} :{}", t.engine.title(), t.port),
                    ))
                    .on_hover_text("Tables, data and queries on 127.0.0.1 of this computer")
                    .clicked()
                {
                    out.push(Msg::Db(telepad_app::db::DbMsg::Open(t.clone())));
                }
            }
        }
    });
    ui.label(
        RichText::new(format!(
            "updated {}{}",
            ago(h.updated),
            h.elapsed.map_or(String::new(), |e| format!(
                " · took {:.1}s",
                e.as_secs_f32()
            ))
        ))
        .weak(),
    )
    .on_hover_text(
        "Read while this page is open, at the live interval of Update Strategy (top-right menu); \
         read-only, without admin rights",
    );
    if let Some(e) = &h.error {
        ui.colored_label(usage_color(95.0), format!("Last read failed: {e}"));
    }
    let Some(r) = &h.report else {
        if h.error.is_none() {
            ui.label("Reading this computer…");
        }
        return;
    };
    report_body(ui, h, r, None, None, None, d, out);
}

/// Everything below the header: system, maintenance, usage, disks, network,
/// sensors, Docker, cluster and ports. `host`: the inventory index, `None`
/// for My Computer (no host actions).
#[allow(clippy::too_many_arguments)]
fn report_body(
    ui: &mut egui::Ui,
    h: &HostState,
    r: &telepad_core::model::HostReport,
    host: Option<usize>,
    cluster_shown_by: Option<&str>,
    model: Option<&telepad_app::Model>,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    let alias = h.entry.alias.as_str();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            section(ui, &il(icons::INFO, "System"));
            egui::Grid::new("sys").spacing([16.0, 4.0]).show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.label(RichText::new(k).strong());
                    ui.label(v);
                    ui.end_row();
                };
                row("Hostname", r.hostname.clone());
                row("OS", r.os_pretty.clone());
                row("Type", format!("{} {} ({})", r.os_type, r.kernel, r.arch));
                row("Uptime", r.uptime_secs.map_or("?".into(), human_uptime));
                row(
                    "CPU",
                    format!(
                        "{} · {} cores",
                        if r.cpu_model.is_empty() {
                            "?"
                        } else {
                            &r.cpu_model
                        },
                        r.cpu_cores.map_or("?".into(), |c| c.to_string())
                    ),
                );
                if let Some(l) = r.load_avg {
                    row("Load avg", format!("{:.2}  {:.2}  {:.2}", l[0], l[1], l[2]));
                }
            });

            maintenance(ui, r);
            // Security findings of this host (#235); not on My Computer.
            if let Some(m) = model {
                section(ui, &il(super::security::ICON, "Security"));
                super::security::host_section(ui, &m.security, h, out);
                // Certificates (#233, #234).
                section(ui, &il(super::certs::ICON, "Certificates"));
                super::certs::host_section(ui, m, d, h, out);
            }

            section(ui, &il(icons::GAUGE, "Usage"));
            egui::Grid::new("usage")
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    if let Some(c) = r.cpu_usage_pct {
                        ui.label(RichText::new("CPU").strong());
                        bar(ui, c, format!("{c:.1}%"), 360.0);
                        ui.end_row();
                    }
                    if let Some(m) = &r.memory {
                        ui.label(RichText::new("Memory").strong());
                        bar(
                            ui,
                            m.used_pct(),
                            format!(
                                "{} used of {} ({:.1}%)",
                                human_kb(m.used_kb()),
                                human_kb(m.total_kb),
                                m.used_pct()
                            ),
                            360.0,
                        );
                        ui.end_row();
                        if m.swap_total_kb > 0 {
                            ui.label(RichText::new("Swap").strong());
                            bar(
                                ui,
                                m.swap_used_pct(),
                                format!(
                                    "{} used of {}",
                                    human_kb(m.swap_used_kb()),
                                    human_kb(m.swap_total_kb)
                                ),
                                360.0,
                            );
                            ui.end_row();
                        }
                    }
                });

            section(ui, &il(icons::DISKS, "Disks"));
            if r.disks.is_empty() {
                ui.label(RichText::new("No disk data").weak());
            }
            disks(ui, r, alias, d, out);

            section(ui, &il(icons::NETWORK, "Network"));
            network(ui, r, alias, d, out);

            // My Computer lists its ports right after the network (#211).
            let local = host.is_none();
            if local {
                section(ui, &il(icons::PLUGS, "Ports in use"));
                ports_in_use(ui, r, alias, d, out);
            }

            section(ui, &il(icons::THERMOMETER, "Sensors"));
            sensors(ui, r, host, alias, d, out);

            // Graphics adapters (#216); none on a typical VM or server.
            let gpus = r.graphics();
            if !gpus.is_empty() {
                section(ui, &il(icons::MONITOR, "Graphics"));
                graphics(ui, &gpus, alias, d, out);
            }

            section(ui, &il(icons::CONTAINER, "Docker"));
            match &r.docker.unavailable {
                Some(why) => {
                    ui.label(RichText::new(format!("Docker: {why}")).weak());
                }
                None => {
                    docker_summary(ui, r, &h.entry.hostname);
                    if r.docker.containers.is_empty() {
                        ui.label(RichText::new("No containers").weak());
                    } else {
                        docker_stacks(ui, r, host, &h.entry.alias, host_address(&h.entry), d, out);
                    }
                }
            }

            if let Some(i) = host
                && super::cluster::has_cluster(r)
            {
                section(ui, &il(icons::STACK, "Cluster"));
                super::cluster::cluster(ui, r, i, alias, cluster_shown_by, d, out);
            }

            if !local {
                section(ui, &il(icons::PLUGS, "Ports in use"));
                ports_in_use(ui, r, alias, d, out);
            }
            if let Some(apps) = &r.apps {
                section(ui, &il(icons::APP_WINDOW, "Installed applications"));
                installed_apps(ui, apps, alias, d, out);
            }
            ui.add_space(20.0);
        });
}

/// The disks of a host (#153: sort, filter, menu).
fn disks(
    ui: &mut egui::Ui,
    r: &telepad_core::model::HostReport,
    alias: &str,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Ev, Spec};
    let cols = [
        Col::new("Mount").mono(),
        Col::new("Filesystem"),
        Col::new("Usage").initial(300.0),
        Col::new("Used"),
        Col::new("Size"),
        Col::new("Free"),
    ];
    let cells: Vec<Vec<String>> = r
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
    let title = format!("Disks of {alias}");
    let st = table::state(d, format!("disks:{alias}"));
    let o = table::show(
        ui,
        &Spec::new(("disks", alias), &title, &cols),
        st,
        &cells,
        |ui, ev| {
            if let Ev::Cell { row, col } = ev {
                let dk = &r.disks[row];
                match col {
                    0 => {
                        ui.label(RichText::new(&dk.mount).monospace());
                    }
                    1 => {
                        ui.label(RichText::new(&dk.filesystem).weak());
                    }
                    2 => bar(
                        ui,
                        dk.used_pct(),
                        format!("{:.1}%", dk.used_pct()),
                        ui.available_width().min(300.0),
                    ),
                    c => table::text(ui, &cells[row][c]),
                }
            }
        },
    );
    out.extend(o.msgs);
}

/// The addresses of a host.
fn network(
    ui: &mut egui::Ui,
    r: &telepad_core::model::HostReport,
    alias: &str,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Ev, Spec};
    let cols = [
        Col::new("Interface"),
        Col::new("Family"),
        Col::new("Address").mono(),
    ];
    let cells: Vec<Vec<String>> = r
        .addresses
        .iter()
        .map(|a| vec![a.interface.clone(), a.family.clone(), a.address.clone()])
        .collect();
    let title = format!("Network of {alias}");
    let st = table::state(d, format!("net:{alias}"));
    let o = table::show(
        ui,
        &Spec::new(("net", alias), &title, &cols),
        st,
        &cells,
        |ui, ev| {
            if let Ev::Cell { row, col } = ev {
                let t = &cells[row][col];
                match col {
                    0 => {
                        ui.label(RichText::new(t).strong());
                    }
                    2 => {
                        ui.label(RichText::new(t).monospace());
                    }
                    _ => table::text(ui, t),
                }
            }
        },
    );
    out.extend(o.msgs);
}

/// Installed programs of My Computer (#211).
/// The Graphics table (#216): one row per adapter; a cell stays empty when
/// its source does not report it.
fn graphics(
    ui: &mut egui::Ui,
    gpus: &[telepad_core::gpu::Gpu],
    alias: &str,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Spec};
    let cols = [
        Col::new("Name").initial(320.0),
        Col::new("Driver").initial(140.0),
        Col::new("VRAM")
            .initial(110.0)
            .tip("Memory on the graphics card"),
        Col::new("VRAM used")
            .initial(140.0)
            .tip("NVIDIA (nvidia-smi) and AMD on Linux (amdgpu) only"),
        Col::new("GPU load")
            .initial(90.0)
            .tip("NVIDIA (nvidia-smi) and AMD on Linux (amdgpu) only"),
        Col::new("Power").remainder().tip("Draw / limit (NVIDIA)"),
    ];
    let cells: Vec<Vec<String>> = gpus
        .iter()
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
        .collect();
    let title = format!("Graphics of {alias}");
    let st = table::state(d, format!("gpus:{alias}"));
    let o = table::show(
        ui,
        &Spec::new(("gpus", alias), &title, &cols),
        st,
        &cells,
        |ui, ev| {
            if let table::Ev::Cell { row, col } = ev {
                match col {
                    1 => table::mono(ui, &cells[row][col]),
                    c => table::text(ui, &cells[row][c]),
                }
            }
        },
    );
    out.extend(o.msgs);
}

fn installed_apps(
    ui: &mut egui::Ui,
    apps: &[telepad_core::model::App],
    alias: &str,
    d: &mut telepad_app::Drafts,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Spec};
    if apps.is_empty() {
        ui.label(RichText::new("No installed applications found").weak());
        return;
    }
    let cols = [
        Col::new("Application Name").initial(360.0),
        Col::new("Version").initial(150.0),
        Col::new("Developer").initial(260.0),
        Col::new("Installed")
            .initial(110.0)
            .tip("Date the program recorded when it was installed"),
        Col::new("Size")
            .remainder()
            .tip("As the program reports it"),
    ];
    let cells: Vec<Vec<String>> = apps
        .iter()
        .map(|a| {
            vec![
                a.name.clone(),
                a.version.clone(),
                a.publisher.clone(),
                a.installed.clone().unwrap_or_default(),
                a.size_kb.map(human_kb).unwrap_or_default(),
            ]
        })
        .collect();
    let title = format!("Installed applications of {alias}");
    let st = table::state(d, format!("apps:{alias}"));
    let o = table::show(
        ui,
        &Spec::new(("apps", alias), &title, &cols),
        st,
        &cells,
        |ui, ev| {
            if let table::Ev::Cell { row, col } = ev {
                match col {
                    1 | 3 => table::mono(ui, &cells[row][col]),
                    2 => table::weak(ui, &cells[row][col]),
                    c => table::text(ui, &cells[row][c]),
                }
            }
        },
    );
    out.extend(o.msgs);
}

/// Windows Security rows of My Computer's Maintenance (#211).
fn security_rows(ui: &mut egui::Ui, s: &telepad_core::model::Security) {
    let unknown = || RichText::new("unknown").weak();
    let on_off = |ui: &mut egui::Ui, v: Option<bool>, off_text: String| match v {
        Some(true) => {
            ui.colored_label(usage_color(10.0), format!("{} On", icons::SHIELD));
        }
        Some(false) => {
            ui.colored_label(usage_color(95.0), off_text);
        }
        None => {
            ui.label(unknown());
        }
    };
    ui.label(RichText::new("Antivirus update").strong());
    match s.active_antivirus() {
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
                ui.colored_label(usage_color(80.0), format!("{t} — out of date"));
            } else {
                ui.label(t);
            }
        }
        None => {
            ui.label(unknown());
        }
    }
    ui.end_row();
    ui.label(RichText::new("Virus & threat protection").strong());
    on_off(
        ui,
        s.virus_protection(),
        "Off — real-time protection is off".into(),
    );
    ui.end_row();
    ui.label(RichText::new("Firewall & network protection").strong());
    on_off(
        ui,
        s.firewall(),
        format!("Off for {}", s.firewall_off().join(", ")),
    );
    ui.end_row();
    ui.label(RichText::new("App & browser control").strong())
        .on_hover_text("SmartScreen for apps and files (Group Policy wins over the setting)");
    on_off(ui, s.app_control, "Off — SmartScreen is off".into());
    ui.end_row();
}

/// Reboot, pending updates and end of vendor support, with what to do;
/// on My Computer (Windows) also Windows Update and Windows Security (#211).
fn maintenance(ui: &mut egui::Ui, r: &telepad_core::model::HostReport) {
    use telepad_core::eol::Support;
    let m = &r.maintenance;
    let windows = r.os_id == "windows";
    section(ui, &il(icons::WARNING, "Maintenance"));
    let unknown = || RichText::new("unknown").weak();
    egui::Grid::new("maint")
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Reboot").strong());
            match m.reboot_required {
                Some(true) => {
                    let mut t = "required".to_string();
                    if !m.reboot_packages.is_empty() {
                        t.push_str(&format!(" ({})", m.reboot_packages.join(", ")));
                    }
                    ui.colored_label(usage_color(80.0), t);
                }
                Some(false) => {
                    ui.label("not needed");
                }
                None => {
                    ui.label(unknown());
                }
            }
            ui.end_row();
            ui.label(RichText::new(if windows { "Windows Update" } else { "Updates" }).strong());
            let last = m
                .last_update
                .as_ref()
                .map_or(String::new(), |d| format!(" · last installed {d}"));
            match (m.updates, m.security_updates) {
                (Some(0), _) if windows => {
                    ui.label(format!("up to date (Windows Update's local cache){last}"));
                }
                (Some(n), _) if windows => {
                    ui.colored_label(usage_color(80.0), format!("{n} pending{last}"));
                }
                (None, _) if windows && !last.is_empty() => {
                    ui.label(format!("pending unknown{last}"));
                }
                (Some(0), _) => {
                    ui.label("up to date (local package cache)");
                }
                (Some(n), Some(s)) if s > 0 => {
                    ui.colored_label(usage_color(95.0), format!("{n} pending, {s} security"));
                }
                (Some(n), _) => {
                    ui.label(format!("{n} pending"));
                }
                (None, _) => {
                    ui.label(unknown());
                }
            }
            ui.end_row();
            ui.label(RichText::new("OS support").strong());
            let date = m.end_of_support.as_deref().unwrap_or_default();
            match m.support() {
                Some(Support::Ended { days_ago }) => {
                    ui.colored_label(
                        usage_color(95.0),
                        format!("ended {date} ({days_ago} days ago) — upgrade the OS release"),
                    );
                }
                Some(Support::EndingSoon { days_left }) => {
                    ui.colored_label(
                        usage_color(80.0),
                        format!("ends {date} (in {days_left} days)"),
                    );
                }
                Some(Support::Supported { .. }) => {
                    ui.label(format!("supported until {date}"));
                }
                None => {
                    ui.label(unknown())
                        .on_hover_text("Release not in Telepad's end-of-support table");
                }
            }
            ui.end_row();
            if let Some(sec) = &r.security {
                security_rows(ui, sec);
            }
        });
}

/// Hostname from the inventory, else the alias.
fn host_address(e: &telepad_core::config::HostEntry) -> &str {
    if e.hostname.is_empty() {
        &e.alias
    } else {
        &e.hostname
    }
}
