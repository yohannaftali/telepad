//! TLS certificates of a host (#233, #234): what its ports serve (live
//! probes with SNI and STARTTLS) and what certificate files it keeps, read
//! by `secread.sh certs`; their kind, expiry and the checks between them.
//! Pure parsing and rules; the app keeps the reads and the marks.

use serde::{Deserialize, Serialize};

use crate::security::Severity;
use crate::security::parse::{Run, days_from_civil};

const US: char = '\u{1f}';

/// Who issued a certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Kind {
    LetsEncrypt,
    /// A commercial or public CA (the vendor's name).
    Commercial(String),
    SelfSigned,
    /// Signed by a CA the host does not trust (a company CA).
    PrivateCa,
    /// A file whose issuer is not recognised (no chain check for files).
    #[default]
    OtherCa,
}

impl Kind {
    pub fn title(&self) -> String {
        match self {
            Kind::LetsEncrypt => "Let's Encrypt".into(),
            Kind::Commercial(v) => v.clone(),
            Kind::SelfSigned => "Self-signed".into(),
            Kind::PrivateCa => "Private CA".into(),
            Kind::OtherCa => "Other CA".into(),
        }
    }

    /// Self-signed and private-CA certificates are expected to be quiet:
    /// flagged only when expired, unless watched.
    pub fn quiet(&self) -> bool {
        matches!(self, Kind::SelfSigned | Kind::PrivateCa)
    }
}

/// Public CAs by a name in the issuer (organisation or common name).
const VENDORS: &[(&str, &str)] = &[
    ("GoDaddy", "GoDaddy"),
    ("Starfield", "GoDaddy (Starfield)"),
    ("Sectigo", "Sectigo"),
    ("COMODO", "Sectigo (Comodo)"),
    ("ZeroSSL", "ZeroSSL"),
    ("DigiCert", "DigiCert"),
    ("GeoTrust", "DigiCert (GeoTrust)"),
    ("Thawte", "DigiCert (Thawte)"),
    ("RapidSSL", "DigiCert (RapidSSL)"),
    ("GlobalSign", "GlobalSign"),
    ("Entrust", "Entrust"),
    ("Amazon", "Amazon"),
    ("Google Trust Services", "Google Trust Services"),
    ("Buypass", "Buypass"),
    ("SSL.com", "SSL.com"),
    ("Certum", "Certum"),
    ("Actalis", "Actalis"),
    ("Microsoft", "Microsoft"),
    ("Cloudflare", "Cloudflare"),
];

/// One certificate seen on a port or in a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cert {
    /// Live probe: the port; `None` for a file.
    pub port: Option<u16>,
    /// `tls`, `smtp`, `imap`, `pop3` (STARTTLS), `file`.
    pub proto: String,
    /// The SNI name sent (empty: the default certificate).
    pub sni: String,
    /// Container publishing the port, or the file's path.
    pub place: String,
    /// `openssl s_client` verify return code (0 = the chain verifies).
    pub verify: Option<u32>,
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: Option<i64>,
    pub not_after: Option<i64>,
    pub sha256: String,
    pub sans: Vec<String>,
}

impl Cert {
    pub fn is_file(&self) -> bool {
        self.port.is_none()
    }

    /// Common name of the subject.
    pub fn cn(&self) -> String {
        rdn(&self.subject, "CN")
    }

    pub fn kind(&self) -> Kind {
        let o = rdn(&self.issuer, "O");
        let icn = rdn(&self.issuer, "CN");
        if o.contains("Let's Encrypt")
            || [
                "R3", "R10", "R11", "R12", "R13", "R14", "E1", "E5", "E6", "E7", "E8", "E9",
            ]
            .contains(&icn.as_str())
        {
            return Kind::LetsEncrypt;
        }
        if !self.subject.is_empty() && self.subject == self.issuer {
            return Kind::SelfSigned;
        }
        if let Some((_, v)) = VENDORS
            .iter()
            .find(|(k, _)| o.contains(k) || icn.contains(k))
        {
            return Kind::Commercial(v.to_string());
        }
        match self.verify {
            Some(0) => Kind::Commercial(if o.is_empty() { icn } else { o }),
            Some(_) => Kind::PrivateCa,
            None => Kind::OtherCa,
        }
    }

