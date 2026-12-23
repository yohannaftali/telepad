//! Headless check: collect hosts once and print the result.
//! Usage: telepad-check [--config <path>] [--json] [alias ...]
//!        telepad-check --check-update   (ask GitHub for a newer release)
//!        telepad-check --logins alias ...  (SSH logins from the journal, #126)
//!        telepad-check --local [--json]  (this computer, #129)
//!        telepad-check --portainer name [--json]  (a registered Portainer, #171)
//!        telepad-check --export-config file.zip [--with-history]  (all settings, #226)
//!        telepad-check --security [--json] [alias ...]  (security findings, #235-#240)
//!        telepad-check --hunt [--json] all|alias ...  (search the IOC list on hosts, #238)
//!        telepad-check --certs [--json] [alias ...]  (TLS certificates served and kept, #233, #234)

mod json;

use std::process::ExitCode;
use std::sync::Arc;
use std::thread;

use telepad_core::model::{human_kb, human_uptime};
use telepad_core::{collector, open_workspace, update};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut cfg, mut db, mut json, mut aliases) = (None, None, false, Vec::new());
    let mut check_update = false;
    let mut logins = false;
    let mut local = false;
    let mut portainer: Option<String> = None;
    let mut stack: Option<String> = None;
    let mut export: Option<String> = None;
    let mut with_history = false;
    let mut security = false;
    let mut hunt = false;
    let mut certs = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => cfg = args.next(),
            "--db" => db = args.next(),
            "--json" => json = true,
            "--check-update" => check_update = true,
            "--logins" => logins = true,
            "--local" => local = true,
            "--portainer" => portainer = args.next(),
            "--stack" => stack = args.next(),
            "--export-config" => export = args.next(),
            "--with-history" => with_history = true,
            "--security" => security = true,
            "--hunt" => hunt = true,
            "--certs" => certs = true,
            "-h" | "--help" => {
                println!(
                    "telepad-check [--db <telepad.db>] [--config <ssh config>] [--json] [alias ...]
\n                     telepad-check [--db <telepad.db>] --check-update\n                     telepad-check --local [--json]\n                     telepad-check [--db <telepad.db>] --portainer <name> [--json]\n                     telepad-check [--db <telepad.db>] --export-config <file.zip> [--with-history]\n                     telepad-check [--db <telepad.db>] --security [--json] [alias ...]\n                     telepad-check [--db <telepad.db>] --hunt [--json] all|alias ...\n                     telepad-check [--db <telepad.db>] --certs [--json] [alias ...]"
                );
                return ExitCode::SUCCESS;
            }
            _ => aliases.push(a),
        }
    }
    if local {
        let r = telepad_core::local::collect(true).map_err(collector::ReadError::other);
        return report(&[(telepad_core::config::HostEntry::local(), r)], json);
    }
    let ws = match open_workspace(cfg.as_deref(), db.as_deref()) {
        Ok(w) => w,
        Err(telepad_core::OpenError::NewerSchema(n)) => {
            eprintln!("{}", n.explanation());
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if let Some(src) = &ws.imported_from {
        eprintln!(
            "created {} from {}",
            ws.store.path().display(),
            src.display()
        );
    }
    if check_update {
        return run_check_update(&ws);
    }
    if let Some(out) = export {
        let p = telepad_core::config_bundle::Paths::for_db(
            ws.store.path(),
            &ws.ssh_config,
            cfg.as_deref(),
            None,
            None,
            None,
        );
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        return match telepad_core::config_bundle::export_headless(
            &ws.store,
            &p,
            std::path::Path::new(&out),
            with_history,
            now,
        ) {
            Ok(c) => {
                println!(
                    "wrote {out}: {} hosts, {} settings, {} database connections, {} workspaces{}",
                    c.inventory.hosts.len(),
                    c.settings.len(),
                    c.db_connections.len(),
                    c.workspaces.custom.len() + 1,
                    if with_history { ", history" } else { "" }
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(name) = portainer {
        return run_portainer(&ws, &name, stack.as_deref(), json);
    }
    if hunt && aliases.iter().any(|a| a == "all") {
        aliases.clear();
    }
    let hosts: Vec<_> = match ws.store.checked_hosts() {
        Ok((h, refused)) => {
            if !refused.is_empty() {
                eprintln!("left out, their name is not a valid alias: {refused:?}");
            }
            h.into_iter()
                .filter(|h| !h.unmonitored || !aliases.is_empty())
                .collect()
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let selected: Vec<_> = if aliases.is_empty() {
        hosts
    } else {
        let unknown: Vec<_> = aliases
            .iter()
            .filter(|a| !hosts.iter().any(|h| &h.alias == *a))
            .collect();
        if !unknown.is_empty() {
            eprintln!("unknown host alias: {unknown:?}");
            return ExitCode::from(2);
        }
        hosts
            .into_iter()
            .filter(|h| aliases.iter().any(|a| *a == h.alias))
            .collect()
    };

    let settings = Arc::new(ws.settings());
    if logins {
        return run_logins(&settings, &selected);
    }
    if certs {
        let ssh: Vec<_> = selected
            .into_iter()
            .filter(|h| h.access == telepad_core::config::Access::Ssh)
            .collect();
        return run_certs(&ws, &settings, ssh, json);
    }
    if security || hunt {
        let ssh: Vec<_> = selected
            .into_iter()
            .filter(|h| h.access == telepad_core::config::Access::Ssh)
            .collect();
        return if hunt {
            run_hunt(&ws, &settings, ssh, json)
        } else {
            run_security(&ws, &settings, ssh, json)
        };
    }
    let handles: Vec<_> = selected
        .into_iter()
        .map(|h| {
            let s = settings.clone();
            thread::spawn(move || {
                let r = collector::collect_one(&s, &h);
                (h, r)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().filter_map(|t| t.join().ok()).collect();
    report(&results, json)
}

type Collected = (
    telepad_core::config::HostEntry,
    Result<telepad_core::model::HostReport, collector::ReadError>,
);

/// Print the results (text or JSON); fails when any host failed.
fn report(results: &[Collected], json: bool) -> ExitCode {
    let failed = results.iter().filter(|(_, r)| r.is_err()).count();

    if json {
        let v: Vec<_> = results
            .iter()
            .map(|(h, r)| match r {
                Ok(rep) => serde_json::json!({"alias": h.alias, "host": h.hostname, "ok": true, "report": json::HostReport::from(rep.clone())}),
                Err(e) => serde_json::json!({"alias": h.alias, "host": h.hostname, "ok": false, "error": e.text}),
            })
            .collect();
        match serde_json::to_string_pretty(&v) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("{e}"),
        }
    } else {
        for (h, r) in results {
            println!("== {} ({})", h.alias, h.target());
            match r {
                Err(e) => println!("   ERROR: {e}"),
                Ok(r) if r.rdp_only => {
                    let ping = r
                        .ping_ms
                        .map_or("no reply".into(), |ms| format!("{ms:.0} ms"));
                    let rdp = if r.rdp_open { "open" } else { "closed" };
                    println!("   RDP-only: ping {ping}, RDP port {} {rdp}", h.port);
                }
                Ok(r) => {
                    println!(
                        "   OS      : {} [{} {} {}]",
                        r.os_pretty, r.os_type, r.kernel, r.arch
                    );
                    if let Some(u) = r.uptime_secs {
                        println!("   Uptime  : {}", human_uptime(u));
                    }
                    println!(
                        "   CPU     : {}  usage {}  load {}",
                        r.cpu_text().unwrap_or_else(|| "not reported".into()),
                        r.cpu_usage_pct.map_or("?".into(), |c| format!("{c:.1}%")),
                        r.load_avg
                            .map_or("?".into(), |l| format!("{} {} {}", l[0], l[1], l[2]))
                    );
                    if let Some(m) = &r.memory {
                        println!(
                            "   Memory  : {} / {} ({:.1}%)",
                            human_kb(m.used_kb()),
                            human_kb(m.total_kb),
                            m.used_pct()
                        );
                    }
                    for d in &r.disks {
                        println!(
                            "   Disk    : {:<20} {} / {} ({:.1}%)",
                            d.mount,
                            human_kb(d.used_kb),
                            human_kb(d.total_kb),
                            d.used_pct()
                        );
                    }
                    for a in &r.addresses {
                        println!("   IP      : {:<12} {}", a.interface, a.address);
                    }
                    if let Some(e) = &r.bmc_error {
                        println!("   BMC     : not readable: {e}");
                    }
                    for s in &r.sensors {
                        println!(
                            "   Sensor  : {} {} = {}",
                            s.chip,
                            s.label,
                            s.kind.format(s.value)
                        );
                    }
                    if let Some(n) = &r.sensors_note {
                        println!("   Sensors : {n}");
                    }
                    for g in r.graphics() {
                        println!("   GPU     : {}", g.summary());
                    }
                    if r.maintenance.last_update.is_some() || r.security.is_some() {
                        let on = |v: Option<bool>| match v {
                            Some(true) => "on",
                            Some(false) => "OFF",
                            None => "unknown",
                        };
                        println!(
                            "   Windows Update: {} pending, last installed {}",
                            r.maintenance.updates.map_or("?".into(), |n| n.to_string()),
                            r.maintenance.last_update.as_deref().unwrap_or("?")
                        );
                        if let Some(s) = &r.security {
                            if let Some(a) = s.active_antivirus() {
                                println!(
                                    "   Antivirus: {} definitions {} updated {}{}",
                                    a.name,
                                    a.version.as_deref().unwrap_or("?"),
                                    a.updated.as_deref().unwrap_or("?"),
                                    if s.definitions_stale() {
                                        " (OUT OF DATE)"
                                    } else {
                                        ""
                                    }
                                );
                            }
                            println!(
                                "   Security: virus & threat {}, firewall {}, app & browser control {}",
                                on(s.virus_protection()),
                                on(s.firewall()),
                                on(s.app_control)
                            );
                        }
                    }
                    if let Some(apps) = &r.apps {
                        println!("   Apps    : {} installed applications", apps.len());
                    }
                    if let Some(e) = &r.features_error {
                        println!("   Features: not read: {e}");
                    }
                    for f in r.features.iter().flatten() {
                        let note = f.risk().map(|w| format!(" - {w}")).unwrap_or_default();
                        let (state, name) = (f.state.label(), f.name.as_str());
                        println!("   Feature : {state:<17} {} ({name}){note}", f.title);
                    }
                    match &r.docker.unavailable {
                        Some(why) => println!("   Docker  : {why}"),
                        None => {
                            println!("   Runtime : {}", r.docker.runtime);
                            for (role, c) in r.docker.portainer() {
                                println!(
                                    "   Portainer: {role:?} ({}) socket={}",
                                    c.name, c.mounts_socket
                                );
                            }
                            for (stack, cs) in r.docker.stacks() {
                                println!(
                                    "   Stack   : {} — {:?}",
                                    if stack.is_empty() {
                                        "(standalone)"
                                    } else {
                                        stack
                                    },
                                    r.docker.stack_manager(&cs)
                                );
                                for c in cs {
                                    let ips: Vec<_> = c
                                        .networks
                                        .iter()
                                        .map(|(n, ip)| format!("{n}={ip}"))
                                        .collect();
                                    println!(
                                        "             {:<28} {:<8} {} | {}",
                                        c.name,
                                        c.state,
                                        ips.join(","),
                                        c.ports
                                    );
                                }
                            }
                        }
                    }
                    let usage = r.port_usage();
                    let nginx: Vec<String> = usage
                        .iter()
                        .filter(|u| u.nginx && u.proto == "tcp")
                        .map(|u| u.port.to_string())
                        .collect();
                    println!(
                        "   Ports   : {} in use; nginx: {}",
                        usage.len(),
                        nginx.join(", ")
                    );
                }
            }
        }
        println!("\n{} host(s), {} failed", results.len(), failed);
    }
    if failed > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Exit 0 = up to date, 10 = newer release available, 2 = check failed.
fn run_check_update(ws: &telepad_core::Workspace) -> ExitCode {
    let cfg = match ws.store.update_config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("update settings: {e}");
            return ExitCode::from(2);
        }
    };
    let repo = cfg.repo.clone();
    match update::Updater::new(cfg).check() {
        Ok(c) => {
            println!(
                "installed {}, latest {} on github.com/{repo}; download: {}",
                update::CURRENT_VERSION,
                c.version,
                c.asset
                    .as_ref()
                    .map_or("none for this platform".to_string(), |a| a.name.clone())
            );
            if c.newer {
                println!("update available");
                ExitCode::from(10)
            } else {
                println!("up to date");
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("update check failed (github.com/{repo}): {e}");
            ExitCode::from(2)
        }
    }
}

/// `--portainer`: read a registered Portainer (#171) like its page does:
/// through the tunnel, token from the OS password store, `GET`s only.
fn run_portainer(
    ws: &telepad_core::Workspace,
    name: &str,
    stack: Option<&str>,
    json: bool,
) -> ExitCode {
    use telepad_core::portainer as pc;
    let list = match ws.store.portainers() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let Some(p) = list.iter().find(|p| p.name.eq_ignore_ascii_case(name)) else {
        let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
        eprintln!("no Portainer named {name}; registered: {names:?}");
        return ExitCode::from(2);
    };
    let hosts = ws.store.hosts().unwrap_or_default();
    let Some(host) = hosts.iter().find(|h| h.alias == p.alias) else {
        eprintln!("host {} of Portainer {} is not in Telepad", p.alias, p.name);
        return ExitCode::from(2);
    };
    let token = match pc::load_token(&p.name) {
        Ok(Some(t)) => t,
        Ok(None) => {
            eprintln!("{}", pc::ReadError::NoToken);
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("password store: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(sname) = stack {
        return run_portainer_stack(ws, host, p, &token, sname);
    }
    match pc::read(&ws.settings(), host, p, &token, None) {
        Ok((snap, seen)) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"portainer": p.name, "host": p.alias, "certificate": seen, "snapshot": json::Snapshot::from(snap)})
                );
                return ExitCode::SUCCESS;
            }
            println!(
                "Portainer {} on {} port {}: version {}",
                p.name, p.alias, p.port, snap.version
            );
            if let Some(fp) = &seen {
                let pinned = if p.fingerprint.is_empty() {
                    "not pinned yet (the app pins it on its first read)"
                } else if p.fingerprint.eq_ignore_ascii_case(fp) {
                    "pinned"
                } else {
                    "differs from the pinned one"
                };
                println!("  certificate {} ({pinned})", pc::short_fp(fp));
            }
            for e in &snap.environments {
                let up = match e.up {
                    Some(true) => "up",
                    Some(false) => "down",
                    None => "?",
                };
                let on = pc::env_host(e, &p.alias, &hosts)
                    .map(|h| format!(" -> {}", h.alias))
                    .unwrap_or_default();
                println!(
                    "  [{}] {} ({}, {up}) {}{on}",
                    e.id,
                    e.name,
                    e.kind_name(),
                    e.url
                );
                for s in snap.stacks.iter().filter(|s| s.env == e.id) {
                    let state = match s.active {
                        Some(true) => "active",
                        Some(false) => "inactive",
                        None => "?",
                    };
                    println!("      stack {} ({}, {state})", s.name, s.kind_name());
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Portainer {}: {e}", p.name);
            ExitCode::from(1)
        }
    }
}

/// `--portainer <name> --stack <stack>`: one stack as the editor reads it
/// (#173), read-only: variable names (never values), the compose file's
/// size and the stack's containers.
fn run_portainer_stack(
    ws: &telepad_core::Workspace,
    host: &telepad_core::config::HostEntry,
    p: &telepad_core::portainer::Portainer,
    token: &telepad_core::secret::Secret,
    sname: &str,
) -> ExitCode {
    use telepad_core::portainer as pc;
    let run = || -> Result<(), pc::ReadError> {
        let conn = pc::Conn::open(&ws.settings(), host, p, token, None)?;
        let snap = pc::read(&ws.settings(), host, p, token, None)?.0;
        let stacks: Vec<_> = snap
            .stacks
            .iter()
            .filter(|s| s.name.eq_ignore_ascii_case(sname))
            .collect();
        if stacks.is_empty() {
            return Err(pc::ReadError::Other(format!("no stack named {sname}")));
        }
        for s in stacks {
            let d = match conn.stack(s.id) {
                Ok(d) => d,
                Err(e) => {
                    println!("stack {} (id {}): {e}", s.name, s.id);
                    continue;
                }
            };
            let env = snap.environments.iter().find(|e| e.id == s.env);
            println!(
                "stack {} (id {}, {}, env [{}] {}, updated {:?}{})",
                d.name,
                d.id,
                s.kind_name(),
                s.env,
                env.map_or("?", |e| e.name.as_str()),
                d.updated,
                d.git
                    .as_ref()
                    .map_or(String::new(), |g| format!(", git {g}"))
            );
            let names: Vec<&str> = d.env.iter().map(|v| v.name.as_str()).collect();
            println!("  variables: {names:?}");
            println!(
                "  compose file: {} lines, {} bytes",
                d.file.lines().count(),
                d.file.len()
            );
            if let Some(why) = pc::stack_locked(s, env) {
                println!("  locked: {why}");
            }
            match conn.stack_containers(s) {
                Ok(list) => {
                    for c in list {
                        println!(
                            "  container {} ({}) {} [{}] {}",
                            c.name, c.image, c.state, c.status, c.ports
                        );
                    }
                }
                Err(e) => println!("  containers: {e}"),
            }
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Portainer {}: {e}", p.name);
            ExitCode::from(1)
        }
    }
}

/// `--logins`: the Log info page's read (#126), newest 15 logins per host.
fn run_logins(s: &collector::SshSettings, hosts: &[telepad_core::config::HostEntry]) -> ExitCode {
    use telepad_core::login_log::{self, JournalAccess};
    let mut failed = false;
    for h in hosts {
        println!("== {} ({})", h.alias, h.target());
        let log = match login_log::read(s, h) {
            Ok(l) => l,
            Err(e) => {
                println!("   ERROR: {e}");
                failed = true;
                continue;
            }
        };
        let access = match log.access {
            JournalAccess::Readable => "readable",
            JournalAccess::Denied => "denied (Register Systemd Journal)",
            JournalAccess::NoJournal => "no journal on this host",
        };
        println!(
            "   user {} · groups {} · journal {access} · since {}",
            log.user,
            log.groups.join(" "),
            log.first.as_deref().unwrap_or("?")
        );
        let used = log.this_session().map(|l| l.fingerprint.clone());
        println!(
            "   logins {}{} · this session: {}",
            log.logins.len(),
            if log.truncated { " (limit)" } else { "" },
            used.as_deref().unwrap_or("not found")
        );
        for l in log.logins.iter().rev().take(15) {
            println!(
                "   {}  {:<10} {:<16} {:<10} {} {}",
                l.time, l.user, l.from, l.method, l.key_type, l.fingerprint
            );
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Security findings of each host (#235-#240): a full read, the integrity
/// and application jobs, the rules with this Telepad's settings, accept
/// marks, IOCs and approved baseline. Read-only. Exit 3 when an unaccepted
/// Fail was found, 1 when a host could not be read.
fn run_security(
    ws: &telepad_core::Workspace,
    s: &Arc<collector::SshSettings>,
    hosts: Vec<telepad_core::config::HostEntry>,
    json: bool,
) -> ExitCode {
    use telepad_core::security::{self as sec, Severity};
    let stored = match ws.store.security() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let up = telepad_core::strategy::strategy_path(ws.store.path(), None);
    let baselines = telepad_core::strategy::UpdateDb::open(&up)
        .and_then(|u| u.load_security())
        .map(|l| l.baselines)
        .unwrap_or_default();
    let local = std::fs::read_to_string(ws.ssh_config.with_file_name("security_rules.toml")).ok();
    let (rules, rules_err) = sec::profiles::merged(local.as_deref());
    if let Some(e) = rules_err {
        eprintln!("application rules: {e}");
    }
    let handles: Vec<_> = hosts
        .into_iter()
        .map(|h| {
            let s = s.clone();
            let rules = rules.clone();
            let opts = stored
                .hosts
                .get(h.alias.as_str())
                .cloned()
                .unwrap_or_default();
            thread::spawn(move || {
                let r = collector::collect_one(&s, &h);
                let integrity = collector::run_security_job(&s, &h, "integrity", &[])
                    .ok()
                    .and_then(|o| sec::parse::runs(&o).into_iter().next())
                    .map(|r| sec::parse::integrity(&r));
                let apps = r
                    .as_ref()
                    .ok()
                    .and_then(|r| r.sec_slow.as_ref())
                    .map(|s| s.apps.clone())
                    .unwrap_or_default();
                let data = sec::profiles::data_lines(&rules, &apps, &opts.profiles_off);
                let scan = collector::run_security_job(&s, &h, "appscan", &data)
                    .ok()
                    .and_then(|o| sec::parse::runs(&o).into_iter().next())
                    .map(|r| sec::parse::appscan(&r));
                (h, r, integrity, scan)
            })
        })
        .collect();
    let mut failed = false;
    let mut fail_found = false;
    let mut out = Vec::new();
    for t in handles {
        let Ok((h, r, integrity, scan)) = t.join() else {
            continue;
        };
        let report = match r {
            Ok(r) => r,
            Err(e) => {
                failed = true;
                out.push(serde_json::json!({"alias": h.alias, "ok": false, "error": e.text}));
                if !json {
                    println!("== {}\n   ERROR: {e}", h.alias);
                }
                continue;
            }
        };
        let empty = Default::default();
        let opts = stored
            .hosts
            .get(h.alias.as_str())
            .cloned()
            .unwrap_or_default();
        let streak = Default::default();
        let findings = sec::evaluate(&sec::Input {
            report: Some(&report),
            integrity: integrity.as_ref(),
            appscan: scan.as_ref(),
            baseline: baselines.get(h.alias.as_str()).unwrap_or(&empty),
            settings: &stored.settings,
            iocs: &stored.iocs,
            rules: &rules,
            mail_sender: opts.mail_sender,
            profiles_off: &opts.profiles_off,
            mailq_history: &[],
            cpu_streak: &streak,
            now: unix_now(),
        });
        let accepted = |f: &sec::Finding| {
            stored
                .accepts
                .iter()
                .any(|a| a.alias == h.alias && a.check == f.check && a.key == f.key)
        };
        fail_found |= findings
            .iter()
            .any(|f| f.severity == Severity::Fail && !accepted(f));
        if json {
            out.push(serde_json::json!({
                "alias": h.alias,
                "ok": true,
                "findings": findings.iter().map(|f| serde_json::json!({
                    "check": f.check,
                    "title": f.title(),
                    "severity": f.severity.title(),
                    "detail": f.detail,
                    "key": f.key,
                    "evidence": f.evidence,
                    "accepted": accepted(f),
                })).collect::<Vec<_>>(),
            }));
        } else {
            println!("== {} ({})", h.alias, h.target());
            for f in findings.iter().filter(|f| f.severity > Severity::Ok) {
                println!(
                    "   {:<17} {}: {}{}",
                    f.severity.title(),
                    f.title(),
                    f.detail,
                    if accepted(f) { " [accepted]" } else { "" }
                );
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    if failed {
        ExitCode::from(1)
    } else if fail_found {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

/// Search the IOC list on the hosts (#238), read-only.
fn run_hunt(
    ws: &telepad_core::Workspace,
    s: &Arc<collector::SshSettings>,
    hosts: Vec<telepad_core::config::HostEntry>,
    json: bool,
) -> ExitCode {
    use telepad_core::security::{self as sec, ioc};
    let iocs = match ws.store.security() {
        Ok(x) => x.iocs,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let data = ioc::hunt_data(&iocs, unix_now());
    if data.is_empty() {
        eprintln!("the IOC list has nothing a hunt can search for");
        return ExitCode::from(2);
    }
    let handles: Vec<_> = hosts
        .into_iter()
        .map(|h| {
            let (s, data) = (s.clone(), data.clone());
            thread::spawn(move || {
                let r = collector::run_security_job(&s, &h, "hunt", &data).map(|o| {
                    sec::parse::runs(&o)
                        .first()
                        .map(ioc::parse_hunt)
                        .unwrap_or_default()
                });
                (h, r)
            })
        })
        .collect();
    let mut failed = false;
    let mut out = Vec::new();
    let mut hits = 0;
    for t in handles {
        let Ok((h, r)) = t.join() else { continue };
        match r {
            Ok(v) => {
                hits += v.len();
                if !json {
                    println!("== {}: {} hit(s)", h.alias, v.len());
                    for x in &v {
                        println!("   {} {} — {}: {}", x.kind, x.value, x.place, x.evidence);
                    }
                }
                out.push(serde_json::json!({"alias": h.alias, "ok": true, "hits": v.into_iter().map(json::HuntHit::from).collect::<Vec<_>>()}));
            }
            Err(e) => {
                failed = true;
                if !json {
                    println!("== {}: ERROR {e}", h.alias);
                }
                out.push(serde_json::json!({"alias": h.alias, "ok": false, "error": e}));
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    if failed {
        ExitCode::from(1)
    } else if hits > 0 {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

/// TLS certificates of each host (#233, #234), read-only. Exit 3 when a
/// row is a Fail or Warn that is not marked expected, 1 when a host failed.
fn run_certs(
    ws: &telepad_core::Workspace,
    s: &Arc<collector::SshSettings>,
    hosts: Vec<telepad_core::config::HostEntry>,
    json: bool,
) -> ExitCode {
    use telepad_core::certs::{self, Mark};
    use telepad_core::security::{self as sec, Severity};
    let stored = match ws.store.security() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let handles: Vec<_> = hosts
        .into_iter()
        .map(|h| {
            let s = s.clone();
            let data = stored
                .cert_hosts
                .get(h.alias.as_str())
                .map(|o| o.data_lines())
                .unwrap_or_default();
            thread::spawn(move || {
                let r = collector::run_security_job(&s, &h, "certs", &data).map(|o| {
                    sec::parse::runs(&o)
                        .first()
                        .map(certs::parse)
                        .unwrap_or_default()
                });
                (h, r)
            })
        })
        .collect();
    let (mut failed, mut flagged, mut out) = (false, false, Vec::new());
    for t in handles {
        let Ok((h, r)) = t.join() else { continue };
        let read = match r {
            Ok(x) => x,
            Err(e) => {
                failed = true;
                if !json {
                    println!("== {}\n   ERROR: {e}", h.alias);
                }
                out.push(serde_json::json!({"alias": h.alias, "ok": false, "error": e}));
                continue;
            }
        };
        let now = read.meta.now.unwrap_or_else(unix_now);
        let mark = |c: &certs::Cert| {
            let has = |check: &str| {
                stored
                    .accepts
                    .iter()
                    .any(|a| a.alias == h.alias && a.check == check && a.key == c.key())
            };
            if has("cert_expected") {
                Mark::Expected
            } else if has("cert_watch") {
                Mark::Watch
            } else {
                Mark::None
            }
        };
        let rows = certs::evaluate(&read, &stored.cert_settings, &mark, now);
        flagged |= rows.iter().any(|r| r.severity >= Severity::Warn);
        if json {
            out.push(serde_json::json!({
                "alias": h.alias,
                "ok": true,
                "no_openssl": read.no_openssl,
                "noaccess": read.noaccess,
                "certificates": rows.iter().map(|r| {
                    let c = &read.certs[r.index];
                    serde_json::json!({
                        "where": c.place_text(),
                        "sni": c.sni,
                        "subject": c.subject,
                        "sans": c.sans,
                        "kind": c.kind().title(),
                        "issuer": c.issuer,
                        "not_after": c.not_after,
                        "days_left": c.days_left(now),
                        "sha256": c.sha256,
                        "severity": r.severity.title(),
                        "checks": r.checks,
                        "served": r.served,
                    })
                }).collect::<Vec<_>>(),
            }));
        } else {
            println!("== {} ({})", h.alias, h.target());
            if read.no_openssl {
                println!("   openssl is not installed on this host");
            }
            for r in &rows {
                let c = &read.certs[r.index];
                println!(
                    "   {:<5} {:<32} {:<26} {:<22} {:>5}d  {}",
                    r.severity.title(),
                    c.place_text(),
                    if c.sni.is_empty() {
                        c.cn()
                    } else {
                        c.sni.clone()
                    },
                    c.kind().title(),
                    c.days_left(now).map_or("?".into(), |d| d.to_string()),
                    r.checks.join("; ")
                );
            }
            for n in &read.noaccess {
                println!("   not readable: {n}");
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    if failed {
        ExitCode::from(1)
    } else if flagged {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}
