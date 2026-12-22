//! Update Strategy (#122): how often each part is read, and the facts kept
//! between reads. `update.db` is `telepad_core::strategy`.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::{CoreKind, HostReport, Listener, Maintenance, NetAddr};
use crate::security::JobRead;

/// One automatic check: on / off and how often (seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Every {
    pub on: bool,
    pub secs: u32,
}

impl Every {
    pub fn every(self) -> Duration {
        Duration::from_secs(u64::from(self.secs))
    }
}

/// The checks Telepad runs by itself, and whether it runs them at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strategy {
    /// Nothing runs by itself (no SSH, no ping); Refresh still works.
    pub paused: bool,
    /// Ping every monitored host (no SSH); RDP-only hosts get their port probe.
    pub ping: Every,
    /// CPU, memory, disks, sensors, Docker / cluster.
    pub live: Every,
    /// IP addresses, listening ports, pending updates, reboot needed (`TP_SLOW`).
    pub slow: Every,
    /// Hostname, OS release, kernel, architecture, CPU model (`TP_STATIC`).
    pub static_info: Every,
    /// A down host (no ping reply, SSH port closed) is only checked; SSH is still tried this often
    /// (seconds), for hosts whose firewall drops ICMP.
    pub ssh_retry: u32,
}

impl Default for Strategy {
    fn default() -> Self {
        Self {
            paused: false,
            ping: Every { on: true, secs: 30 },
            live: Every { on: true, secs: 60 },
            slow: Every {
                on: true,
                secs: 6 * 3600,
            },
            static_info: Every {
                on: true,
                secs: 24 * 3600,
            },
            ssh_retry: 10 * 60,
        }
    }
}

/// Which interval a limit is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Ping,
    Live,
    Slow,
    Static,
    SshRetry,
}

impl Check {
    pub const ALL: [Check; 5] = [
        Check::Ping,
        Check::Live,
        Check::Slow,
        Check::Static,
        Check::SshRetry,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Check::Ping => "Ping",
            Check::Live => "Live metrics",
            Check::Slow => "Network & updates",
            Check::Static => "System info",
            Check::SshRetry => "Retry SSH for unreachable hosts",
        }
    }

    /// Allowed interval in seconds (inclusive).
    pub fn range(self) -> (u32, u32) {
        const DAY: u32 = 24 * 3600;
        match self {
            Check::Ping => (10, 3600),
            Check::Live => (15, DAY),
            Check::Slow | Check::Static => (60, 7 * DAY),
            Check::SshRetry => (60, DAY),
        }
    }
}

impl Strategy {
    pub fn secs(&self, c: Check) -> u32 {
        match c {
            Check::Ping => self.ping.secs,
            Check::Live => self.live.secs,
            Check::Slow => self.slow.secs,
            Check::Static => self.static_info.secs,
            Check::SshRetry => self.ssh_retry,
        }
    }

    pub fn ssh_retry_every(&self) -> Duration {
        Duration::from_secs(u64::from(self.ssh_retry))
    }

    /// Every interval within its [`Check::range`].
    pub fn validate(&self) -> Result<(), String> {
        for c in Check::ALL {
            let (lo, hi) = c.range();
            let s = self.secs(c);
            if !(lo..=hi).contains(&s) {
                return Err(format!(
                    "{}: every {} to {} (now {})",
                    c.title(),
                    human_secs(lo),
                    human_secs(hi),
                    human_secs(s)
                ));
            }
        }
        Ok(())
    }
}

/// `90` → `1 min 30 s`, `21600` → `6 h`.
pub fn human_secs(s: u32) -> String {
    let (d, h, m, sec) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    let parts: Vec<String> = [(d, "d"), (h, "h"), (m, "min"), (sec, "s")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, u)| format!("{n} {u}"))
        .collect();
    if parts.is_empty() {
        "0 s".into()
    } else {
        parts.join(" ")
    }
}

/// What the daily tier reads (`TP_STATIC`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StaticFacts {
    pub hostname: String,
    pub os_name: String,
    pub os_pretty: String,
    pub os_id: String,
    pub os_version_id: String,
    pub kernel: String,
    pub os_type: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: Option<u32>,
    /// Kinds of cores (#306).
    pub cpu_core_kinds: Vec<CoreKind>,
    /// Graphics adapters (#216).
    pub gpus: Vec<crate::gpu::Gpu>,
}

impl StaticFacts {
    pub fn of(r: &HostReport) -> Self {
        Self {
            hostname: r.hostname.clone(),
            os_name: r.os_name.clone(),
            os_pretty: r.os_pretty.clone(),
            os_id: r.os_id.clone(),
            os_version_id: r.os_version_id.clone(),
            kernel: r.kernel.clone(),
            os_type: r.os_type.clone(),
            arch: r.arch.clone(),
            cpu_model: r.cpu_model.clone(),
            cpu_cores: r.cpu_cores,
            cpu_core_kinds: r.cpu_core_kinds.clone(),
            gpus: r.gpus.clone(),
        }
    }

