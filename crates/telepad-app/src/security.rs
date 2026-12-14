//! Security page (#235-#240): findings of every host, accept marks, the
//! approved baseline, the IOC list and Hunt, and the daily security jobs.
//! The rules live in `telepad_core::security`; this module keeps their inputs
//! (settings, accepts, baseline, IOCs, job results) and runs them after each
//! read. No I/O: storage, SSH and files are [`ScEffect`]s.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use telepad_core::config::HostEntry;
use telepad_core::history;
use telepad_core::security::baseline::{Baseline, Item};
use telepad_core::security::ioc::{HuntHit, Imported, Ioc, IocKind};
use telepad_core::security::profiles::Rule;
use telepad_core::security::{
    self as sec, Accept, AppScan, Finding, HostOpts, Integrity, Settings, Severity, Stored,
};

use crate::state::Model;
use crate::table::{Flag, FlagKind};

/// A security read that runs apart from the collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Job {
    /// Package file checksums (#237), daily.
    Integrity,
    /// Web roots, public folders, application rules (#240), daily.
    AppScan,
    /// Search for the IOC list (#238), on request.
    Hunt,
    /// TLS certificates on ports and in files (#233, #234), with the slow tier.
    Certs,
}

impl Job {
    pub fn mode(self) -> &'static str {
        match self {
            Job::Integrity => "integrity",
            Job::AppScan => "appscan",
            Job::Hunt => "hunt",
            Job::Certs => "certs",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Job::Integrity => "Package integrity",
            Job::AppScan => "Application scan",
            Job::Hunt => "Hunt",
            Job::Certs => "Certificate read",
        }
    }
}

/// One host's security state besides its report.
#[derive(Debug, Clone, Default)]
pub struct HostSec {
    /// Last results of the daily jobs, with when they were read (Unix s).
    pub integrity: Option<(Integrity, i64)>,
    pub appscan: Option<(AppScan, i64)>,
    pub running: BTreeSet<Job>,
    pub errors: BTreeMap<Job, String>,
    /// When the daily jobs last started this session.
    pub jobs_at: Option<Instant>,
    /// Mail queue counts of the last rounds (#235), oldest first.
    pub mailq_hist: Vec<u32>,
    /// Rounds in a row each busy process was busy (#237).
    pub cpu_streak: BTreeMap<String, u32>,
    /// Findings of the last Log info read (#239).
    pub log_findings: Vec<Finding>,
    /// Hits of the last Hunt (#238).
    pub hunt_hits: Vec<HuntHit>,
    /// Every finding, worst first (computed by [`refresh`]).
    pub findings: Vec<Finding>,
    /// First and last time each finding (`check|key`) was seen.
    pub seen: BTreeMap<String, (Instant, Instant)>,
}

/// A Hunt over several hosts (#238).
#[derive(Debug, Clone, Default)]
pub struct Hunt {
    pub id: u64,
    pub hosts: Vec<String>,
    pub done: BTreeSet<String>,
    pub failed: BTreeMap<String, String>,
    pub cancelled: bool,
    pub started: Option<Instant>,
    /// (alias, hit).
    pub hits: Vec<(String, HuntHit)>,
    pub searched: usize,
}

impl Hunt {
    pub fn finished(&self) -> bool {
        self.cancelled || self.done.len() + self.failed.len() >= self.hosts.len()
    }
}

#[derive(Debug, Clone, Default)]
pub struct SecModel {
    /// `telepad.db` part read (settings, accepts, IOCs, options).
    pub loaded: bool,
    pub settings: Settings,
    pub accepts: Vec<Accept>,
    pub iocs: Vec<Ioc>,
    pub opts: BTreeMap<String, HostOpts>,
    /// Shipped advisory rules + `security_rules.toml` (#240).
    pub rules: Vec<Rule>,
    pub rules_error: Option<String>,
    /// Approved baselines by alias (`update.db`, #237).
    pub baselines: BTreeMap<String, Baseline>,
    pub hosts: BTreeMap<String, HostSec>,
    /// Latest Unix time Telepad has seen (job results, host clocks).
    pub clock: i64,
    pub hunt: Option<Hunt>,
    pub hunt_next: u64,
    /// Certificates (#233, #234): thresholds, per-host options, last read
    /// (with when, Unix s) and its rows.
    pub cert_settings: telepad_core::certs::CertSettings,
    pub cert_opts: BTreeMap<String, telepad_core::certs::HostCertOpts>,
    pub certs: BTreeMap<String, (telepad_core::certs::CertRead, i64)>,
    pub cert_rows: BTreeMap<String, Vec<telepad_core::certs::Row>>,
}

impl SecModel {
    pub fn accepted(&self, alias: &str, f: &Finding) -> Option<&Accept> {
        self.accepts
            .iter()
            .find(|a| a.alias == alias && a.check == f.check && a.key == f.key)
    }

    pub fn host(&self, alias: &str) -> Option<&HostSec> {
        self.hosts.get(alias)
    }

    pub fn opts(&self, alias: &str) -> HostOpts {
        self.opts.get(alias).cloned().unwrap_or_default()
    }

    /// Worst severity and counts of a host, accepted findings apart.
    pub fn summary(&self, alias: &str) -> sec::Summary {
        let Some(h) = self.hosts.get(alias) else {
            return sec::Summary::default();
        };
        sec::Summary::of(
            h.findings
                .iter()
                .map(|f| (f, self.accepted(alias, f).is_some())),
        )
    }
}

