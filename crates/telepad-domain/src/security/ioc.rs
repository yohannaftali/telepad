//! Indicators of compromise (#238): checked values, what matches, and the
//! answer of a Hunt. Import and export are `telepad_core::security::ioc`.

use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum IocKind {
    #[default]
    Ip,
    Cidr,
    Domain,
    Path,
    Name,
    Sha256,
    Proc,
    Text,
}

impl IocKind {
    pub const ALL: [IocKind; 8] = [
        IocKind::Ip,
        IocKind::Cidr,
        IocKind::Domain,
        IocKind::Path,
        IocKind::Name,
        IocKind::Sha256,
        IocKind::Proc,
        IocKind::Text,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            IocKind::Ip => "ip",
            IocKind::Cidr => "cidr",
            IocKind::Domain => "domain",
            IocKind::Path => "path",
            IocKind::Name => "name",
            IocKind::Sha256 => "sha256",
            IocKind::Proc => "proc",
            IocKind::Text => "text",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            IocKind::Ip => "Address",
            IocKind::Cidr => "Network",
            IocKind::Domain => "Domain",
            IocKind::Path => "File path",
            IocKind::Name => "File name",
            IocKind::Sha256 => "SHA-256",
            IocKind::Proc => "Process name",
            IocKind::Text => "Text",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        IocKind::ALL.into_iter().find(|k| {
            k.as_str() == s
                || k.title().to_ascii_lowercase() == s
                || (s == "ipv4" || s == "ipv6") && *k == IocKind::Ip
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ioc {
    /// Row id in `telepad.db`; 0 = not saved yet.
    pub id: i64,
    pub kind: IocKind,
    pub value: String,
    pub note: String,
    pub source: String,
    /// Unix seconds.
    pub added: i64,
    pub expires: Option<i64>,
}

impl Ioc {
    /// As a STIX 2.1 pattern; `None` for the kinds it cannot express.
    pub fn stix_pattern(&self) -> Option<String> {
        let v = &self.value;
        match self.kind {
            IocKind::Ip | IocKind::Cidr => {
                let t = if v.contains(':') {
                    "ipv6-addr"
                } else {
                    "ipv4-addr"
                };
                Some(format!("[{t}:value = '{v}']"))
            }
            IocKind::Domain => Some(format!("[domain-name:value = '{v}']")),
            IocKind::Name => Some(format!("[file:name = '{v}']")),
            IocKind::Sha256 => Some(format!("[file:hashes.'SHA-256' = '{v}']")),
            _ => None,
        }
    }

    pub fn new(kind: IocKind, value: &str) -> Result<Self, String> {
        Ok(Ioc {
            kind,
            value: validate(kind, value)?,
            ..Default::default()
        })
    }

    pub fn matches_ip(&self, ip: &str) -> bool {
        match self.kind {
            IocKind::Ip => self.value.eq_ignore_ascii_case(ip),
            IocKind::Cidr => cidr_contains(&self.value, ip),
            _ => false,
        }
    }

    /// Path, text and domain: contained; name: a path in `text` whose last
    /// part matches the name (`*` and `?` allowed).
    pub fn matches_text(&self, text: &str) -> bool {
        match self.kind {
            IocKind::Path | IocKind::Text => text.contains(&self.value),
            IocKind::Domain => text
                .to_ascii_lowercase()
                .contains(&self.value.to_ascii_lowercase()),
            IocKind::Name => text
                .split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '=')
                .any(|w| glob(&self.value, w.rsplit('/').next().unwrap_or(w))),
            _ => false,
        }
    }
}

/// Characters no IOC value may hold: the Hunt passes values as data lines
/// (`kind|value`), and awk would read backslashes as escapes.
pub const FORBIDDEN: &[char] = &['|', '\n', '\r', '\\', '\0', '\t'];

/// Check and normalise a value of `kind`.
pub fn validate(kind: IocKind, value: &str) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty() {
        return Err("Empty value".into());
    }
    if v.len() > 512 {
        return Err("Longer than 512 characters".into());
    }
    if v.contains(FORBIDDEN) {
        return Err("Contains |, a backslash, a tab or a line break".into());
    }
    match kind {
        IocKind::Ip => v
            .parse::<std::net::IpAddr>()
            .map(|a| a.to_string())
            .map_err(|_| format!("{v} is not an IPv4 or IPv6 address")),
        IocKind::Cidr => {
            let (a, n) = v
                .split_once('/')
                .ok_or("Network as address/prefix, e.g. 198.51.100.0/24")?;
            let ip: std::net::IpAddr = a.parse().map_err(|_| format!("{a} is not an address"))?;
            let n: u8 = n
                .parse()
                .map_err(|_| format!("{n} is not a prefix length"))?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            if n > max {
                return Err(format!("Prefix /{n} is longer than /{max}"));
            }
            Ok(format!("{ip}/{n}"))
        }
        IocKind::Domain => {
            let d = v.trim_end_matches('.').to_ascii_lowercase();
            let ok = d.contains('.')
                && d.split('.').all(|p| {
                    !p.is_empty()
                        && p.chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '*')
                });
            if ok {
                Ok(d)
            } else {
                Err(format!("{v} is not a domain name"))
            }
        }
        IocKind::Path => {
            if v.starts_with('/') && !v.contains("/../") {
                Ok(v.to_string())
            } else {
                Err("A file path starts with / and has no /../".into())
            }
        }
        IocKind::Name => {
            if v.contains('/') || v == "*" || v == "." || v == ".." {
                Err("A file name has no / and is not just *".into())
            } else {
                Ok(v.to_string())
            }
        }
        IocKind::Sha256 => {
            let h = v.to_ascii_lowercase();
            if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) {
                Ok(h)
            } else {
                Err("SHA-256 is 64 hexadecimal characters".into())
            }
        }
        IocKind::Proc => {
            if v.chars().any(char::is_whitespace) || v.contains('/') {
                Err("A process name has no spaces or /".into())
            } else {
                Ok(v.to_string())
            }
        }
        IocKind::Text => {
            if v.len() < 4 {
                Err("Text needs at least 4 characters (it is searched in files and logs)".into())
            } else {
                Ok(v.to_string())
            }
        }
    }
}

