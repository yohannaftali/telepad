//! Parsers for `secread.sh` output. Pure; unit-tested against fixtures in
//! `tests/fixtures/security/`.

use std::collections::HashMap;

use super::*;

/// One `===SECMETA===` … `===SECEND===` run of `secread.sh`, split into its
/// sections (the collection script runs it twice: live and slow).
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub meta: Meta,
    pub sections: HashMap<String, Vec<String>>,
}

impl Run {
    pub fn get(&self, k: &str) -> &[String] {
        self.sections.get(k).map(Vec::as_slice).unwrap_or(&[])
    }

    /// `N|…` lines of every section.
    pub fn noaccess(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .sections
            .values()
            .flatten()
            .filter_map(|l| l.strip_prefix("N|").map(str::to_string))
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Every run in `output`, in order. Lines outside a run are ignored, so the
/// rest of the collection script's output may surround them.
pub fn runs(output: &str) -> Vec<Run> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for raw in output.lines() {
        let line = raw.trim_end_matches('\r');
        match (&mut cur, line) {
            (None, "===SECMETA===") => cur = Some(format!("{line}\n")),
            (Some(buf), "===SECEND===") => {
                out.push(run(buf));
                cur = None;
            }
            (Some(buf), _) => {
                buf.push_str(line);
                buf.push('\n');
            }
            (None, _) => {}
        }
    }
    if let Some(buf) = cur {
        // Cut off (timeout): keep what arrived.
        out.push(run(&buf));
    }
    out
}

fn run(text: &str) -> Run {
    let sections = crate::parse::sections(text);
    let meta = meta(sections.get("SECMETA").map(Vec::as_slice).unwrap_or(&[]));
    Run { meta, sections }
}

fn meta(lines: &[String]) -> Meta {
    let mut m = Meta::default();
    for l in lines {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        match k {
            "version" => m.version = v.trim().parse().unwrap_or(0),
            "mode" => m.mode = v.trim().into(),
            "uid" => m.uid = v.trim().parse().ok(),
            "user" => m.user = v.trim().into(),
            "now" => m.now = v.trim().parse().ok(),
            "via" => m.via = v.trim().into(),
            "sha" => m.sha = v.trim().into(),
            "self" => m.self_stat = v.trim().into(),
            "sudoers" => m.sudoers_stat = v.trim().into(),
            "sudoersline" => m.sudoers_lines.push(v.trim().into()),
            _ => {}
        }
    }
    m
}

/// The helper state the collection script printed (`===SECHELPER===`).
pub fn helper_state(lines: &[String]) -> String {
    lines
        .iter()
        .find_map(|l| l.strip_prefix("state="))
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn live(r: &Run) -> LiveSec {
    LiveSec {
        meta: r.meta.clone(),
        procs: r
            .get("SECPROC")
            .iter()
            .filter_map(|l| proc_line(l))
            .collect(),
        conns: r
            .get("SECCONN")
            .iter()
            .filter_map(|l| conn_line(l))
            .collect(),
        mailq: mailq(r.get("MAILQ")),
        noaccess: r.noaccess(),
    }
}

fn proc_line(l: &str) -> Option<Proc> {
    let rest = l.strip_prefix("P|")?;
    let mut p = rest.splitn(6, '|');
    Some(Proc {
        pid: p.next()?.trim().parse().ok()?,
        user: p.next()?.trim().to_string(),
        cpu: p.next()?.trim().parse().ok(),
        why: p.next()?.trim().to_string(),
        exe: p.next()?.trim().to_string(),
        args: p.next().unwrap_or("").trim().to_string(),
    })
}

/// `C|out|192.0.2.4:51234|198.51.100.7:443|users:(("curl",pid=4321,fd=3))`
fn conn_line(l: &str) -> Option<Conn> {
    let rest = l.strip_prefix("C|")?;
    let mut p = rest.splitn(4, '|');
    let dir = p.next()?;
    let local = p.next()?.to_string();
    let (remote_ip, remote_port) = split_addr(p.next()?)?;
    let users = p.next().unwrap_or("");
    let (process, pid) = users_field(users);
    Some(Conn {
        outbound: dir == "out",
        local,
        remote_ip,
        remote_port,
        process,
        pid,
    })
}

/// `198.51.100.7:443`, `[2001:db8::1]:443`, `::ffff:192.0.2.1:25` → (ip, port).
pub fn split_addr(a: &str) -> Option<(String, u16)> {
    let (ip, port) = a.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    let ip = ip.trim_start_matches('[').trim_end_matches(']');
    let ip = ip.strip_prefix("::ffff:").unwrap_or(ip);
    let ip = ip.split('%').next().unwrap_or(ip);
    Some((ip.to_string(), port))
}

/// `users:(("curl",pid=4321,fd=3),("curl",pid=4322,fd=3))` → ("curl", 4321).
fn users_field(u: &str) -> (String, Option<u32>) {
    let name = u
        .split("((\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or("")
        .to_string();
    let pid = u
        .split("pid=")
        .nth(1)
        .and_then(|s| s.split([',', ')']).next())
        .and_then(|s| s.parse().ok());
    (name, pid)
}

fn mailq(lines: &[String]) -> Option<MailQueue> {
    let mut q = MailQueue::default();
    let mut seen = false;
    for l in lines {
        if let Some(t) = l.strip_prefix("tool=") {
            q.tool = t.trim().into();
            seen = true;
        } else if let Some(c) = l.strip_prefix("count=") {
            q.count = c.trim().parse().unwrap_or(0);
        } else if let Some(s) = l.strip_prefix("sender=")
            && let Some((n, who)) = s.split_once('|')
        {
            let who = who.trim().trim_matches(['<', '>']);
            let who = if who.is_empty() { "<>" } else { who };
            q.senders
                .push((who.to_string(), n.trim().parse().unwrap_or(0)));
        }
    }
    q.senders
        .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    seen.then_some(q)
}

pub fn slow(r: &Run) -> SlowSec {
    let mut s = SlowSec {
        meta: r.meta.clone(),
        noaccess: r.noaccess(),
        ..Default::default()
    };
    s.startup = r
        .get("SECSTARTUP")
        .iter()
        .filter_map(|l| baseline::Entry::parse(l))
        .collect();
    s.keys = r
        .get("SECKEYS")
        .iter()
        .filter_map(|l| key_line(l))
        .collect();
    for l in r.get("SECHARD") {
        let mut p = l.splitn(2, '|');
        let (Some(t), Some(rest)) = (p.next(), p.next()) else {
            continue;
        };
        match t {
            "M" => {
                if let Some((m, o)) = rest.split_once('|') {
                    s.mounts.push((m.into(), o.into()));
                }
            }
            "S" => {
                if let Some((f, rule)) = rest.split_once('|') {
                    s.sudo.push((f.into(), rule.trim().to_string()));
                }
            }
            "W" => {
                if let Some((path, why)) = rest.split_once('|') {
                    s.writable.push((path.into(), why.into()));
                }
            }
            "FW" => {
                let f: Vec<&str> = rest.splitn(4, '|').collect();
                if f.len() == 4 {
                    s.firewall.push(Firewall {
                        kind: f[0].into(),
                        running: f[1].into(),
                        saved: f[2].into(),
                        file: f[3].into(),
                    });
                }
            }
            _ => {}
        }
    }
    s.audits = audits(r.get("AUDIT"));
    s.apps = r
        .get("SECAPPS")
        .iter()
        .filter_map(|l| {
            let mut p = l.strip_prefix("A|")?.splitn(3, '|');
            Some(App {
                profile: p.next()?.trim().into(),
                version: p.next().unwrap_or("").trim().into(),
                detail: p.next().unwrap_or("").trim().into(),
            })
        })
        .collect();
    s
}

/// `K|user|shell|path|<authorized_keys line>`
fn key_line(l: &str) -> Option<AccountKey> {
    let mut p = l.strip_prefix("K|")?.splitn(4, '|');
    let user = p.next()?.to_string();
    let shell = p.next()?.to_string();
    let path = p.next()?.to_string();
    let line = p.next()?;
    let parsed = crate::authorized_keys::parse_authorized_keys(line);
    let k = parsed.keys.first()?;
    Some(AccountKey {
        user,
        shell,
        path,
        kind: k.key.kind.clone(),
        fingerprint: k.key.fingerprint(),
        comment: k.key.comment.clone(),
        options: k.options.clone(),
    })
}

fn audits(lines: &[String]) -> Vec<Audit> {
    let mut out = Vec::new();
    let mut cur: Option<Audit> = None;
    let mut lynis = false;
    for l in lines {
        if let Some(p) = l.strip_prefix("file=") {
            cur = Some(Audit {
                path: p.into(),
                name: p
                    .rsplit('/')
                    .next()
                    .unwrap_or(p)
                    .trim_end_matches(".result")
                    .into(),
                ..Default::default()
            });
            lynis = false;
        } else if let Some(p) = l.strip_prefix("lynis=") {
            cur = Some(Audit {
                path: p.into(),
                name: "Lynis".into(),
                lynis: Some((None, 0, 0)),
                ..Default::default()
            });
            lynis = true;
        } else if let Some(t) = l.strip_prefix("mtime=") {
            if let Some(a) = cur.as_mut()
                && a.time.is_none()
            {
                a.time = t.trim().parse().ok();
            }
        } else if l == "end" {
            if let Some(a) = cur.take() {
                out.push(a);
            }
        } else if let Some(body) = l.strip_prefix("| ").or_else(|| l.strip_prefix('|'))
            && let Some(a) = cur.as_mut()
        {
            if lynis {
                lynis_line(a, body);
            } else {
                result_line(a, body);
            }
        }
    }
    if let Some(a) = cur {
        out.push(a);
    }
    out
}

/// Result file format (#235): `status=ok|warn|fail`, `time=<unix>`,
/// `name=<text>` before the free text lines.
fn result_line(a: &mut Audit, l: &str) {
    if a.lines.is_empty() {
        if let Some(v) = l.strip_prefix("status=") {
            a.status = v.trim().to_ascii_lowercase();
            return;
        }
        if let Some(v) = l.strip_prefix("time=") {
            if let Ok(t) = v.trim().parse() {
                a.time = Some(t);
            }
            return;
        }
        if let Some(v) = l.strip_prefix("name=") {
            a.name = v.trim().to_string();
            return;
        }
    }
    if a.lines.len() < 60 {
        a.lines.push(super::mask(l));
    }
}

fn lynis_line(a: &mut Audit, l: &str) {
    let Some((k, v)) = l.split_once('=') else {
        return;
    };
    let (mut index, mut warnings, mut suggestions) = a.lynis.unwrap_or((None, 0, 0));
    match k {
        "hardening_index" => index = v.trim().parse().ok(),
        "warning[]" => {
            warnings += 1;
            if a.lines.len() < 60 {
                a.lines.push(format!("warning: {}", v.trim()));
            }
        }
        "suggestion[]" => suggestions += 1,
        "report_datetime_end" => {
            if let Some(t) = parse_datetime(v.trim()) {
                a.time = Some(t);
            }
        }
        _ => {}
    }
    a.lynis = Some((index, warnings, suggestions));
    a.status = if warnings > 0 {
        "warn".into()
    } else {
        "ok".into()
    };
}

/// `2026-11-30 06:01:02` (UTC assumed) → Unix seconds.
pub fn parse_datetime(s: &str) -> Option<i64> {
    let s = s.trim().replace('T', " ");
    let (d, t) = s.split_once(' ').unwrap_or((s.as_str(), "00:00:00"));
    let mut dp = d.split('-').map(|x| x.parse::<i64>());
    let (y, mo, day) = (dp.next()?.ok()?, dp.next()?.ok()?, dp.next()?.ok()?);
    let t: String = t.chars().take(8).collect();
    let mut tp = t.split(':').map(|x| x.parse::<i64>().unwrap_or(0));
    let (h, mi, sec) = (tp.next()?, tp.next().unwrap_or(0), tp.next().unwrap_or(0));
    unix_seconds((y, mo, day), (h, mi, sec))
}

/// A date and time as a host printed it → Unix seconds; `None` when it is no
/// date (#315: numbers from a host can be anything).
pub fn unix_seconds((y, mo, d): (i64, i64, i64), (h, mi, s): (i64, i64, i64)) -> Option<i64> {
    let ok = (0..=9999).contains(&y)
        && (1..=12).contains(&mo)
        && (1..=31).contains(&d)
        && (0..=24).contains(&h)
        && (0..60).contains(&mi)
        && (0..=60).contains(&s);
    ok.then(|| days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s)
}

/// Days since 1970-01-01 (proleptic Gregorian, H. Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn integrity(r: &Run) -> Integrity {
    let mut i = Integrity {
        meta: r.meta.clone(),
        noaccess: r.noaccess(),
        ..Default::default()
    };
    for l in r.get("SECINTEGRITY") {
        if let Some(t) = l.strip_prefix("tool=") {
            i.tool = t.trim().into();
        } else if let Some(x) = l.strip_prefix("X|") {
            i.changed.push(x.trim().to_string());
        }
    }
    i
}

/// `uid|mode|mtime` → mtime.
fn mtime_of(meta: &str) -> Option<i64> {
    meta.rsplit('|').next()?.trim().parse().ok()
}

pub fn appscan(r: &Run) -> AppScan {
    let mut a = AppScan {
        meta: r.meta.clone(),
        noaccess: r.noaccess(),
        ..Default::default()
    };
    for l in r.get("SECWEB") {
        if let Some(root) = l.strip_prefix("root=") {
            if !a.roots.iter().any(|x| x == root) {
                a.roots.push(root.into());
            }
            continue;
        }
        let mut p = l.splitn(2, '|');
        let (Some(t), Some(rest)) = (p.next(), p.next()) else {
            continue;
        };
        // path|uid|mode|mtime[|sha|pattern]
        let f: Vec<&str> = rest.splitn(6, '|').collect();
        if f.len() < 4 {
            continue;
        }
        let file = WebFile {
            path: f[0].into(),
            mtime: mtime_of(&f[1..4].join("|")),
            sha: f.get(4).map(|s| s.to_string()).unwrap_or_default(),
            pattern: f.get(5).map(|s| s.to_string()).unwrap_or_default(),
        };
        match t {
            "S" => a.shells.push(file),
            "J" => a.scripts.push(file),
            "D" => a.dumps.push(file),
            _ => {}
        }
    }
    for l in r.get("SECRULES") {
        let f: Vec<&str> = l.splitn(5, '|').collect();
        if f.first() != Some(&"R") || f.len() < 4 {
            continue;
        }
        let noaccess = f[3] == "noaccess";
        a.rules.push(RuleHit {
            rule: f[1].into(),
            file: f[2].into(),
            unsafe_found: !noaccess && f[3] == "1",
            safe_found: !noaccess && f.get(4) == Some(&"1"),
            noaccess,
        });
    }
    for l in r.get("SECPID") {
        let f: Vec<&str> = l.split('|').collect();
        if f.len() == 4 && f[0] == "I" {
            a.pids.push(PidFile {
                path: f[1].into(),
                pid: f[2].parse().unwrap_or(0),
                alive: f[3] == "1",
            });
        }
    }
    for l in r.get("SECCRONBLOCK") {
        if let Some(rest) = l.strip_prefix("B|")
            && let Some((f, line)) = rest.split_once('|')
        {
            a.cron_block.push((f.into(), super::mask(line.trim())));
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/security/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    #[test]
    fn live_run_reads_processes_connections_and_queue() {
        let rs = runs(&fixture("live.txt"));
        assert_eq!(rs.len(), 1);
        let l = live(&rs[0]);
        assert_eq!(l.meta.mode, "live");
        assert!(l.meta.root());
        assert_eq!(l.procs.len(), 4);
        assert_eq!(l.procs[0].why, "deleted");
        assert_eq!(l.procs[1].exe, "/usr/bin/perl");
        assert_eq!(l.procs[1].args, "/usr/sbin/httpd -DFOREGROUND");
        let out: Vec<&Conn> = l.conns.iter().filter(|c| c.outbound).collect();
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].remote_ip, "198.51.100.7");
        assert_eq!(out[0].remote_port, 443);
        assert_eq!(out[0].process, "bash");
        assert_eq!(out[0].pid, Some(4321));
        assert_eq!(out[2].remote_ip, "2001:db8::25");
        let q = l.mailq.unwrap();
        assert_eq!((q.tool.as_str(), q.count), ("postfix", 312));
        assert_eq!(q.senders[0], ("user1@example.com".to_string(), 300));
    }

    #[test]
    fn slow_run_reads_startup_keys_hardening_audits_and_apps() {
        let rs = runs(&fixture("slow.txt"));
        let s = slow(&rs[0]);
        assert!(s.startup.iter().any(|e| e.line.contains("198.51.100.9")));
        assert_eq!(s.keys.len(), 2);
        assert_eq!(s.keys[1].user, "backup");
        assert!(!s.keys[1].login_shell());
        assert!(s.keys[0].fingerprint.starts_with("SHA256:"));
        assert_eq!(s.mounts.len(), 3);
        assert_eq!(s.sudo.len(), 2);
        assert_eq!(s.writable.len(), 1);
        assert_eq!(s.firewall.len(), 1);
        assert_eq!(s.audits.len(), 2);
        assert_eq!(s.audits[0].status, "fail");
        assert_eq!(s.audits[0].name, "Nightly audit");
        assert_eq!(s.audits[0].time, Some(1_796_000_000));
        assert_eq!(s.audits[1].lynis, Some((Some(64), 2, 31)));
        assert_eq!(s.apps.len(), 3);
        assert_eq!(s.noaccess, vec!["/home/carol (home of carol)".to_string()]);
    }

    #[test]
    fn a_cut_off_run_keeps_what_arrived() {
        let rs = runs(
            "===SECMETA===\nmode=live\nuid=1000\n===SECPROC===\nP|7|bob|1.0|temp|/tmp/x|/tmp/x\n",
        );
        assert_eq!(rs.len(), 1);
        assert_eq!(live(&rs[0]).procs.len(), 1);
    }

    #[test]
    fn addresses_split_for_ipv4_ipv6_and_mapped() {
        assert_eq!(split_addr("192.0.2.1:25"), Some(("192.0.2.1".into(), 25)));
        assert_eq!(
            split_addr("[2001:db8::1]:443"),
            Some(("2001:db8::1".into(), 443))
        );
        assert_eq!(
            split_addr("::ffff:192.0.2.9:587"),
            Some(("192.0.2.9".into(), 587))
        );
        assert_eq!(
            split_addr("[fe80::1%eth0]:22"),
            Some(("fe80::1".into(), 22))
        );
        assert_eq!(split_addr("nonsense"), None);
    }

    #[test]
    fn datetimes_become_unix_seconds() {
        assert_eq!(parse_datetime("1970-01-02 00:00:01"), Some(86_401));
        assert_eq!(parse_datetime("2026-12-14T06:00:00"), Some(1_797_228_000));
    }

    #[test]
    fn appscan_reads_files_rules_pids_and_cron_blocks() {
        let rs = runs(&fixture("appscan.txt"));
        let a = appscan(&rs[0]);
        assert_eq!(a.roots, vec!["/var/www/html".to_string()]);
        assert_eq!(a.shells.len(), 1);
        assert_eq!(a.shells[0].pattern, "ProcessBuilder");
        assert_eq!(a.scripts.len(), 3);
        assert_eq!(a.dumps.len(), 1);
        assert_eq!(a.rules.len(), 2);
        assert!(a.rules[0].unsafe_found && !a.rules[0].safe_found);
        assert_eq!(a.pids.iter().filter(|p| !p.alive).count(), 1);
        assert_eq!(a.cron_block.len(), 1);
    }

    #[test]
    fn integrity_reads_changed_files() {
        let rs = runs(
            "===SECMETA===\nmode=integrity\nuid=0\n===SECINTEGRITY===\ntool=rpm\nX|S.5....T.    /usr/bin/ls\ndone=1\n===SECEND===\n",
        );
        let i = integrity(&rs[0]);
        assert_eq!(i.tool, "rpm");
        assert_eq!(i.changed, vec!["S.5....T.    /usr/bin/ls".to_string()]);
    }
}