/// The overview flag (#235): an unaccepted Fail, or an audit result that
/// stopped arriving.
pub fn flag(m: &Model, alias: &str) -> Option<Flag> {
    let h = m.security.hosts.get(alias)?;
    let shown: Vec<&Finding> = h
        .findings
        .iter()
        .filter(|f| {
            (f.severity.flags() || f.check == "audit_stale")
                && m.security.accepted(alias, f).is_none()
        })
        .collect();
    let first = shown.first()?;
    let more = if shown.len() > 1 {
        format!(" (+{} more)", shown.len() - 1)
    } else {
        String::new()
    };
    Some(Flag {
        kind: FlagKind::Security,
        severity: if shown.iter().any(|f| f.severity == Severity::Fail) {
            crate::table::Severity::Danger
        } else {
            crate::table::Severity::Warn
        },
        short: format!("security {}", shown.len()),
        detail: format!("{}: {}{more}", first.title(), first.detail),
    })
}

/// Host flags with the security (#235) and certificate (#233) flags in front.
pub fn state_flags(h: &crate::state::HostState) -> Vec<Flag> {
    let mut f = h
        .report
        .as_ref()
        .map(crate::table::host_flags)
        .unwrap_or_default();
    if let Some(c) = &h.cert_flag {
        f.insert(0, c.clone());
    }
    if let Some(s) = &h.security_flag {
        f.insert(0, s.clone());
    }
    f
}

/// Check ids of the certificate marks (kept as accept marks, #233).
pub const CERT_EXPECTED: &str = "cert_expected";
pub const CERT_WATCH: &str = "cert_watch";

/// Rows of the host's last certificate read and its overview flag.
pub fn refresh_certs(m: &mut Model, alias: &str) {
    use telepad_core::certs::{self, Mark};
    let Some((read, _)) = m.security.certs.get(alias) else {
        return;
    };
    let accepts = &m.security.accepts;
    let mark = |c: &certs::Cert| {
        let k = c.key();
        let has = |check: &str| {
            accepts
                .iter()
                .any(|a| a.alias == alias && a.check == check && a.key == k)
        };
        if has(CERT_EXPECTED) {
            Mark::Expected
        } else if has(CERT_WATCH) {
            Mark::Watch
        } else {
            Mark::None
        }
    };
    let rows = certs::evaluate(read, &m.security.cert_settings, &mark, m.security.clock);
    let flag = certs::worst(read, &rows).map(|(r, c)| {
        let n = rows.iter().filter(|x| x.severity >= Severity::Warn).count();
        Flag {
            kind: FlagKind::Certificate,
            severity: if r.severity == Severity::Fail {
                crate::table::Severity::Danger
            } else {
                crate::table::Severity::Warn
            },
            short: match c.days_left(m.security.clock) {
                Some(d) if d < 0 => "cert expired".into(),
                Some(d) if r.checks.first().is_some_and(|t| t.starts_with("expire")) => {
                    format!("cert {d}d")
                }
                _ => format!("cert {n}"),
            },
            detail: format!(
                "{} ({}): {}{}",
                c.place_text(),
                if c.sni.is_empty() {
                    c.cn()
                } else {
                    c.sni.clone()
                },
                r.checks.join("; "),
                if n > 1 {
                    format!(" (+{} more)", n - 1)
                } else {
                    String::new()
                }
            ),
        }
    });
    m.security.cert_rows.insert(alias.to_string(), rows);
    if let Some(h) = m.hosts.iter_mut().find(|h| h.entry.alias == alias) {
        h.cert_flag = flag;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecTab {
    #[default]
    Findings,
    Hosts,
    Iocs,
    Hunt,
    Settings,
}

/// What a Hunt searches.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HuntScope {
    #[default]
    All,
    Group(String),
    Cluster(String),
    Selected,
}

/// Security page form fields.
#[derive(Debug, Clone, Default)]
pub struct SecDraft {
    pub tab: SecTab,
    /// Show only this host's findings.
    pub host: Option<String>,
    pub show_accepted: bool,
    pub show_ok: bool,
    /// Selected finding (alias, check, key).
    pub selected: Option<(String, String, String)>,
    pub note: String,
    /// Settings form, as text so a half-typed number is kept.
    pub form: Option<SettingsForm>,
    pub form_error: Option<String>,
    pub ioc_kind: IocKind,
    pub ioc_value: String,
    pub ioc_note: String,
    pub ioc_expires: String,
    pub ioc_error: Option<String>,
    pub ioc_selected: BTreeSet<i64>,
    pub import_note: Option<String>,
    pub hunt_scope: HuntScope,
    pub hunt_hosts: BTreeSet<String>,
    /// Certificates page (#233): threshold form (LE warn, warn, fail days)
    /// and per-host option forms (ports, names, paths).
    pub cert_form: Option<[String; 3]>,
    pub cert_error: Option<String>,
    pub cert_host: BTreeMap<String, [String; 3]>,
    pub cert_host_error: Option<(String, String)>,
    /// Show rows that are fine too.
    pub cert_all: bool,
}

/// The Settings tab's form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsForm {
    /// `port name` per line.
    pub ports: String,
    pub mailq_warn: String,
    pub mailq_fail: String,
    pub audit_hours: String,
    pub cpu_pct: String,
    pub cpu_rounds: String,
    /// Program names, comma separated.
    pub risky: String,
    pub spray_addresses: String,
    pub spray_accounts: String,
    pub success_after: String,
    pub burst_logins: String,
    pub burst_secs: String,
}