/// Guess the kind of one plain-text value.
pub fn detect(v: &str) -> Option<IocKind> {
    let v = v.trim();
    if v.parse::<std::net::IpAddr>().is_ok() {
        return Some(IocKind::Ip);
    }
    if validate(IocKind::Cidr, v).is_ok() {
        return Some(IocKind::Cidr);
    }
    if validate(IocKind::Sha256, v).is_ok() {
        return Some(IocKind::Sha256);
    }
    if v.starts_with('/') {
        return Some(IocKind::Path);
    }
    if validate(IocKind::Domain, v).is_ok()
        && v.rsplit('.')
            .next()
            .is_some_and(|t| t.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return Some(IocKind::Domain);
    }
    None
}

fn cidr_contains(net: &str, ip: &str) -> bool {
    use std::net::IpAddr;
    let Some((a, n)) = net.split_once('/') else {
        return false;
    };
    let (Ok(a), Ok(n), Ok(ip)) = (a.parse::<IpAddr>(), n.parse::<u32>(), ip.parse::<IpAddr>())
    else {
        return false;
    };
    match (a, ip) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            let m = if n == 0 {
                0
            } else {
                u32::MAX << (32 - n.min(32))
            };
            (u32::from(a) & m) == (u32::from(b) & m)
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let m = if n == 0 {
                0
            } else {
                u128::MAX << (128 - n.min(128))
            };
            (u128::from(a) & m) == (u128::from(b) & m)
        }
        _ => false,
    }
}

/// `*` / `?` glob over a whole name.
pub fn glob(pat: &str, s: &str) -> bool {
    fn go(p: &[char], s: &[char]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let s: Vec<char> = s.chars().collect();
    go(&p, &s)
}

/// What an import produced: the IOCs and the lines it skipped (with why).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Imported {
    pub iocs: Vec<Ioc>,
    pub skipped: Vec<String>,
}

