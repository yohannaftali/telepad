//! What a read of a host covers ([`Scope`]), what came of it, and what went
//! wrong ([`ReadError`]). The reading itself is `telepad_core::collector`.

use std::time::Duration;

use crate::config::HostEntry;
use crate::model::HostReport;
use crate::strategy::{SlowFacts, StaticFacts};

/// Which parts of the remote script one collection runs. Live metrics (uptime,
/// load, CPU, memory, disks, sensors, Docker, Swarm, Kubernetes) always run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    /// Hostname, OS release, kernel, architecture, CPU model (daily by default,
    /// see [`crate::strategy::Strategy`]).
    pub static_info: bool,
    /// IP addresses, listening ports, updates / reboot (every 6 hours by default).
    pub slow: bool,
    /// The host was down without a ping reply: ping first and skip ssh while it
    /// stays silent. When it answers, everything is collected.
    pub ping_first: bool,
}

impl Scope {
    pub const FULL: Self = Self {
        static_info: true,
        slow: true,
        ping_first: false,
    };
    pub const LIVE: Self = Self {
        static_info: false,
        slow: false,
        ping_first: false,
    };

    /// Fill what this collection skipped from the previous report of the same host.
    pub fn carry_over(self, new: &mut HostReport, prev: &HostReport) {
        if !self.static_info {
            StaticFacts::of(prev).apply(new);
        }
        if self.slow {
            // Parsed without the OS release: look the end of support up again.
            new.maintenance.end_of_support =
                crate::eol::end_of_support(&new.os_id, &new.os_version_id, &new.os_pretty)
                    .map(str::to_string);
        } else {
            SlowFacts::of(prev).apply(new);
        }
    }
}

/// One host to collect and how much of it.
#[derive(Debug, Clone)]
pub struct Job {
    pub host: HostEntry,
    pub scope: Scope,
}

/// Why a read failed, in one of a few kinds (#303): lists show the kind, the
/// host page the whole text. Decided where the error is made, never from its
/// text afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadErrorKind {
    /// Down, or no way to it: no ping reply and port closed, connection
    /// refused, no route, unknown host name.
    Unreachable,
    TimedOut,
    /// The host did not accept the key, or ssh ignored it.
    KeyRefused,
    HostKeyChanged,
    /// Logged in, but the script did not run (no `sh`, a restricted account).
    NoShell,
    /// More than any real answer: reading was stopped (#315).
    TooMuch,
    Other,
}

impl ReadErrorKind {
    /// Two or three words that fit a narrow column.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::TimedOut => "timed out",
            Self::KeyRefused => "key refused",
            Self::HostKeyChanged => "host key changed",
            Self::NoShell => "no shell",
            Self::TooMuch => "too much output",
            Self::Other => "read failed",
        }
    }
}

/// A failed read of a host: its kind and the whole message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{text}")]
pub struct ReadError {
    pub kind: ReadErrorKind,
    pub text: String,
}

impl ReadError {
    pub fn new(kind: ReadErrorKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }

    pub fn other(text: impl Into<String>) -> Self {
        Self::new(ReadErrorKind::Other, text)
    }

    /// With what the check after the failure found: a host that answers
    /// nothing is unreachable, however ssh put it.
    pub fn after(mut self, reach: Reach, host: &HostEntry) -> Self {
        self.text.push_str(&reach_text(reach, host));
        if reach == Reach::Silent {
            self.kind = ReadErrorKind::Unreachable;
        }
        self
    }
}

/// Result of `collect`.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub result: Result<HostReport, ReadError>,
    /// What actually ran: `ping_first` stays set only when ssh was skipped.
    pub scope: Scope,
    /// The "is it up" check after a failed or skipped ssh attempt;
    /// [`Reach::Unchecked`] when ssh worked.
    pub reach: Reach,
}