impl SettingsForm {
    pub fn of(s: &Settings) -> Self {
        Self {
            ports: s
                .sensitive_ports
                .iter()
                .map(|(p, n)| format!("{p} {n}"))
                .collect::<Vec<_>>()
                .join("\n"),
            mailq_warn: s.mailq_warn.to_string(),
            mailq_fail: s.mailq_fail.to_string(),
            audit_hours: s.audit_max_age_hours.to_string(),
            cpu_pct: s.cpu_busy_pct.to_string(),
            cpu_rounds: s.cpu_busy_rounds.to_string(),
            risky: s.risky_sudo.join(", "),
            spray_addresses: s.spray_addresses.to_string(),
            spray_accounts: s.spray_accounts.to_string(),
            success_after: s.success_after.to_string(),
            burst_logins: s.burst_logins.to_string(),
            burst_secs: s.burst_secs.to_string(),
        }
    }

    pub fn settings(&self) -> Result<Settings, String> {
        let num = |t: &str, what: &str| -> Result<u32, String> {
            t.trim()
                .parse()
                .map_err(|_| format!("{what}: a whole number"))
        };
        let mut ports = Vec::new();
        for l in self.ports.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (p, n) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
            let p: u16 = p
                .parse()
                .map_err(|_| format!("Ports: \"{l}\" needs a port number first"))?;
            ports.push((p, n.trim().to_string()));
        }
        let s = Settings {
            sensitive_ports: ports,
            mailq_warn: num(&self.mailq_warn, "Mail queue Warn")?,
            mailq_fail: num(&self.mailq_fail, "Mail queue Fail")?,
            audit_max_age_hours: num(&self.audit_hours, "Audit result age")?,
            cpu_busy_pct: num(&self.cpu_pct, "CPU %")?,
            cpu_busy_rounds: num(&self.cpu_rounds, "CPU rounds")?,
            risky_sudo: self
                .risky
                .split([',', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            spray_addresses: num(&self.spray_addresses, "Spray: addresses")?,
            spray_accounts: num(&self.spray_accounts, "Spray: accounts")?,
            success_after: num(&self.success_after, "Success after failures")?,
            burst_logins: num(&self.burst_logins, "Burst: logins")?,
            burst_secs: num(&self.burst_secs, "Burst: seconds")?,
        };
        s.validate()?;
        Ok(s)
    }
}

/// IOC export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IocFormat {
    Csv,
    Text,
    Stix,
}