    pub fn apply(&self, r: &mut HostReport) {
        r.hostname.clone_from(&self.hostname);
        r.os_name.clone_from(&self.os_name);
        r.os_pretty.clone_from(&self.os_pretty);
        r.os_id.clone_from(&self.os_id);
        r.os_version_id.clone_from(&self.os_version_id);
        r.kernel.clone_from(&self.kernel);
        r.os_type.clone_from(&self.os_type);
        r.arch.clone_from(&self.arch);
        r.cpu_model.clone_from(&self.cpu_model);
        r.cpu_cores = self.cpu_cores;
        r.cpu_core_kinds.clone_from(&self.cpu_core_kinds);
        r.gpus.clone_from(&self.gpus);
    }
}

/// What the 6-hourly tier reads (`TP_SLOW`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlowFacts {
    pub addresses: Vec<NetAddr>,
    pub listeners: Vec<Listener>,
    pub maintenance: Maintenance,
    /// Security facts of the slow tier (#235-#240).
    pub security: Option<Box<crate::security::SlowSec>>,
}

impl SlowFacts {
    pub fn of(r: &HostReport) -> Self {
        Self {
            addresses: r.addresses.clone(),
            listeners: r.listeners.clone(),
            maintenance: r.maintenance.clone(),
            security: r.sec_slow.clone().map(Box::new),
        }
    }

    pub fn apply(&self, r: &mut HostReport) {
        r.addresses.clone_from(&self.addresses);
        r.listeners.clone_from(&self.listeners);
        r.maintenance.clone_from(&self.maintenance);
        r.sec_slow = self.security.as_deref().cloned();
    }
}

/// Facts of one host to keep: the tiers that were just read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub alias: String,
    pub static_info: Option<StaticFacts>,
    pub slow: Option<SlowFacts>,
}

/// One host's facts as saved, with their age when they were loaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedFacts {
    pub alias: String,
    pub static_info: Option<(StaticFacts, Duration)>,
    pub slow: Option<(SlowFacts, Duration)>,
}

/// What `update.db` holds, as read on start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    pub strategy: Strategy,
    pub facts: Vec<SavedFacts>,
    /// Hosts paused one by one (aliases).
    pub paused_hosts: Vec<String>,
    /// Security baselines and daily job results (#237, #240).
    pub security: SecurityLoaded,
}

/// The security part of `update.db`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SecurityLoaded {
    pub baselines: std::collections::BTreeMap<String, crate::security::baseline::Baseline>,
    /// (alias, last result, at).
    pub jobs: Vec<(String, JobRead, i64)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> HostReport {
        HostReport {
            hostname: "web01".into(),
            os_pretty: "Ubuntu 24.04.1 LTS".into(),
            os_id: "ubuntu".into(),
            os_version_id: "24.04".into(),
            kernel: "6.8.0-45-generic".into(),
            cpu_cores: Some(8),
            cpu_core_kinds: vec![CoreKind {
                name: "performance".into(),
                count: 8,
            }],
            addresses: vec![NetAddr {
                interface: "eth0".into(),
                family: "inet".into(),
                address: "192.0.2.10/24".into(),
            }],
            listeners: vec![Listener {
                proto: "tcp".into(),
                address: "0.0.0.0".into(),
                port: 22,
                process: String::new(),
            }],
            maintenance: Maintenance {
                updates: Some(5),
                reboot_required: Some(true),
                ..Default::default()
            },
            uptime_secs: Some(100),
            ..Default::default()
        }
    }

    #[test]
    fn validate_checks_every_range() {
        assert!(Strategy::default().validate().is_ok());
        let mut s = Strategy::default();
        s.ping.secs = 5;
        let e = s.validate().unwrap_err();
        assert!(e.starts_with("Ping"), "{e}");
        let mut s = Strategy::default();
        s.slow.secs = 8 * 24 * 3600;
        assert!(s.validate().unwrap_err().contains("7 d"));
        // Off still needs a valid interval (it is kept for when it is on again).
        let mut s = Strategy::default();
        s.live.on = false;
        s.live.secs = 0;
        assert!(s.validate().is_err());
    }

    #[test]
    fn human_secs_reads_well() {
        assert_eq!(human_secs(0), "0 s");
        assert_eq!(human_secs(30), "30 s");
        assert_eq!(human_secs(90), "1 min 30 s");
        assert_eq!(human_secs(6 * 3600), "6 h");
        assert_eq!(human_secs(7 * 86400), "7 d");
    }

    #[test]
    fn facts_apply_to_a_report() {
        let r = report();
        let mut new = HostReport {
            uptime_secs: Some(200),
            ..Default::default()
        };
        StaticFacts::of(&r).apply(&mut new);
        SlowFacts::of(&r).apply(&mut new);
        assert_eq!(new.kernel, "6.8.0-45-generic");
        assert_eq!(new.listeners.len(), 1);
        assert_eq!(new.maintenance.updates, Some(5));
        assert_eq!(new.uptime_secs, Some(200));
    }
}
