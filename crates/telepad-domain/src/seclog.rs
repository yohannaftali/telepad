//! Security events from a host's logs (#239): SSH, mail (Postfix, Dovecot,
//! Exim, Postfix-based suites' audit logs), web access logs and fail2ban,
//! read on open / Refresh of the Log info page through `secread.sh logs`.
//! Pure parsing and rules; every line is masked before it is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::security::baseline::{self, Baseline, Diff};
use crate::security::parse::{Run, days_from_civil};
use crate::security::{Finding, Settings, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EventKind {
    AuthFail,
    AuthOk,
    /// Shell syntax in a rejected mail address.
    Injection,
    /// A script page answered (web access log).
    WebScript,
}

impl EventKind {
    pub fn title(self) -> &'static str {
        match self {
            EventKind::AuthFail => "Login failed",
            EventKind::AuthOk => "Login",
            EventKind::Injection => "Injection attempt",
            EventKind::WebScript => "Script page",
        }
    }
}

/// One event from a log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Unix seconds (approximate for syslog lines without a time zone).
    pub at: Option<i64>,
    /// ssh, mail, web.
    pub source: String,
    pub file: String,
    pub account: String,
    pub address: String,
    pub kind: EventKind,
    /// Web: method, path (without query) and status.
    pub method: String,
    pub path: String,
    pub status: u16,
    /// Command-like query parameters (web) / addresses inside a payload.
    pub suspicious: bool,
    pub line: String,
}

/// One Log info read of security events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogRead {
    pub days: u32,
    pub events: Vec<Event>,
    /// (jail, banned now, banned in total).
    pub fail2ban: Vec<(String, u32, u32)>,
    pub noaccess: Vec<String>,
    pub findings: Vec<Finding>,
}

fn re(cell: &'static OnceLock<Option<Regex>>, pat: &str) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pat).ok()).as_ref()
}

macro_rules! rx {
    ($pat:expr) => {{
        static R: OnceLock<Option<Regex>> = OnceLock::new();
        re(&R, $pat)
    }};
}

/// Parse the run of `secread.sh logs` and apply the rules.
pub fn read(r: &Run, s: &Settings, b: &Baseline) -> LogRead {
    let now = r.meta.now.unwrap_or(0);
    let sec = r.get("SECLOG");
    let days = sec
        .iter()
        .find_map(|l| l.strip_prefix("days="))
        .and_then(|d| d.trim().parse().ok())
        .unwrap_or(7);
    let year = sec
        .iter()
        .find_map(|l| l.strip_prefix("year="))
        .and_then(|d| d.trim().parse().ok())
        .unwrap_or(1970);
    let mut out = LogRead {
        days,
        noaccess: r.noaccess(),
        ..Default::default()
    };
    let since = now - i64::from(days) * 86_400 - 86_400;
    let mut seen = BTreeSet::new();
    for l in sec {
        let (tag, file, text) = if let Some(t) = l.strip_prefix("J|") {
            ("J", "journal", t)
        } else if let Some(rest) = l.strip_prefix("F|").or_else(|| l.strip_prefix("W|")) {
            let Some((f, t)) = rest.split_once('|') else {
                continue;
            };
            (&l[..1], f, t)
        } else if let Some(rest) = l.strip_prefix("B|") {
            let f: Vec<&str> = rest.split('|').collect();
            if f.len() == 3 {
                out.fail2ban.push((
                    f[0].to_string(),
                    f[1].trim().parse().unwrap_or(0),
                    f[2].trim().parse().unwrap_or(0),
                ));
            }
            continue;
        } else {
            continue;
        };
        // The same line from the journal and a file is one event.
        if !seen.insert(text.to_string()) {
            continue;
        }
        let ev = if tag == "W" {
            web(file, text, year)
        } else {
            auth(file, text, year)
        };
        if let Some(e) = ev
            && (now == 0 || e.at.is_none_or(|t| t >= since))
        {
            out.events.push(e);
        }
    }
    out.events.sort_by_key(|e| e.at);
    out.findings = findings(&out, s, b);
    out
}

