//! Indicators of compromise (#238): one central list, validated per kind,
//! imported / exported as CSV, plain text or STIX 2.1 indicators, matched
//! against live facts and searched for on hosts by a read-only Hunt.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
const FORBIDDEN: &[char] = &['|', '\n', '\r', '\\', '\0', '\t'];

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

/// Import CSV (`kind,value,note,expires`, header optional), STIX 2.1 JSON
/// or plain text (one value per line, kind detected), by content.
pub fn import(text: &str, source: &str) -> Imported {
    let t = text.trim_start_matches('\u{feff}').trim();
    let mut out = if t.starts_with('{') {
        import_stix(t)
    } else if t.lines().next().is_some_and(|l| l.contains(',')) {
        import_csv(t)
    } else {
        import_plain(t)
    };
    for i in &mut out.iocs {
        i.source = source.to_string();
    }
    out
}

fn import_plain(t: &str) -> Imported {
    let mut out = Imported::default();
    for l in t
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match detect(l).map(|k| Ioc::new(k, l)) {
            Some(Ok(i)) => out.iocs.push(i),
            Some(Err(e)) => out.skipped.push(format!("{l}: {e}")),
            None => out.skipped.push(format!(
                "{l}: kind not recognised (use CSV with a kind column)"
            )),
        }
    }
    out
}

fn import_csv(t: &str) -> Imported {
    let mut out = Imported::default();
    let mut r = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(t.as_bytes());
    for (n, rec) in r.records().enumerate() {
        let Ok(rec) = rec else {
            out.skipped.push(format!("line {}: not CSV", n + 1));
            continue;
        };
        let get = |i: usize| rec.get(i).unwrap_or("").trim().to_string();
        if n == 0 && get(0).eq_ignore_ascii_case("kind") {
            continue;
        }
        let Some(kind) =
            IocKind::parse(&get(0)).or_else(|| detect(&get(0)).filter(|_| get(1).is_empty()))
        else {
            out.skipped
                .push(format!("line {}: unknown kind \"{}\"", n + 1, get(0)));
            continue;
        };
        let value = if IocKind::parse(&get(0)).is_some() {
            get(1)
        } else {
            get(0)
        };
        match Ioc::new(kind, &value) {
            Ok(mut i) => {
                i.note = get(2).replace(FORBIDDEN, " ");
                i.expires = parse_date(&get(3));
                out.iocs.push(i);
            }
            Err(e) => out.skipped.push(format!("line {}: {value}: {e}", n + 1)),
        }
    }
    out
}

/// `YYYY-MM-DD` or Unix seconds.
fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.parse::<i64>()
        .ok()
        .or_else(|| super::parse::parse_datetime(s))
}