#[derive(Debug, Clone)]
pub enum ScMsg {
    Open,
    /// Open the page on one host's findings.
    OpenHost(String),
    Tab(SecTab),
    /// `telepad.db` part, local rules file text (or why it could not be
    /// read), and the time.
    Loaded {
        stored: Result<Stored, String>,
        local_rules: Option<Result<String, String>>,
        now: i64,
    },
    /// Run a job on a host now (host page / Security page buttons).
    RunJob {
        alias: String,
        job: Job,
    },
    JobDone {
        alias: String,
        job: Job,
        hunt: Option<u64>,
        result: Result<String, String>,
        at: i64,
    },
    Accept {
        alias: String,
        check: String,
        key: String,
        note: String,
    },
    Unaccept {
        alias: String,
        check: String,
        key: String,
    },
    Approve {
        alias: String,
        item: Item,
    },
    /// Approve everything the host shows now (#237).
    ApproveAll(String),
    SettingsSave,
    SettingsDefaults,
    IocAdd,
    IocDelete(Vec<i64>),
    IocImport,
    /// File text and its name (source), or why it could not be read.
    IocPicked(Result<(String, String), String>),
    IocExport(IocFormat),
    /// After a save: the IOC list as stored now.
    IocSaved(Result<Vec<Ioc>, String>),
    HuntStart(Vec<String>),
    HuntCancel,
    /// Set up / remove the read-only helper in a terminal (#236).
    Helper {
        alias: String,
        install: bool,
    },
    SetMailSender {
        alias: String,
        on: bool,
    },
    SetProfile {
        alias: String,
        profile: String,
        on: bool,
    },
    Saved(Result<(), String>),
    /// Certificates page (#233).
    CertOpen,
    CertSettingsSave,
    /// Save the host's extra ports / names / paths form.
    CertHostSave(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScEffect {
    /// Read the `telepad.db` part and `security_rules.toml` → [`ScMsg::Loaded`].
    Load,
    /// Run a security job on a host (background) → [`ScMsg::JobDone`].
    Job {
        host: HostEntry,
        job: Job,
        data: Vec<String>,
        hunt: Option<u64>,
    },
    /// Queued hunt jobs of this hunt do not start any more.
    CancelHunt(u64),
    SaveSettings(Settings),
    SaveAccept(Accept),
    DeleteAccept {
        alias: String,
        check: String,
        key: String,
    },
    /// → [`ScMsg::IocSaved`].
    SaveIocs(Vec<Ioc>),
    DeleteIocs(Vec<i64>),
    /// File dialog → [`ScMsg::IocPicked`] (nothing if cancelled).
    PickIocFile,
    /// Save dialog, then write `text`.
    SaveText {
        name: String,
        ext: &'static str,
        text: String,
    },
    SaveHostOpts {
        alias: String,
        opts: HostOpts,
    },
    /// `update.db`: approve items (stamped with the time by the runtime).
    Approve {
        alias: String,
        items: Vec<Item>,
    },
    SaveJob {
        alias: String,
        kind: String,
        json: String,
    },
    RenameBaseline {
        old: String,
        new: String,
    },
    /// Terminal with the helper's setup / removal script (#236).
    Terminal {
        host: HostEntry,
        install: bool,
    },
    /// Write an entry to `history.db`.
    Log(history::Entry),
    SaveCertSettings(telepad_core::certs::CertSettings),
    SaveCertHost {
        alias: String,
        opts: telepad_core::certs::HostCertOpts,
    },
}

/// Read results restored from `update.db` on start.
pub fn restore(m: &mut Model, loaded: &telepad_core::strategy::SecurityLoaded) {
    m.security.baselines = loaded.baselines.clone();
    for (alias, kind, json, at) in &loaded.jobs {
        let h = m.security.hosts.entry(alias.clone()).or_default();
        match kind.as_str() {
            "integrity" => h.integrity = sec::from_json(json).map(|x| (x, *at)),
            "appscan" => h.appscan = sec::from_json(json).map(|x| (x, *at)),
            "certs" => {
                if let Some(x) = sec::from_json(json) {
                    m.security.certs.insert(alias.clone(), (x, *at));
                }
            }
            _ => {}
        }
        m.security.clock = m.security.clock.max(*at);
    }
}

/// Run the rules for one host again.
pub fn refresh(m: &mut Model, alias: &str, now: Instant) {
    let report = m
        .hosts
        .iter()
        .find(|h| h.entry.alias == alias)
        .and_then(|h| h.shown().cloned());
    let s = &m.security;
    let empty = Baseline::default();
    let opts = s.opts(alias);
    let hs = s.hosts.get(alias).cloned().unwrap_or_default();
    let mut f = sec::evaluate(&sec::Input {
        report: report.as_ref(),
        integrity: hs.integrity.as_ref().map(|x| &x.0),
        appscan: hs.appscan.as_ref().map(|x| &x.0),
        baseline: s.baselines.get(alias).unwrap_or(&empty),
        settings: &s.settings,
        iocs: &s.iocs,
        rules: &s.rules,
        mail_sender: opts.mail_sender,
        profiles_off: &opts.profiles_off,
        // The last count is this round's queue: the rules compare the rounds before it.
        mailq_history: &hs.mailq_hist[..hs.mailq_hist.len().saturating_sub(1)],
        cpu_streak: &hs.cpu_streak,
        now: s.clock,
    });
    // Log findings of the last Log info read (#239), without pages approved since.
    let base = s.baselines.get(alias);
    f.extend(
        hs.log_findings
            .iter()
            .filter(|x| {
                x.approve.as_ref().is_none_or(|it| {
                    base.is_none_or(|b| b.diff(it) != telepad_core::security::baseline::Diff::Same)
                })
            })
            .cloned(),
    );
    for h in &hs.hunt_hits {
        f.push(
            Finding::new(
                "ioc_match",
                Severity::Fail,
                format!("hunt|{}|{}|{}", h.kind, h.value, h.place),
                format!(
                    "Hunt found {} {} in {}: {}",
                    h.kind,
                    h.value,
                    h.place,
                    h.evidence.chars().take(120).collect::<String>()
                ),
            )
            .evidence([h.evidence.clone()]),
        );
    }
    for (job, e) in &hs.errors {
        f.push(Finding::new(
            "read_access",
            Severity::Info,
            format!("job|{}", job.mode()),
            format!("{} could not run: {e}", job.title()),
        ));
    }
    f.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.check.cmp(&b.check))
    });
    let h = m.security.hosts.entry(alias.to_string()).or_default();
    let keys: BTreeSet<String> = f.iter().map(|x| format!("{}|{}", x.check, x.key)).collect();
    h.seen.retain(|k, _| keys.contains(k));
    for k in keys {
        h.seen
            .entry(k)
            .and_modify(|e| e.1 = now)
            .or_insert((now, now));
    }
    h.findings = f;
    let shown = flag(m, alias);
    if let Some(host) = m.hosts.iter_mut().find(|h| h.entry.alias == alias) {
        host.security_flag = shown;
    }
    refresh_certs(m, alias);
}

fn refresh_all(m: &mut Model, now: Instant) {
    let aliases: Vec<String> = m.hosts.iter().map(|h| h.entry.alias.clone()).collect();
    for a in aliases {
        refresh(m, &a, now);
    }
}

/// After a host was read (`collector::Update::Done` with a report): keep the
/// round's mail queue and busy processes, run the rules, and start the daily
/// jobs with the daily tier.
pub fn on_collected(
    m: &mut Model,
    alias: &str,
    daily: bool,
    slow: bool,
    now: Instant,
    fx: &mut Vec<crate::Effect>,
) {
    let Some(host) = m.hosts.iter().find(|h| h.entry.alias == alias) else {
        return;
    };
    let entry = host.entry.clone();
    let live = host.report.as_ref().and_then(|r| r.sec_live.clone());
    let pct = m.security.settings.cpu_busy_pct;
    {
        let h = m.security.hosts.entry(alias.to_string()).or_default();
        if let Some(l) = &live {
            if let Some(q) = &l.mailq {
                h.mailq_hist.push(q.count);
                let n = h.mailq_hist.len();
                if n > 6 {
                    h.mailq_hist.drain(..n - 6);
                }
            }
            let busy = sec::eval::cpu_keys(l, pct);
            h.cpu_streak.retain(|k, _| busy.contains(k));
            for k in busy {
                *h.cpu_streak.entry(k).or_insert(0) += 1;
            }
        }
    }
    if let Some(t) = live.as_ref().and_then(|l| l.meta.now) {
        m.security.clock = m.security.clock.max(t);
    }
    refresh(m, alias, now);
    if slow
        && entry.access != telepad_core::config::Access::Rdp
        && let Some(e) = start_job(m, &entry, Job::Certs, now)
    {
        fx.push(crate::Effect::Security(e));
    }
    if daily && entry.access != telepad_core::config::Access::Rdp {
        for job in [Job::Integrity, Job::AppScan] {
            if let Some(e) = start_job(m, &entry, job, now) {
                fx.push(crate::Effect::Security(e));
            }
        }
    }
}