    /// The certificate covers `name` (SANs, else the CN; `*.` wildcards).
    pub fn covers(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let names: Vec<String> = if self.sans.is_empty() {
            vec![self.cn()]
        } else {
            self.sans.clone()
        };
        names.iter().any(|n| {
            let n = n.to_ascii_lowercase();
            n == name
                || n.strip_prefix("*.")
                    .is_some_and(|base| name.split_once('.').is_some_and(|(_, rest)| rest == base))
        })
    }

    /// SANs, else the CN.
    pub fn names(&self) -> Vec<String> {
        if self.sans.is_empty() {
            vec![self.cn()]
        } else {
            self.sans.clone()
        }
    }

    pub fn days_left(&self, now: i64) -> Option<i64> {
        self.not_after.map(|t| (t - now).div_euclid(86_400))
    }

    /// Where it is, for the table: `:443 tls`, `:993 (container web)`,
    /// `file /etc/…`.
    pub fn place_text(&self) -> String {
        match self.port {
            Some(p) => {
                let mut t = format!(":{p} {}", self.proto);
                if !self.place.is_empty() {
                    t.push_str(&format!(" (container {})", self.place));
                }
                t
            }
            None => format!("file {}", self.place),
        }
    }

    /// Stable key of the row (marks are kept by host + this).
    pub fn key(&self) -> String {
        match self.port {
            Some(p) => format!("{p}|{}|{}", self.sni, self.sha256),
            None => format!("{}|{}", self.place, self.sha256),
        }
    }
}

/// One RDN value of an RFC 2253 name (`CN=a,O=Let's Encrypt,C=US`).
fn rdn(name: &str, key: &str) -> String {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut esc = false;
    for c in name.chars() {
        match (esc, c) {
            (true, _) => {
                cur.push(c);
                esc = false;
            }
            (false, '\\') => esc = true,
            (false, ',') => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    parts
        .iter()
        .find_map(|p| {
            let (k, v) = p.split_once('=')?;
            (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim().to_string())
        })
        .unwrap_or_default()
}

/// A Nginx Proxy Manager proxy host and the certificate it uses (#234).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NpmUse {
    /// `npm-<id>`.
    pub id: String,
    pub names: Vec<String>,
}

/// One `secread.sh certs` read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CertRead {
    pub meta: crate::security::Meta,
    pub certs: Vec<Cert>,
    pub npm: Vec<NpmUse>,
    pub noaccess: Vec<String>,
    /// `openssl` is not installed on the host.
    pub no_openssl: bool,
}