/// Data lines for the Hunt: `kind|value`; CIDR and expired IOCs are not
/// searched on hosts (networks are matched against connections only).
pub fn hunt_data(iocs: &[Ioc], now: i64) -> Vec<String> {
    iocs.iter()
        .filter(|i| i.expires.is_none_or(|e| e > now) && i.kind != IocKind::Cidr)
        .filter(|i| validate(i.kind, &i.value).is_ok())
        .map(|i| format!("{}|{}", i.kind.as_str(), i.value))
        .collect()
}

/// One thing the Hunt found on a host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HuntHit {
    pub kind: String,
    pub value: String,
    /// connection, process, found, or the file the line came from.
    pub place: String,
    pub evidence: String,
}

/// `H|kind|value|where|evidence` lines of a hunt run.
pub fn parse_hunt(r: &super::parse::Run) -> Vec<HuntHit> {
    r.get("HUNT")
        .iter()
        .filter_map(|l| {
            let mut p = l.strip_prefix("H|")?.splitn(4, '|');
            Some(HuntHit {
                kind: p.next()?.into(),
                value: p.next()?.into(),
                place: p.next()?.into(),
                evidence: super::mask(p.next().unwrap_or("").trim()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_validated_per_kind() {
        assert_eq!(
            validate(IocKind::Ip, " 198.51.100.7 ").unwrap(),
            "198.51.100.7"
        );
        assert!(validate(IocKind::Ip, "198.51.100.300").is_err());
        assert_eq!(
            validate(IocKind::Cidr, "192.0.2.0/24").unwrap(),
            "192.0.2.0/24"
        );
        assert!(validate(IocKind::Cidr, "192.0.2.0/33").is_err());
        assert_eq!(
            validate(IocKind::Domain, "Bad.Example.COM.").unwrap(),
            "bad.example.com"
        );
        assert!(validate(IocKind::Path, "tmp/x").is_err());
        assert!(validate(IocKind::Name, "*").is_err());
        assert!(validate(IocKind::Sha256, "abc").is_err());
        assert!(validate(IocKind::Proc, "k worker").is_err());
        assert!(
            validate(IocKind::Text, "a|b").is_err(),
            "no field separator"
        );
        assert!(validate(IocKind::Text, "x\\ny").is_err(), "no backslash");
        assert!(
            validate(IocKind::Text, "$(reboot)").is_ok(),
            "passed as data, never run"
        );
    }

    #[test]
    fn matching_ips_networks_names_and_text() {
        let net = Ioc::new(IocKind::Cidr, "198.51.100.0/24").unwrap();
        assert!(net.matches_ip("198.51.100.200"));
        assert!(!net.matches_ip("198.51.101.1"));
        let v6 = Ioc::new(IocKind::Cidr, "2001:db8::/32").unwrap();
        assert!(v6.matches_ip("2001:db8:1::5"));
        let name = Ioc::new(IocKind::Name, "watch*.sh").unwrap();
        assert!(name.matches_text("*/5 * * * * /root/.x/watchsoft.sh"));
        assert!(!name.matches_text("/usr/bin/watch"));
        let dom = Ioc::new(IocKind::Domain, "bad.example.net").unwrap();
        assert!(dom.matches_text("curl http://BAD.example.net/p"));
    }

    #[test]
    fn hunt_data_skips_networks_and_expired() {
        let mut old = Ioc::new(IocKind::Ip, "192.0.2.1").unwrap();
        old.expires = Some(10);
        let net = Ioc::new(IocKind::Cidr, "192.0.2.0/24").unwrap();
        let name = Ioc::new(IocKind::Name, "zz.jsp").unwrap();
        assert_eq!(
            hunt_data(&[old, net, name], 100),
            vec!["name|zz.jsp".to_string()]
        );
    }

    #[test]
    fn hunt_lines_parse() {
        let r = super::super::parse::runs(
            "===SECMETA===\nmode=hunt\n===HUNT===\nH|ip|198.51.100.7|connection|ESTAB 0 0 10.0.0.5:4444 198.51.100.7:443\nH|name|zz.jsp|found|/var/www/html/zz.jsp\n===SECEND===\n",
        );
        let h = parse_hunt(&r[0]);
        assert_eq!(h.len(), 2);
        assert_eq!(h[1].evidence, "/var/www/html/zz.jsp");
    }
}