/// The effect to run `job` on `entry` (None while it already runs).
fn start_job(m: &mut Model, entry: &HostEntry, job: Job, now: Instant) -> Option<ScEffect> {
    let alias = entry.alias.clone();
    let data = match job {
        Job::Integrity => Vec::new(),
        Job::AppScan => {
            let apps = m
                .hosts
                .iter()
                .find(|h| h.entry.alias == alias)
                .and_then(|h| h.shown())
                .and_then(|r| r.sec_slow.as_ref())
                .map(|s| s.apps.clone())
                .unwrap_or_default();
            let opts = m.security.opts(&alias);
            sec::profiles::data_lines(&m.security.rules, &apps, &opts.profiles_off)
        }
        Job::Hunt => sec::ioc::hunt_data(&m.security.iocs, m.security.clock),
        Job::Certs => m
            .security
            .cert_opts
            .get(&alias)
            .map(|o| o.data_lines())
            .unwrap_or_default(),
    };
    let h = m.security.hosts.entry(alias).or_default();
    if !h.running.insert(job) {
        return None;
    }
    h.jobs_at = Some(now);
    Some(ScEffect::Job {
        host: entry.clone(),
        job,
        data,
        hunt: None,
    })
}

fn entry_of(m: &Model, alias: &str) -> Option<HostEntry> {
    m.hosts
        .iter()
        .find(|h| h.entry.alias == alias)
        .map(|h| h.entry.clone())
}

/// A host was renamed: its security state follows it.
pub fn renamed(m: &mut Model, old: &str, new: &str, fx: &mut Vec<crate::Effect>) {
    if let Some(b) = m.security.baselines.remove(old) {
        m.security.baselines.insert(new.to_string(), b);
    }
    if let Some(h) = m.security.hosts.remove(old) {
        m.security.hosts.insert(new.to_string(), h);
    }
    if let Some(o) = m.security.opts.remove(old) {
        m.security.opts.insert(new.to_string(), o);
    }
    if let Some(o) = m.security.cert_opts.remove(old) {
        m.security.cert_opts.insert(new.to_string(), o);
    }
    if let Some(c) = m.security.certs.remove(old) {
        m.security.certs.insert(new.to_string(), c);
    }
    for a in m.security.accepts.iter_mut().filter(|a| a.alias == old) {
        a.alias = new.to_string();
    }
    fx.push(crate::Effect::Security(ScEffect::RenameBaseline {
        old: old.to_string(),
        new: new.to_string(),
    }));
}

fn log(title: String, host: &str, detail: String) -> ScEffect {
    ScEffect::Log(history::Entry {
        kind: history::Kind::Security,
        host: host.to_string(),
        title,
        detail,
        ..Default::default()
    })
}