/// `Dec 24 09:50:19 2026 GMT` (openssl's dates) → Unix seconds.
pub fn openssl_time(s: &str) -> Option<i64> {
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let w: Vec<&str> = s.split_whitespace().collect();
    if w.len() < 4 {
        return None;
    }
    let m = MON.iter().position(|x| *x == w[0])? as i64 + 1;
    let d: i64 = w[1].parse().ok()?;
    let mut t = w[2].split(':').map(|x| x.parse::<i64>().unwrap_or(0));
    let (h, mi, sec) = (t.next()?, t.next().unwrap_or(0), t.next().unwrap_or(0));
    let y: i64 = w[3].parse().ok()?;
    Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

pub fn parse(r: &Run) -> CertRead {
    let mut out = CertRead {
        meta: r.meta.clone(),
        noaccess: r.noaccess(),
        ..Default::default()
    };
    for l in r.get("SECCERTS") {
        if l == "nossl" {
            out.no_openssl = true;
            continue;
        }
        let f: Vec<&str> = l.split(US).collect();
        match f.first() {
            Some(&"U") if f.len() >= 3 => out.npm.push(NpmUse {
                id: f[1].into(),
                names: f[2].split_whitespace().map(str::to_string).collect(),
            }),
            Some(&t @ ("T" | "F")) if f.len() >= 13 => {
                let cert = Cert {
                    port: if t == "T" { f[1].parse().ok() } else { None },
                    proto: f[2].into(),
                    sni: if t == "T" { f[3].into() } else { String::new() },
                    place: if t == "T" { f[4].into() } else { f[1].into() },
                    verify: f[5].trim().parse().ok(),
                    subject: f[6].trim().into(),
                    issuer: f[7].trim().into(),
                    serial: f[8].trim().into(),
                    not_before: openssl_time(f[9]),
                    not_after: openssl_time(f[10]),
                    sha256: f[11].trim().replace(':', "").to_ascii_lowercase(),
                    sans: f[12]
                        .split(',')
                        .filter_map(|s| s.trim().strip_prefix("DNS:"))
                        .map(|s| s.trim().to_string())
                        .collect(),
                };
                if !out.certs.iter().any(|c| c == &cert) {
                    out.certs.push(cert);
                }
            }
            _ => {}
        }
    }
    out.certs.sort_by(|a, b| {
        a.is_file()
            .cmp(&b.is_file())
            .then(a.port.cmp(&b.port))
            .then(a.sni.cmp(&b.sni))
            .then(a.place.cmp(&b.place))
    });
    out
}

/// Thresholds (`settings` key `cert_settings`, JSON).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CertSettings {
    /// Warn when a Let's Encrypt certificate has this many days left or
    /// fewer (it renews at about 30, so 21 means renewal failed).
    pub le_warn_days: i64,
    /// Warn for other certificates (bought ones are renewed by hand).
    pub warn_days: i64,
    /// Fail at this many days left or fewer.
    pub fail_days: i64,
}

impl Default for CertSettings {
    fn default() -> Self {
        Self {
            le_warn_days: 21,
            warn_days: 30,
            fail_days: 7,
        }
    }
}

impl CertSettings {
    pub fn from_json(s: &str) -> Self {
        serde_json::from_str(s).unwrap_or_default()
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=365).contains(&self.le_warn_days)
            || !(1..=365).contains(&self.warn_days)
            || !(0..=365).contains(&self.fail_days)
        {
            return Err("Days: 1 to 365 (Fail 0 to 365)".into());
        }
        if self.fail_days >= self.le_warn_days.min(self.warn_days) {
            return Err("Fail days must be fewer than the Warn days".into());
        }
        Ok(())
    }
}

/// Per-host extra ports, SNI names and certificate paths (`cert_hosts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostCertOpts {
    pub ports: Vec<u16>,
    pub names: Vec<String>,
    pub paths: Vec<String>,
}

impl HostCertOpts {
    /// Parse the form's texts (space / comma / line separated) and check them.
    pub fn parse(ports: &str, names: &str, paths: &str) -> Result<Self, String> {
        let split = |t: &str| -> Vec<String> {
            t.split(|c: char| c == ',' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        };
        let mut o = HostCertOpts::default();
        for p in split(ports) {
            let n: u16 = p.parse().map_err(|_| format!("Port \"{p}\": 1 to 65535"))?;
            if n == 0 {
                return Err("Port 0 is not a port".into());
            }
            o.ports.push(n);
        }
        for n in split(names) {
            let ok = n.len() <= 253
                && n.contains('.')
                && n.split('.').all(|l| {
                    !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                });
            if !ok {
                return Err(format!("\"{n}\" is not a DNS name"));
            }
            o.names.push(n.to_ascii_lowercase());
        }
        for p in paths.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if !p.starts_with('/')
                || p.contains(char::is_whitespace)
                || p.contains("..")
                || p.contains('|')
            {
                return Err(format!("\"{p}\": an absolute path without spaces, .. or |"));
            }
            o.paths.push(p.to_string());
        }
        if o.ports.len() > 50 || o.names.len() > 100 || o.paths.len() > 50 {
            return Err("At most 50 ports, 100 names and 50 paths".into());
        }
        Ok(o)
    }