fn import_stix(t: &str) -> Imported {
    let mut out = Imported::default();
    let v: serde_json::Value = match serde_json::from_str(t) {
        Ok(v) => v,
        Err(e) => {
            out.skipped.push(format!("not JSON: {e}"));
            return out;
        }
    };
    let objects: Vec<serde_json::Value> = match v.get("objects") {
        Some(serde_json::Value::Array(a)) => a.clone(),
        _ => vec![v],
    };
    let re = regex::Regex::new(
        r#"(ipv4-addr|ipv6-addr|domain-name|file):(value|name|hashes\.'?SHA-?256'?)\s*=\s*'([^']+)'"#,
    )
    .ok();
    for o in objects
        .iter()
        .filter(|o| o.get("type").and_then(|t| t.as_str()) == Some("indicator"))
    {
        let pattern = o.get("pattern").and_then(|p| p.as_str()).unwrap_or("");
        let note = o
            .get("name")
            .or_else(|| o.get("description"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .replace(FORBIDDEN, " ");
        let expires = o
            .get("valid_until")
            .and_then(|d| d.as_str())
            .and_then(|d| super::parse::parse_datetime(&d.replace('Z', "")));
        let mut found = false;
        for c in re.iter().flat_map(|re| re.captures_iter(pattern)) {
            let (obj, prop, val) = (&c[1], &c[2], &c[3]);
            let kind = match (obj, prop) {
                ("ipv4-addr" | "ipv6-addr", "value") => {
                    if val.contains('/') {
                        IocKind::Cidr
                    } else {
                        IocKind::Ip
                    }
                }
                ("domain-name", "value") => IocKind::Domain,
                ("file", "name") => IocKind::Name,
                ("file", _) => IocKind::Sha256,
                _ => continue,
            };
            found = true;
            match Ioc::new(kind, val) {
                Ok(mut i) => {
                    i.note = note.clone();
                    i.expires = expires;
                    out.iocs.push(i);
                }
                Err(e) => out.skipped.push(format!("{val}: {e}")),
            }
        }
        if !found {
            out.skipped
                .push(format!("pattern not supported: {pattern}"));
        }
    }
    out
}

/// CSV with a header: kind, value, note, expires (YYYY-MM-DD), source.
pub fn to_csv(iocs: &[Ioc]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(["kind", "value", "note", "expires", "source"]);
    for i in iocs {
        let exp: String = i
            .expires
            .map(|e| crate::history::format_utc(e).chars().take(10).collect())
            .unwrap_or_default();
        let _ = w.write_record([
            i.kind.as_str(),
            &i.value,
            &defuse(&i.note),
            &exp,
            &defuse(&i.source),
        ]);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

/// Spreadsheet formula injection guard, as the history export does (#111).
fn defuse(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

pub fn to_plain(iocs: &[Ioc]) -> String {
    iocs.iter().map(|i| format!("{}\n", i.value)).collect()
}

/// STIX 2.1 bundle of indicators for the kinds STIX patterns can express
/// (addresses, networks, domains, file names, SHA-256); returns the JSON and
/// how many IOCs were left out.
pub fn to_stix(iocs: &[Ioc], now: i64) -> (String, usize) {
    let ts = format!("{}Z", crate::history::format_utc(now).replace(' ', "T"));
    let ts = if ts.len() == 17 {
        ts.replace('Z', ":00Z")
    } else {
        ts
    };
    let mut objects = Vec::new();
    let mut left = 0;
    for i in iocs {
        let Some(pattern) = i.stix_pattern() else {
            left += 1;
            continue;
        };
        let mut o = serde_json::json!({
            "type": "indicator",
            "spec_version": "2.1",
            "id": format!("indicator--{}", uuid5(&format!("{}|{}", i.kind.as_str(), i.value))),
            "created": ts,
            "modified": ts,
            "name": if i.note.is_empty() { i.value.clone() } else { i.note.clone() },
            "pattern": pattern,
            "pattern_type": "stix",
            "valid_from": ts,
        });
        if let Some(e) = i.expires {
            o["valid_until"] = serde_json::Value::String(format!(
                "{}:00Z",
                crate::history::format_utc(e).replace(' ', "T")
            ));
        }
        objects.push(o);
    }
    let b = serde_json::json!({
        "type": "bundle",
        "id": format!("bundle--{}", uuid5(&format!("telepad|{now}|{}", objects.len()))),
        "objects": objects,
    });
    (serde_json::to_string_pretty(&b).unwrap_or_default(), left)
}

/// A name-based UUID (version 5 layout over SHA-256) so exports are stable.
fn uuid5(name: &str) -> String {
    let h = Sha256::digest(name.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &x[0..8],
        &x[8..12],
        &x[12..16],
        &x[16..20],
        &x[20..32]
    )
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
    fn imports_plain_csv_and_stix() {
        let p = import(
            "198.51.100.7\n# comment\nbad.example.net\n/tmp/.k/run\nwhat?\n",
            "list",
        );
        assert_eq!(p.iocs.len(), 3);
        assert_eq!(p.skipped.len(), 1);
        assert_eq!(p.iocs[0].source, "list");
        let c = import(
            "kind,value,note,expires\nip,192.0.2.9,C2,2027-01-31\nproc,kdevtmpfs,miner,\nfoo,bar,,\n",
            "csv",
        );
        assert_eq!(c.iocs.len(), 2);
        assert_eq!(c.iocs[0].note, "C2");
        assert!(c.iocs[0].expires.is_some());
        assert_eq!(c.skipped.len(), 1);
        let s = import(
            r#"{"type":"bundle","objects":[
              {"type":"indicator","name":"C2","pattern":"[ipv4-addr:value = '203.0.113.5']","pattern_type":"stix"},
              {"type":"indicator","pattern":"[file:hashes.'SHA-256' = 'aec070645fe53ee3b3763059376134f058cc337247c978add178b6ccdfb0019f']"},
              {"type":"indicator","pattern":"[url:value = 'http://x']"},
              {"type":"malware","name":"x"}]}"#,
            "feed",
        );
        assert_eq!(s.iocs.len(), 2);
        assert_eq!(s.iocs[1].kind, IocKind::Sha256);
        assert_eq!(s.skipped.len(), 1);
    }

    #[test]
    fn exports_round_trip() {
        let mut a = Ioc::new(IocKind::Ip, "192.0.2.9").unwrap();
        a.note = "=cmd".into();
        let b = Ioc::new(IocKind::Proc, "kdevtmpfs").unwrap();
        let csv = to_csv(&[a.clone(), b.clone()]);
        assert!(csv.contains("'=cmd"), "{csv}");
        let back = import(&csv, "x");
        assert_eq!(back.iocs.len(), 2);
        let (json, left) = to_stix(&[a, b], 1_797_200_000);
        assert_eq!(left, 1);
        let again = import(&json, "x");
        assert_eq!(again.iocs.len(), 1);
        assert_eq!(again.iocs[0].value, "192.0.2.9");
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