/// Apply one Security message.
pub fn update(
    m: &mut Model,
    d: &mut SecDraft,
    msg: ScMsg,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
) -> Vec<crate::Effect> {
    let mut fx: Vec<ScEffect> = Vec::new();
    let mut outer: Vec<crate::Effect> = Vec::new();
    match msg {
        ScMsg::Open => {
            m.ws.open(crate::workspace::Win::Security);
            if !m.security.loaded {
                fx.push(ScEffect::Load);
            }
        }
        ScMsg::OpenHost(alias) => {
            d.host = Some(alias);
            d.tab = SecTab::Findings;
            m.ws.open(crate::workspace::Win::Security);
        }
        ScMsg::Tab(t) => {
            if t == SecTab::Settings && d.form.is_none() {
                d.form = Some(SettingsForm::of(&m.security.settings));
            }
            d.tab = t;
        }
        ScMsg::Loaded {
            stored,
            local_rules,
            now: t,
        } => {
            m.security.clock = m.security.clock.max(t);
            match stored {
                Ok(s) => {
                    m.security.settings = s.settings;
                    m.security.accepts = s.accepts;
                    m.security.iocs = s.iocs;
                    m.security.opts = s.hosts;
                    m.security.cert_settings = s.cert_settings;
                    m.security.cert_opts = s.cert_hosts;
                    m.security.loaded = true;
                }
                Err(e) => say(m, format!("Security settings could not be read: {e}")),
            }
            let (text, read_err) = match local_rules {
                Some(Ok(t)) => (Some(t), None),
                Some(Err(e)) => (None, Some(e)),
                None => (None, None),
            };
            let (rules, err) = sec::profiles::merged(text.as_deref());
            m.security.rules = rules;
            m.security.rules_error = err.or(read_err);
            refresh_all(m, now);
        }
        ScMsg::RunJob { alias, job } => match entry_of(m, &alias) {
            Some(e) => match start_job(m, &e, job, now) {
                Some(eff) => {
                    say(m, format!("{} started on {alias}", job.title()));
                    fx.push(eff);
                }
                None => say(m, format!("{} is already running on {alias}", job.title())),
            },
            None => say(m, format!("{alias} is gone")),
        },
        ScMsg::JobDone {
            alias,
            job,
            hunt,
            result,
            at,
        } => {
            m.security.clock = m.security.clock.max(at);
            let h = m.security.hosts.entry(alias.clone()).or_default();
            h.running.remove(&job);
            let run = result
                .as_ref()
                .ok()
                .and_then(|out| sec::parse::runs(out).into_iter().next());
            match (&result, run) {
                (Err(e), _) => {
                    h.errors.insert(job, e.clone());
                }
                (Ok(_), None) => {
                    h.errors
                        .insert(job, "the host did not answer the security read".into());
                }
                (Ok(_), Some(run)) => {
                    h.errors.remove(&job);
                    match job {
                        Job::Integrity => {
                            let x = sec::parse::integrity(&run);
                            if let Some(json) = sec::to_json(&x) {
                                fx.push(ScEffect::SaveJob {
                                    alias: alias.clone(),
                                    kind: "integrity".into(),
                                    json,
                                });
                            }
                            h.integrity = Some((x, at));
                        }
                        Job::AppScan => {
                            let x = sec::parse::appscan(&run);
                            if let Some(json) = sec::to_json(&x) {
                                fx.push(ScEffect::SaveJob {
                                    alias: alias.clone(),
                                    kind: "appscan".into(),
                                    json,
                                });
                            }
                            h.appscan = Some((x, at));
                        }
                        Job::Certs => {
                            let x = telepad_core::certs::parse(&run);
                            if let Some(json) = sec::to_json(&x) {
                                fx.push(ScEffect::SaveJob {
                                    alias: alias.clone(),
                                    kind: "certs".into(),
                                    json,
                                });
                            }
                            m.security.certs.insert(alias.clone(), (x, at));
                        }
                        Job::Hunt => {
                            let hits = sec::ioc::parse_hunt(&run);
                            h.hunt_hits = hits.clone();
                            if let Some(hu) = m.security.hunt.as_mut()
                                && Some(hu.id) == hunt
                            {
                                hu.hits.extend(hits.into_iter().map(|x| (alias.clone(), x)));
                            }
                        }
                    }
                }
            }
            if job == Job::Hunt
                && let Some(hu) = m.security.hunt.as_mut()
                && Some(hu.id) == hunt
            {
                match &result {
                    Ok(_) => {
                        hu.done.insert(alias.clone());
                    }
                    Err(e) => {
                        hu.failed.insert(alias.clone(), e.clone());
                    }
                }
                if hu.finished() {
                    let (n, hosts, hits) = (hu.searched, hu.hosts.len(), hu.hits.len());
                    fx.push(log(
                        format!("Hunt: {n} IOCs on {hosts} hosts, {hits} hits"),
                        "",
                        hu.hits
                            .iter()
                            .map(|(a, x)| format!("{a}: {} {} {}", x.kind, x.value, x.place))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ));
                }
            }
            refresh(m, &alias, now);
        }
        ScMsg::Accept {
            alias,
            check,
            key,
            note,
        } => {
            let a = Accept {
                alias: alias.clone(),
                check: check.clone(),
                key: key.clone(),
                note: note.trim().replace(['\n', '\r'], " "),
                who: String::new(),
                at: m.security.clock,
            };
            m.security
                .accepts
                .retain(|x| !(x.alias == alias && x.check == check && x.key == key));
            m.security.accepts.push(a.clone());
            fx.push(ScEffect::SaveAccept(a));
            refresh(m, &alias, now);
            fx.push(log(
                format!("Accepted {}", sec::check_title(&check)),
                &alias,
                format!("{key}\n{}", note.trim()),
            ));
            d.note.clear();
        }
        ScMsg::Unaccept { alias, check, key } => {
            m.security
                .accepts
                .retain(|x| !(x.alias == alias && x.check == check && x.key == key));
            fx.push(log(
                format!("Accept mark removed: {}", sec::check_title(&check)),
                &alias,
                key.clone(),
            ));
            fx.push(ScEffect::DeleteAccept {
                alias: alias.clone(),
                check,
                key,
            });
            refresh(m, &alias, now);
        }
        ScMsg::Approve { alias, item } => {
            let at = m.security.clock;
            m.security
                .baselines
                .entry(alias.clone())
                .or_default()
                .approve(&item, at);
            fx.push(log(
                format!("Approved {}", item.kind()),
                &alias,
                item.key.clone(),
            ));
            fx.push(ScEffect::Approve {
                alias: alias.clone(),
                items: vec![item],
            });
            refresh(m, &alias, now);
        }
        ScMsg::ApproveAll(alias) => {
            let report = m
                .hosts
                .iter()
                .find(|h| h.entry.alias == alias)
                .and_then(|h| h.shown().cloned());
            let scan = m
                .security
                .hosts
                .get(&alias)
                .and_then(|h| h.appscan.as_ref().map(|x| x.0.clone()));
            let all = sec::baseline::items(
                report.as_ref().and_then(|r| r.sec_slow.as_ref()),
                report.as_ref().and_then(|r| r.sec_live.as_ref()),
                scan.as_ref(),
            );
            if all.is_empty() {
                say(
                    m,
                    format!("Nothing to approve on {alias} yet: wait for its next read"),
                );
            } else {
                let items = sec::eval::approve_all_items(&all);
                let at = m.security.clock;
                let b = m.security.baselines.entry(alias.clone()).or_default();
                for it in &items {
                    b.approve(it, at);
                }
                fx.push(log(
                    format!("Approved all ({} items)", all.len()),
                    &alias,
                    all.iter()
                        .map(|i| i.key.clone())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
                fx.push(ScEffect::Approve {
                    alias: alias.clone(),
                    items,
                });
                say(m, format!("{alias}: {} items approved", all.len()));
                refresh(m, &alias, now);
            }
        }
        ScMsg::SettingsSave => {
            let form = d
                .form
                .get_or_insert_with(|| SettingsForm::of(&m.security.settings));
            match form.settings() {
                Ok(s) => {
                    d.form_error = None;
                    m.security.settings = s.clone();
                    fx.push(ScEffect::SaveSettings(s));
                    refresh_all(m, now);
                    say(m, "Security settings saved".into());
                }
                Err(e) => d.form_error = Some(e),
            }
        }
        ScMsg::SettingsDefaults => {
            d.form = Some(SettingsForm::of(&Settings::default()));
            d.form_error = None;
        }
        ScMsg::IocAdd => match Ioc::new(d.ioc_kind, &d.ioc_value) {
            Ok(mut i) => {
                i.note = d
                    .ioc_note
                    .trim()
                    .replace(['|', '\n', '\r', '\\', '\t'], " ");
                i.source = "added by hand".into();
                i.added = m.security.clock;
                i.expires = match d.ioc_expires.trim() {
                    "" => None,
                    t => match sec::parse::parse_datetime(t) {
                        Some(x) => Some(x),
                        None => {
                            d.ioc_error = Some("Expires: YYYY-MM-DD".into());
                            return wrap(fx, outer);
                        }
                    },
                };
                d.ioc_error = None;
                d.ioc_value.clear();
                d.ioc_note.clear();
                fx.push(ScEffect::SaveIocs(vec![i]));
            }
            Err(e) => d.ioc_error = Some(e),
        },
        ScMsg::IocDelete(ids) => {
            if !ids.is_empty() {
                m.security.iocs.retain(|i| !ids.contains(&i.id));
                d.ioc_selected.clear();
                fx.push(ScEffect::DeleteIocs(ids));
                refresh_all(m, now);
            }
        }
        ScMsg::IocImport => fx.push(ScEffect::PickIocFile),
        ScMsg::IocPicked(r) => match r {
            Ok((text, source)) => {
                let Imported { iocs, skipped } = sec::ioc::import(&text, &source);
                let n = iocs.len();
                let at = m.security.clock;
                let iocs: Vec<Ioc> = iocs
                    .into_iter()
                    .map(|mut i| {
                        i.added = at;
                        i
                    })
                    .collect();
                d.ioc_error = None;
                d.import_note = Some(if skipped.is_empty() {
                    format!("{n} IOCs imported from {source}")
                } else {
                    format!(
                        "{n} IOCs imported from {source}; {} skipped:\n{}",
                        skipped.len(),
                        skipped
                            .iter()
                            .take(20)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                });
                if n > 0 {
                    fx.push(ScEffect::SaveIocs(iocs));
                }
            }
            Err(e) => d.import_note = Some(e),
        },
        ScMsg::IocExport(f) => {
            let list = &m.security.iocs;
            let (text, ext, note) = match f {
                IocFormat::Csv => (sec::ioc::to_csv(list), "csv", None),
                IocFormat::Text => (sec::ioc::to_plain(list), "txt", None),
                IocFormat::Stix => {
                    let (t, left) = sec::ioc::to_stix(list, m.security.clock);
                    (
                        t,
                        "json",
                        (left > 0).then(|| {
                            format!("{left} IOCs left out: STIX patterns cannot express paths, process names or text")
                        }),
                    )
                }
            };
            if let Some(n) = note {
                say(m, n);
            }
            fx.push(ScEffect::SaveText {
                name: "telepad-iocs".into(),
                ext,
                text,
            });
        }
        ScMsg::IocSaved(r) => match r {
            Ok(list) => {
                m.security.iocs = list;
                refresh_all(m, now);
            }
            Err(e) => say(m, format!("IOCs not saved: {e}")),
        },
        ScMsg::HuntStart(aliases) => {
            let data = sec::ioc::hunt_data(&m.security.iocs, m.security.clock);
            if data.is_empty() {
                say(
                    m,
                    "Add IOCs first: the list has nothing a Hunt can search for".into(),
                );
                return wrap(fx, outer);
            }
            if aliases.is_empty() {
                say(m, "No hosts to search".into());
                return wrap(fx, outer);
            }
            if let Some(old) = m.security.hunt.as_ref().filter(|h| !h.finished()) {
                fx.push(ScEffect::CancelHunt(old.id));
            }
            m.security.hunt_next += 1;
            let id = m.security.hunt_next;
            let mut hosts = Vec::new();
            for a in &aliases {
                let Some(e) = entry_of(m, a) else { continue };
                if e.access == telepad_core::config::Access::Rdp {
                    continue;
                }
                hosts.push(a.clone());
                let h = m.security.hosts.entry(a.clone()).or_default();
                h.hunt_hits.clear();
                h.running.insert(Job::Hunt);
                fx.push(ScEffect::Job {
                    host: e,
                    job: Job::Hunt,
                    data: data.clone(),
                    hunt: Some(id),
                });
            }
            m.security.hunt = Some(Hunt {
                id,
                hosts,
                started: Some(now),
                searched: data.len(),
                ..Default::default()
            });
            d.tab = SecTab::Hunt;
        }
        ScMsg::HuntCancel => {
            if let Some(h) = m.security.hunt.as_mut()
                && !h.finished()
            {
                h.cancelled = true;
                let id = h.id;
                let pending: Vec<String> = h
                    .hosts
                    .iter()
                    .filter(|a| !h.done.contains(*a) && !h.failed.contains_key(*a))
                    .cloned()
                    .collect();
                for a in pending {
                    if let Some(x) = m.security.hosts.get_mut(&a) {
                        x.running.remove(&Job::Hunt);
                    }
                }
                fx.push(ScEffect::CancelHunt(id));
                say(
                    m,
                    "Hunt cancelled: hosts already searching finish, the rest do not start".into(),
                );
            }
        }
        ScMsg::Helper { alias, install } => match entry_of(m, &alias) {
            Some(host) => fx.push(ScEffect::Terminal { host, install }),
            None => say(m, format!("{alias} is gone")),
        },
        ScMsg::SetMailSender { alias, on } => {
            let mut o = m.security.opts(&alias);
            o.mail_sender = on;
            m.security.opts.insert(alias.clone(), o.clone());
            fx.push(ScEffect::SaveHostOpts {
                alias: alias.clone(),
                opts: o,
            });
            refresh(m, &alias, now);
        }
        ScMsg::SetProfile { alias, profile, on } => {
            let mut o = m.security.opts(&alias);
            o.profiles_off.retain(|p| *p != profile);
            if !on {
                o.profiles_off.push(profile);
                o.profiles_off.sort();
            }
            m.security.opts.insert(alias.clone(), o.clone());
            fx.push(ScEffect::SaveHostOpts {
                alias: alias.clone(),
                opts: o,
            });
            refresh(m, &alias, now);
        }
        ScMsg::Saved(r) => {
            if let Err(e) = r {
                say(m, format!("Security: not saved: {e}"));
            }
        }
        ScMsg::CertOpen => {
            m.ws.open(crate::workspace::Win::Certificates);
            if !m.security.loaded {
                fx.push(ScEffect::Load);
            }
        }
        ScMsg::CertSettingsSave => {
            let cs = m.security.cert_settings;
            let f = d.cert_form.get_or_insert_with(|| {
                [
                    cs.le_warn_days.to_string(),
                    cs.warn_days.to_string(),
                    cs.fail_days.to_string(),
                ]
            });
            let n = |t: &str, what: &str| -> Result<i64, String> {
                t.trim()
                    .parse()
                    .map_err(|_| format!("{what}: a whole number"))
            };
            let parsed = (|| {
                let s = telepad_core::certs::CertSettings {
                    le_warn_days: n(&f[0], "Let's Encrypt warn days")?,
                    warn_days: n(&f[1], "Warn days")?,
                    fail_days: n(&f[2], "Fail days")?,
                };
                s.validate().map(|()| s)
            })();
            match parsed {
                Ok(s) => {
                    d.cert_error = None;
                    m.security.cert_settings = s;
                    fx.push(ScEffect::SaveCertSettings(s));
                    let aliases: Vec<String> = m.security.certs.keys().cloned().collect();
                    for a in aliases {
                        refresh_certs(m, &a);
                    }
                    say(m, "Certificate thresholds saved".into());
                }
                Err(e) => d.cert_error = Some(e),
            }
        }
        ScMsg::CertHostSave(alias) => {
            let f = d.cert_host.get(&alias).cloned().unwrap_or_default();
            match telepad_core::certs::HostCertOpts::parse(&f[0], &f[1], &f[2]) {
                Ok(o) => {
                    d.cert_host_error = None;
                    m.security.cert_opts.insert(alias.clone(), o.clone());
                    fx.push(ScEffect::SaveCertHost {
                        alias: alias.clone(),
                        opts: o,
                    });
                    match entry_of(m, &alias).and_then(|e| start_job(m, &e, Job::Certs, now)) {
                        Some(e) => {
                            fx.push(e);
                            say(m, format!("{alias}: saved, reading its certificates"));
                        }
                        None => say(m, format!("{alias}: saved")),
                    }
                }
                Err(e) => d.cert_host_error = Some((alias, e)),
            }
        }
    }
    outer.extend(fx.into_iter().map(crate::Effect::Security));
    outer
}

fn wrap(fx: Vec<ScEffect>, mut outer: Vec<crate::Effect>) -> Vec<crate::Effect> {
    outer.extend(fx.into_iter().map(crate::Effect::Security));
    outer
}

/// Hosts a Hunt scope covers (SSH hosts only), in display order.
pub fn hunt_hosts(m: &Model, d: &SecDraft) -> Vec<String> {
    m.hosts
        .iter()
        .filter(|h| h.entry.access != telepad_core::config::Access::Rdp)
        .filter(|h| match &d.hunt_scope {
            HuntScope::All => true,
            HuntScope::Group(g) => h.entry.group == *g,
            HuntScope::Cluster(c) => h.entry.cluster == *c,
            HuntScope::Selected => d.hunt_hosts.contains(&h.entry.alias),
        })
        .map(|h| h.entry.alias.clone())
        .collect()
}