    /// Data lines for `secread.sh certs`.
    pub fn data_lines(&self) -> Vec<String> {
        let mut v: Vec<String> = self.ports.iter().map(|p| format!("port|{p}")).collect();
        v.extend(self.names.iter().map(|n| format!("name|{n}")));
        v.extend(self.paths.iter().map(|p| format!("path|{p}")));
        v
    }
}

/// How the user marked a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    /// Known and accepted: never flags.
    Expected,
    /// A self-signed / private-CA certificate that should flag like any other.
    Watch,
}

/// A certificate row with its checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub index: usize,
    pub severity: Severity,
    /// Problems and notes, worst first.
    pub checks: Vec<String>,
    /// File rows: the ports that serve it. NPM: the proxy hosts that use it.
    pub served: Vec<String>,
    pub mark: Mark,
}

/// Rows of a read: expiry by kind, name match, chain, ports that disagree,
/// renewed but not deployed, files not served.
pub fn evaluate(
    r: &CertRead,
    s: &CertSettings,
    mark: &dyn Fn(&Cert) -> Mark,
    now: i64,
) -> Vec<Row> {
    let live: Vec<(usize, &Cert)> = r
        .certs
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_file())
        .collect();
    let mut rows = Vec::new();
    for (i, c) in r.certs.iter().enumerate() {
        let kind = c.kind();
        let m = mark(c);
        let mut sev = Severity::Ok;
        let mut checks: Vec<(Severity, String)> = Vec::new();
        let mut served = Vec::new();
        if c.is_file() {
            served = live
                .iter()
                .filter(|(_, l)| l.sha256 == c.sha256)
                .map(|(_, l)| l.place_text())
                .collect();
            served.dedup();
            if let Some(id) = c.place.split('/').find(|p| p.starts_with("npm-")) {
                let users: Vec<String> = r
                    .npm
                    .iter()
                    .filter(|u| u.id == id)
                    .flat_map(|u| u.names.clone())
                    .collect();
                if users.is_empty() {
                    checks.push((Severity::Info, "not used by any NPM proxy host".into()));
                } else {
                    checks.push((Severity::Info, format!("used by {}", users.join(", "))));
                }
            }
        }
        // Expiry: a file already served is flagged on its port only.
        let flag_expiry = !(c.is_file() && !served.is_empty());
        if let Some(d) = c.days_left(now) {
            let warn = if kind == Kind::LetsEncrypt {
                s.le_warn_days
            } else {
                s.warn_days
            };
            let (level, text) = if d < 0 {
                (Severity::Fail, format!("expired {} days ago", -d))
            } else if d <= s.fail_days {
                (Severity::Fail, format!("expires in {d} days"))
            } else if d <= warn {
                (Severity::Warn, format!("expires in {d} days"))
            } else {
                (Severity::Ok, String::new())
            };
            let quiet = kind.quiet() && m != Mark::Watch && d >= 0;
            if flag_expiry && level > Severity::Ok && !quiet {
                checks.push((level, text));
            }
        }
        if !c.is_file() {
            let quiet = kind.quiet() && m != Mark::Watch;
            if !c.sni.is_empty() && !c.covers(&c.sni) && !quiet {
                checks.push((
                    Severity::Warn,
                    format!("{} is not in the certificate", c.sni),
                ));
            }
            if matches!(kind, Kind::LetsEncrypt | Kind::Commercial(_))
                && let Some(v) = c.verify.filter(|v| *v != 0)
            {
                checks.push((
                    Severity::Warn,
                    format!("chain does not verify (code {v}: intermediate missing?)"),
                ));
            }
            let name = if c.sni.is_empty() { None } else { Some(&c.sni) };
            let other: Vec<String> = live
                .iter()
                .filter(|(_, l)| {
                    l.port != c.port
                        && l.sha256 != c.sha256
                        && match name {
                            Some(n) => *n == l.sni,
                            // Default certificates of different services differ
                            // by design: compare those for the same name only.
                            None => l.sni.is_empty() && c.names().iter().any(|x| l.covers(x)),
                        }
                })
                .map(|(_, l)| format!(":{} serves serial {}", l.port.unwrap_or(0), l.serial))
                .collect();
            if !other.is_empty() {
                checks.push((
                    Severity::Warn,
                    format!(
                        "ports disagree for {}: {}",
                        name.map_or("the default certificate".into(), |n| n.clone()),
                        other.join(", ")
                    ),
                ));
            }
            // Renewed but not deployed (#234): a file for the same name expires later.
            for f in r
                .certs
                .iter()
                .filter(|f| f.is_file() && f.sha256 != c.sha256)
            {
                let same = if c.sni.is_empty() {
                    c.sans.iter().any(|n| f.covers(n))
                } else {
                    f.covers(&c.sni)
                };
                if same && f.not_after.zip(c.not_after).is_some_and(|(a, b)| a > b) {
                    checks.push((
                        Severity::Warn,
                        format!(
                            "renewed but not deployed: {} expires later (reload or redeploy)",
                            f.place
                        ),
                    ));
                }
            }
        } else if served.is_empty()
            && !checks
                .iter()
                .any(|(_, t)| t.starts_with("used by") || t.starts_with("not used"))
        {
            checks.push((Severity::Info, "not served on a checked port".into()));
        }
        checks.sort_by_key(|c| std::cmp::Reverse(c.0));
        checks.dedup();
        for (l, _) in &checks {
            sev = sev.max(*l);
        }
        if m == Mark::Expected && sev > Severity::Info {
            sev = Severity::Ok;
            checks.insert(0, (Severity::Ok, "marked expected".into()));
        }
        rows.push(Row {
            index: i,
            severity: sev,
            checks: checks.into_iter().map(|(_, t)| t).collect(),
            served,
            mark: m,
        });
    }
    rows
}