/// Is the host up, seen from this computer (#125)? ICMP ping first; hosts that
/// drop ping are tried with a TCP connect to their SSH port (opened and closed,
/// nothing sent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    /// Not checked (ssh worked, or an RDP probe).
    Unchecked,
    /// Answers ping (round trip in ms).
    Ping(f32),
    /// No ping reply, but the SSH port accepts connections.
    Port,
    /// No ping reply, and the SSH port is closed or was not tried.
    Silent,
    /// Behind `ProxyJump` / `ProxyCommand`: cannot be checked from here.
    Indirect,
}

impl Reach {
    /// The host is known to be up.
    pub fn up(self) -> bool {
        matches!(self, Self::Ping(_) | Self::Port)
    }
}

/// Port used for the TCP check: the host's SSH port, 22 when unset.
pub fn ssh_port(host: &HostEntry) -> u16 {
    if host.port == 0 { 22 } else { host.port }
}

/// Address used for ping and the TCP check: HostName, else the alias.
pub fn reach_target(host: &HostEntry) -> &str {
    if host.hostname.is_empty() {
        &host.alias
    } else {
        &host.hostname
    }
}

/// The text added to a failed collection for its reach.
pub fn reach_text(reach: Reach, host: &HostEntry) -> String {
    let port = ssh_port(host);
    match reach {
        Reach::Ping(ms) => format!(" (host answers ping, {ms:.0} ms)"),
        Reach::Port => format!(" (no ping reply, SSH port {port} open)"),
        Reach::Silent => format!(" (no ping reply, SSH port {port} closed)"),
        Reach::Indirect => " (behind ProxyJump / ProxyCommand: not checked directly)".into(),
        Reach::Unchecked => String::new(),
    }
}

#[derive(Debug, Clone)]
pub enum Update {
    Started(String),
    Done {
        alias: String,
        result: Result<Box<HostReport>, ReadError>,
        /// What ran (see [`Outcome::scope`]).
        scope: Scope,
        /// See [`Outcome::reach`].
        reach: Reach,
        elapsed: Duration,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_checks_the_ssh_port_of_the_host_name() {
        let mut h = HostEntry::new("web".parse().unwrap());
        assert_eq!(reach_target(&h), "web");
        assert_eq!(ssh_port(&h), 22);
        h.hostname = "192.0.2.10".into();
        h.port = 2222;
        assert_eq!(reach_target(&h), "192.0.2.10");
        assert_eq!(ssh_port(&h), 2222);
        h.port = 0;
        assert_eq!(ssh_port(&h), 22);
    }

    #[test]
    fn live_collection_keeps_static_and_slow_facts_from_the_previous_report() {
        let prev = HostReport {
            hostname: "web01".into(),
            os_pretty: "Ubuntu 22.04.4 LTS".into(),
            os_id: "ubuntu".into(),
            os_version_id: "22.04".into(),
            kernel: "5.15.0".into(),
            cpu_cores: Some(4),
            addresses: vec![crate::model::NetAddr {
                interface: "eth0".into(),
                family: "inet".into(),
                address: "192.0.2.10/24".into(),
            }],
            maintenance: crate::model::Maintenance {
                updates: Some(3),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut new = HostReport {
            uptime_secs: Some(100),
            ..Default::default()
        };
        Scope::LIVE.carry_over(&mut new, &prev);
        assert_eq!(new.hostname, "web01");
        assert_eq!(new.cpu_cores, Some(4));
        assert_eq!(new.addresses.len(), 1);
        assert_eq!(new.maintenance.updates, Some(3));
        assert_eq!(new.uptime_secs, Some(100));

        // Slow tier ran: its own results win, end of support comes from the kept OS.
        let mut new = HostReport::default();
        let slow = Scope {
            slow: true,
            ..Scope::LIVE
        };
        slow.carry_over(&mut new, &prev);
        assert!(new.addresses.is_empty());
        assert_eq!(new.maintenance.updates, None);
        assert_eq!(new.os_id, "ubuntu");
        assert!(new.maintenance.end_of_support.is_some());
    }
}