/// Time of a log line: ISO (`2026-12-10T08:00:01+07:00`, `2026-12-10
/// 08:00:01,123`), syslog (`Dec 10 08:00:01`, year given) or access log
/// (`[10/Dec/2026:08:00:01 +0700]`).
pub fn line_time(l: &str, year: i64) -> Option<i64> {
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let hms = |t: &str| -> Option<i64> {
        let mut p = t.split(':');
        let h: i64 = p.next()?.parse().ok()?;
        let m: i64 = p.next()?.parse().ok()?;
        let s: i64 = p.next()?.get(..2)?.parse().ok()?;
        Some(h * 3600 + m * 60 + s)
    };
    let tz = |t: &str| -> i64 {
        // +07:00 / +0700 / Z
        let t = t.trim();
        let (sign, rest) = match t.chars().next() {
            Some('+') => (1, &t[1..]),
            Some('-') => (-1, &t[1..]),
            _ => return 0,
        };
        let d: String = rest.chars().filter(char::is_ascii_digit).collect();
        if d.len() < 4 {
            return 0;
        }
        let h: i64 = d[..2].parse().unwrap_or(0);
        let m: i64 = d[2..4].parse().unwrap_or(0);
        sign * (h * 3600 + m * 60)
    };
    if let Some(c) =
        rx!(r"^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}:\d{2}:\d{2})[.,]?\d*([+-]\d{2}:?\d{2}|Z)?")
            .and_then(|r| r.captures(l))
    {
        let days = days_from_civil(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
        let off = c.get(5).map_or(0, |m| tz(m.as_str()));
        return Some(days * 86_400 + hms(&c[4])? - off);
    }
    if let Some(c) = rx!(r"\[(\d{2})/([A-Z][a-z]{2})/(\d{4}):(\d{2}:\d{2}:\d{2}) ([+-]\d{4})\]")
        .and_then(|r| r.captures(l))
    {
        let m = MON.iter().position(|x| *x == &c[2])? as i64 + 1;
        let days = days_from_civil(c[3].parse().ok()?, m, c[1].parse().ok()?);
        return Some(days * 86_400 + hms(&c[4])? - tz(&c[5]));
    }
    if let Some(c) =
        rx!(r"^([A-Z][a-z]{2}) +(\d{1,2}) (\d{2}:\d{2}:\d{2})").and_then(|r| r.captures(l))
    {
        let m = MON.iter().position(|x| *x == &c[1])? as i64 + 1;
        let days = days_from_civil(year, m, c[2].parse().ok()?);
        return Some(days * 86_400 + hms(&c[3])?);
    }
    None
}

fn ev(
    file: &str,
    l: &str,
    year: i64,
    source: &str,
    kind: EventKind,
    account: &str,
    address: &str,
) -> Event {
    Event {
        at: line_time(l, year),
        source: source.into(),
        file: file.into(),
        account: account.trim_matches(['<', '>', '[', ']']).to_string(),
        address: address.trim_matches(['[', ']', ',']).to_string(),
        kind,
        method: String::new(),
        path: String::new(),
        status: 0,
        suspicious: false,
        line: crate::security::mask(l),
    }
}

fn auth(file: &str, l: &str, year: i64) -> Option<Event> {
    use EventKind::*;
    // SSH
    if l.contains("sshd") {
        if let Some(c) = rx!(r"Failed (?:password|publickey|keyboard-interactive/pam) for (?:invalid user )?(\S+) from (\S+)").and_then(|r| r.captures(l)) {
            return Some(ev(file, l, year, "ssh", AuthFail, &c[1], &c[2]));
        }
        if let Some(c) = rx!(r"Invalid user (\S*) from (\S+)").and_then(|r| r.captures(l)) {
            return Some(ev(file, l, year, "ssh", AuthFail, &c[1], &c[2]));
        }
        if let Some(c) = rx!(r"Accepted (?:password|publickey|keyboard-interactive/pam|gssapi-with-mic) for (\S+) from (\S+)").and_then(|r| r.captures(l)) {
            return Some(ev(file, l, year, "ssh", AuthOk, &c[1], &c[2]));
        }
        return None;
    }
    // Rejected recipients with shell syntax (#239).
    if let Some(c) = rx!(r"reject: RCPT from [^\[]*\[([^\]]+)\]").and_then(|r| r.captures(l)) {
        let payload = l.split("reject:").nth(1).unwrap_or("");
        let shell = [
            "$(",
            "`",
            "/dev/tcp/",
            "| sh",
            "|sh",
            "| bash",
            "bash -i",
            "base64 -d",
            "${IFS}",
        ]
        .iter()
        .any(|p| payload.contains(p));
        if shell {
            let to = rx!(r"to=<([^>]*)>")
                .and_then(|r| r.captures(l))
                .map(|c| c[1].to_string())
                .unwrap_or_default();
            let mut e = ev(file, l, year, "mail", Injection, &to, &c[1]);
            e.suspicious = true;
            return Some(e);
        }
        return None;
    }
    // Postfix SASL
    if let Some(c) =
        rx!(r"\[([0-9A-Fa-f.:]+)\]: SASL \S+ authentication failed").and_then(|r| r.captures(l))
    {
        return Some(ev(file, l, year, "mail", AuthFail, "", &c[1]));
    }
    if let Some(c) =
        rx!(r"client=[^\[]*\[([0-9A-Fa-f.:]+)\].*sasl_username=(\S+)").and_then(|r| r.captures(l))
    {
        return Some(ev(file, l, year, "mail", AuthOk, &c[2], &c[1]));
    }
    // Dovecot
    if l.contains("-login:") {
        let user = rx!(r"user=<([^>]*)>")
            .and_then(|r| r.captures(l))
            .map(|c| c[1].to_string())
            .unwrap_or_default();
        let rip = rx!(r"rip=([0-9A-Fa-f.:]+)")
            .and_then(|r| r.captures(l))
            .map(|c| c[1].to_string())
            .unwrap_or_default();
        if l.contains("auth failed") || l.contains("Authentication failed") {
            return Some(ev(file, l, year, "mail", AuthFail, &user, &rip));
        }
        if l.contains(" Login: ") {
            return Some(ev(file, l, year, "mail", AuthOk, &user, &rip));
        }
        return None;
    }
    // Postfix-based suites' audit log: [ip=…;oip=…;] … cmd=Auth; account=…;
    if l.contains("cmd=Auth") || l.contains("cmd=AdminAuth") {
        let oip = rx!(r"oip=([0-9A-Fa-f.:]+);")
            .and_then(|r| r.captures(l))
            .map(|c| c[1].to_string());
        let ip = rx!(r"[\[;]ip=([0-9A-Fa-f.:]+);")
            .and_then(|r| r.captures(l))
            .map(|c| c[1].to_string());
        let addr = oip.or(ip).unwrap_or_default();
        let acct = rx!(r"account=([^;]+);")
            .and_then(|r| r.captures(l))
            .map(|c| c[1].to_string())
            .unwrap_or_default();
        let kind = if l.contains("error=") || l.contains("authentication failed") {
            AuthFail
        } else {
            AuthOk
        };
        return Some(ev(file, l, year, "mail", kind, &acct, &addr));
    }
    if let Some(c) =
        rx!(r"authentication failed for \[?([^\],;]+)\]?.*\[?(?:ip|rip|from)[= ]([0-9A-Fa-f.:]+)")
            .and_then(|r| r.captures(l))
    {
        return Some(ev(file, l, year, "mail", AuthFail, &c[1], &c[2]));
    }
    None
}

fn web(file: &str, l: &str, year: i64) -> Option<Event> {
    let c = rx!(r#"^(\S+) \S+ \S+ \[[^\]]+\] "([A-Z]+) (\S+) [^"]*" (\d{3})"#)?.captures(l)?;
    let status: u16 = c[4].parse().ok()?;
    let (path, query) = c[3].split_once('?').unwrap_or((&c[3], ""));
    let lower = path.to_ascii_lowercase();
    if ![".php", ".phtml", ".jsp", ".jspx", ".asp", ".aspx", ".cgi"]
        .iter()
        .any(|x| lower.ends_with(x))
    {
        return None;
    }
    let suspicious =
        rx!(r"(?i)(^|&)(cmd|c|c1|exec|shell|command|ctf)=").is_some_and(|r| r.is_match(query));
    let mut e = ev(file, l, year, "web", EventKind::WebScript, "", &c[1]);
    e.method = c[2].to_string();
    e.path = path.to_string();
    e.status = status;
    e.suspicious = suspicious;
    Some(e)
}

/// Addresses written inside a payload (a callback of a reverse shell): IOC
/// candidates, never added by themselves.
pub fn payload_addresses(e: &Event) -> Vec<String> {
    let Some(r) = rx!(r"\b(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})\b") else {
        return Vec::new();
    };
    let payload = e.line.split("reject:").nth(1).unwrap_or(&e.line);
    let mut v: Vec<String> = r
        .captures_iter(payload)
        .map(|c| c[1].to_string())
        .filter(|ip| *ip != e.address && ip.parse::<std::net::Ipv4Addr>().is_ok())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Per account / per address: (failures, successes, distinct others).
pub fn summary(events: &[Event], by_account: bool) -> Vec<(String, usize, usize, usize)> {
    let mut m: BTreeMap<String, (usize, usize, BTreeSet<String>)> = BTreeMap::new();
    for e in events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::AuthFail | EventKind::AuthOk))
    {
        let (k, other) = if by_account {
            (&e.account, &e.address)
        } else {
            (&e.address, &e.account)
        };
        if k.is_empty() {
            continue;
        }
        let x = m.entry(k.clone()).or_default();
        if e.kind == EventKind::AuthFail {
            x.0 += 1;
        } else {
            x.1 += 1;
        }
        if !other.is_empty() {
            x.2.insert(other.clone());
        }
    }
    let mut v: Vec<(String, usize, usize, usize)> = m
        .into_iter()
        .map(|(k, (f, s, o))| (k, f, s, o.len()))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

fn findings(r: &LogRead, s: &Settings, b: &Baseline) -> Vec<Finding> {
    use EventKind::*;
    let mut f = Vec::new();
    let fails: Vec<&Event> = r.events.iter().filter(|e| e.kind == AuthFail).collect();
    // Spraying / brute force.
    for (acct, _, _, n) in summary(&r.events, true) {
        if n as u32 >= s.spray_addresses {
            let n_fail = fails.iter().filter(|e| e.account == acct).count();
            if n_fail > 0 {
                f.push(Finding::new(
                    "log_spray",
                    Severity::Warn,
                    format!("account|{acct}"),
                    format!(
                        "{acct}: {n_fail} failed logins from {n} addresses in {} days",
                        r.days
                    ),
                ));
            }
        }
    }
    let mut accounts_per_addr: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for e in &fails {
        if !e.address.is_empty() && !e.account.is_empty() {
            accounts_per_addr
                .entry(&e.address)
                .or_default()
                .insert(&e.account);
        }
    }
    for (addr, accts) in accounts_per_addr {
        if accts.len() as u32 >= s.spray_accounts {
            f.push(Finding::new(
                "log_spray",
                Severity::Warn,
                format!("address|{addr}"),
                format!(
                    "{addr} failed on {} accounts in {} days",
                    accts.len(),
                    r.days
                ),
            ));
        }
    }
    // Success after failures, bursts.
    let oks: Vec<&Event> = r.events.iter().filter(|e| e.kind == AuthOk).collect();
    for (i, ok) in oks.iter().enumerate() {
        if ok.address.is_empty() {
            continue;
        }
        let before = |e: &&&Event| e.at.zip(ok.at).is_none_or(|(a, b)| a <= b);
        let failed_here = fails
            .iter()
            .filter(|e| e.address == ok.address)
            .filter(before)
            .count();
        let earlier_elsewhere = oks[..i]
            .iter()
            .any(|o| o.account == ok.account && o.address != ok.address);
        let new_address = !oks[..i]
            .iter()
            .any(|o| o.account == ok.account && o.address == ok.address);
        if failed_here as u32 >= s.success_after
            || (new_address && earlier_elsewhere && failed_here > 0)
        {
            f.push(
                Finding::new(
                    "log_success_after_fail",
                    Severity::Fail,
                    format!("{}|{}", ok.account, ok.address),
                    format!(
                        "{} logged in ({}) from {} after {failed_here} failed attempts from there",
                        ok.account, ok.source, ok.address
                    ),
                )
                .evidence([ok.line.clone()]),
            );
        }
    }
    let mut groups: BTreeMap<(&str, &str), Vec<i64>> = BTreeMap::new();
    for o in &oks {
        if let Some(t) = o.at {
            groups.entry((&o.account, &o.address)).or_default().push(t);
        }
    }
    for ((acct, addr), mut times) in groups {
        times.sort_unstable();
        let n = s.burst_logins as usize;
        if n > 0
            && times.len() >= n
            && times
                .windows(n)
                .any(|w| w[n - 1] - w[0] <= i64::from(s.burst_secs))
        {
            f.push(Finding::new(
                "log_burst",
                Severity::Warn,
                format!("{acct}|{addr}"),
                format!(
                    "{acct}: {n}+ logins from {addr} within {} seconds",
                    s.burst_secs
                ),
            ));
        }
    }
    // Injection payloads in mail.
    for e in r.events.iter().filter(|e| e.kind == Injection) {
        let iocs = payload_addresses(e);
        let mut ev = vec![e.line.clone()];
        ev.extend(iocs.iter().map(|i| format!("IOC candidate: {i}")));
        f.push(
            Finding::new(
                "log_injection",
                Severity::Fail,
                format!("{}|{}", e.address, e.line),
                format!("{} sent a mail address with shell syntax", e.address),
            )
            .evidence(ev),
        );
    }
    // Web shells: script pages that answered, against the known pages.
    let pages: Vec<&Event> = r
        .events
        .iter()
        .filter(|e| e.kind == WebScript && (200..300).contains(&e.status))
        .collect();
    let items: Vec<baseline::Item> = pages.iter().map(|e| baseline::page_item(&e.path)).collect();
    let approved = b
        .items
        .keys()
        .any(|k| k.starts_with("page|") || k == "init|web pages");
    if !approved && !items.is_empty() {
        let n: BTreeSet<&str> = pages.iter().map(|e| e.path.as_str()).collect();
        let mut x = Finding::new(
            "log_webshell",
            Severity::Info,
            "pages",
            format!(
                "{} script pages answered in {} days; approve them as the known pages",
                n.len(),
                r.days
            ),
        );
        x.approve = None;
        f.push(x);
    }
    let mut done = BTreeSet::new();
    for e in pages.iter().filter(|_| approved) {
        let it = baseline::page_item(&e.path);
        if b.diff(&it) == Diff::Same || !done.insert(e.path.clone()) {
            continue;
        }
        let post = e.method == "POST";
        let mut x = Finding::new(
            "log_webshell",
            if post || e.suspicious {
                Severity::Fail
            } else {
                Severity::Warn
            },
            it.key.clone(),
            format!(
                "{} {} answered {} for {} (not a known page)",
                e.method, e.path, e.status, e.address
            ),
        )
        .evidence([e.line.clone()]);
        x.approve = Some(it);
        f.push(x);
    }
    for (jail, now, total) in &r.fail2ban {
        f.push(Finding::new(
            "log_spray",
            Severity::Info,
            format!("fail2ban|{jail}"),
            format!("fail2ban {jail}: {now} banned now, {total} in total"),
        ));
    }
    f
}

/// The rules again over a read's events (after the baseline changed).
pub fn refind(r: &LogRead, s: &Settings, b: &Baseline) -> Vec<Finding> {
    findings(r, s, b)
}

/// Page items of a read, for "Approve all pages".
pub fn page_items(r: &LogRead) -> Vec<baseline::Item> {
    let mut v: Vec<baseline::Item> = r
        .events
        .iter()
        .filter(|e| e.kind == EventKind::WebScript && (200..300).contains(&e.status))
        .map(|e| baseline::page_item(&e.path))
        .collect();
    v.sort();
    v.dedup();
    v.push(baseline::Item::new("init|web pages", ""));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        let text = std::fs::read_to_string(format!(
            "{}/tests/fixtures/security/logs.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        crate::security::parse::runs(&text).remove(0)
    }

    #[test]
    fn times_of_iso_syslog_and_access_lines() {
        let utc = line_time("2026-12-10T01:00:01Z", 0);
        assert!(utc.is_some());
        assert_eq!(line_time("2026-12-10T08:00:01+07:00 mx sshd[1]: x", 0), utc);
        assert_eq!(line_time("Dec 10 01:00:01 mx sshd[1]: x", 2026), utc);
        assert_eq!(
            line_time(
                r#"192.0.2.9 - - [10/Dec/2026:08:00:01 +0700] "GET / HTTP/1.1" 200 1"#,
                0
            ),
            utc
        );
        assert_eq!(line_time("2026-12-10 01:00:01,123 WARN x", 0), utc);
        assert_eq!(line_time("garbage", 2026), None);
    }

    #[test]
    fn events_from_ssh_mail_suite_and_web_logs() {
        let r = read(&run(), &Settings::default(), &Baseline::default());
        let kinds = |k: EventKind, src: &str| {
            r.events
                .iter()
                .filter(|e| e.kind == k && e.source == src)
                .count()
        };
        assert_eq!(kinds(EventKind::AuthFail, "ssh"), 6);
        assert_eq!(kinds(EventKind::AuthOk, "ssh"), 1);
        assert!(kinds(EventKind::AuthFail, "mail") >= 6);
        assert_eq!(kinds(EventKind::Injection, "mail"), 1);
        assert_eq!(kinds(EventKind::WebScript, "web"), 3);
        assert_eq!(r.fail2ban, vec![("sshd".to_string(), 2, 40)]);
        assert!(r.events.iter().all(|e| !e.line.contains("hunter2")));
        let dup = r
            .events
            .iter()
            .filter(|e| e.line.contains("port 5000 ssh2"))
            .count();
        assert_eq!(dup, 1, "journal and file copies of one line count once");
    }

    #[test]
    fn rules_find_spraying_success_after_failures_injection_and_pages() {
        let r = read(&run(), &Settings::default(), &Baseline::default());
        let c: Vec<(&str, Severity)> = r
            .findings
            .iter()
            .map(|f| (f.check.as_str(), f.severity))
            .collect();
        assert!(c.contains(&("log_spray", Severity::Warn)), "{c:?}");
        assert!(
            c.contains(&("log_success_after_fail", Severity::Fail)),
            "{c:?}"
        );
        assert!(c.contains(&("log_injection", Severity::Fail)));
        assert!(
            c.contains(&("log_webshell", Severity::Info)),
            "no pages approved yet: one prompt"
        );
        let inj = r
            .findings
            .iter()
            .find(|f| f.check == "log_injection")
            .unwrap();
        assert!(
            inj.evidence
                .iter()
                .any(|e| e == "IOC candidate: 198.51.100.66"),
            "{:?}",
            inj.evidence
        );

        // After approving the pages, an unknown page that answered a POST is a Fail.
        let mut b = Baseline::default();
        for it in page_items(&r)
            .into_iter()
            .filter(|i| !i.key.contains("zz.jsp"))
        {
            b.approve(&it, 1);
        }
        let r = read(&run(), &Settings::default(), &b);
        let shell: Vec<&Finding> = r
            .findings
            .iter()
            .filter(|f| f.check == "log_webshell" && f.severity == Severity::Fail)
            .collect();
        assert_eq!(shell.len(), 1);
        assert!(shell[0].detail.contains("/uploads/zz.jsp"));
        assert!(shell[0].approve.is_some());
    }

    #[test]
    fn summaries_by_account_and_address() {
        let r = read(&run(), &Settings::default(), &Baseline::default());
        let by_acct = summary(&r.events, true);
        let root = by_acct.iter().find(|x| x.0 == "root").unwrap();
        assert_eq!((root.1, root.3), (5, 5));
        let by_addr = summary(&r.events, false);
        assert!(by_addr.iter().any(|x| x.0 == "203.0.113.50" && x.3 >= 5));
    }
}