/// The overview flag text: the worst row's certificate and reason.
pub fn worst<'a>(r: &'a CertRead, rows: &'a [Row]) -> Option<(&'a Row, &'a Cert)> {
    rows.iter()
        .filter(|x| x.severity >= Severity::Warn)
        .max_by_key(|x| {
            (
                x.severity,
                -(r.certs[x.index].not_after.unwrap_or(i64::MAX) / 86_400),
            )
        })
        .map(|x| (x, &r.certs[x.index]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read() -> CertRead {
        let text = std::fs::read_to_string(format!(
            "{}/tests/fixtures/security/certs.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        parse(&crate::security::parse::runs(&text).remove(0))
    }

    const NOW: i64 = 1_797_200_000; // 2026-12-13

    #[test]
    fn parses_probes_files_and_npm_hosts() {
        let r = read();
        assert_eq!(r.certs.iter().filter(|c| !c.is_file()).count(), 6);
        assert_eq!(r.certs.iter().filter(|c| c.is_file()).count(), 4);
        assert_eq!(r.npm.len(), 2);
        let c = &r.certs[0];
        assert_eq!(c.port, Some(25));
        assert_eq!(c.proto, "smtp");
        assert!(c.sha256.chars().all(|x| x.is_ascii_hexdigit()));
        assert_eq!(openssl_time("Jan  2 00:00:00 1970 GMT"), Some(86_400));
    }

    #[test]
    fn kinds_by_issuer() {
        let r = read();
        let kind = |sni: &str, port: u16| {
            r.certs
                .iter()
                .find(|c| c.sni == sni && c.port == Some(port))
                .unwrap()
                .kind()
        };
        assert_eq!(
            kind("mail.example.com", 443),
            Kind::Commercial("GoDaddy".into())
        );
        assert_eq!(kind("shop.example.net", 443), Kind::LetsEncrypt);
        assert_eq!(kind("", 9443), Kind::SelfSigned);
    }

    #[test]
    fn names_and_wildcards() {
        let c = Cert {
            sans: vec!["*.example.com".into(), "example.com".into()],
            ..Default::default()
        };
        assert!(c.covers("mail.example.com"));
        assert!(c.covers("example.com"));
        assert!(!c.covers("a.b.example.com"));
        assert!(!c.covers("example.net"));
    }

    #[test]
    fn rules_expiry_mismatch_disagree_renewed_and_files() {
        let r = read();
        let rows = evaluate(&r, &CertSettings::default(), &|_| Mark::None, NOW);
        let text = |i: usize| rows[i].checks.join(" | ");
        let find = |sni: &str, port: u16| {
            rows.iter()
                .position(|x| r.certs[x.index].sni == sni && r.certs[x.index].port == Some(port))
                .unwrap()
        };
        // The commercial certificate on 443 expires in 31 days: fine at 30; the
        // old one still on port 25 expires in 5 days and differs: Fail + disagree.
        let smtp = find("", 25);
        assert_eq!(rows[smtp].severity, Severity::Fail, "{}", text(smtp));
        let https = find("mail.example.com", 443);
        assert!(
            text(https).contains("renewed but not deployed")
                || rows[https].severity <= Severity::Warn
        );
        let le = find("shop.example.net", 443);
        assert_eq!(rows[le].severity, Severity::Warn, "{}", text(le));
        assert!(
            text(le).contains("renewed but not deployed"),
            "{}",
            text(le)
        );
        let wrong = find("other.example.org", 443);
        assert!(text(wrong).contains("not in the certificate"));
        // Self-signed: quiet until expired.
        let ss = find("", 9443);
        assert_eq!(rows[ss].severity, Severity::Ok, "{}", text(ss));
        let watched = evaluate(
            &r,
            &CertSettings {
                warn_days: 400,
                le_warn_days: 400,
                fail_days: 7,
            },
            &|c| {
                if c.port == Some(9443) {
                    Mark::Watch
                } else {
                    Mark::None
                }
            },
            NOW,
        );
        assert_eq!(watched[ss].severity, Severity::Warn);
        // An expected mark silences.
        let quiet = evaluate(
            &r,
            &CertSettings::default(),
            &|c| {
                if c.port == Some(25) {
                    Mark::Expected
                } else {
                    Mark::None
                }
            },
            NOW,
        );
        assert_eq!(quiet[smtp].severity, Severity::Ok);
        // Files: served ones are not flagged twice; NPM ones show their users.
        let npm_unused = rows
            .iter()
            .find(|x| r.certs[x.index].place.contains("npm-9"))
            .unwrap();
        assert!(npm_unused.checks.iter().any(|c| c.contains("not used")));
        let npm_used = rows
            .iter()
            .find(|x| r.certs[x.index].place.contains("npm-1/"))
            .unwrap();
        assert!(
            npm_used
                .checks
                .iter()
                .any(|c| c.contains("used by shop.example.net"))
        );
        assert!(worst(&r, &rows).is_some());
    }

    #[test]
    fn options_are_checked_and_become_data_lines() {
        let o =
            HostCertOpts::parse("8443, 10443", "Portal.Example.com", "/srv/certs/*.pem").unwrap();
        assert_eq!(
            o.data_lines(),
            vec![
                "port|8443",
                "port|10443",
                "name|portal.example.com",
                "path|/srv/certs/*.pem"
            ]
        );
        assert!(HostCertOpts::parse("99999", "", "").is_err());
        assert!(HostCertOpts::parse("", "bad name", "").is_err());
        assert!(HostCertOpts::parse("", "", "relative/x.pem").is_err());
        assert!(CertSettings::default().validate().is_ok());
        assert!(
            CertSettings {
                fail_days: 40,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
