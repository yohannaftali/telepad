//! Security checks (#235-#240): what `secread.sh` reads on a host, the rules
//! that turn it into findings, and the model the Security page shows.
//!
//! Everything here is read-only towards the host. `secread.sh` runs inline as
//! the login user, or as root through the argument-less helper of #236
//! ([`helper`]). Pure functions only: the app layer keeps the approved
//! baseline, the accept marks and the IOC list and passes them in.

pub mod baseline;
pub mod eval;
pub mod helper;
pub mod ioc;
pub mod parse;
pub mod profiles;

use serde::{Deserialize, Serialize};

pub use eval::{Input, evaluate};

/// The read-only security script (all modes).
pub const SCRIPT: &str = include_str!("../secread.sh");
/// Its `TPV` version; the helper of #236 reports it back.
pub const SCRIPT_VERSION: u32 = 2;

/// How bad a finding is; ordered from harmless to worst.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum Severity {
    NotApplicable,
    #[default]
    Ok,
    Info,
    /// The check could not read what it needs (#236: set up read access).
    NeedsAccess,
    Warn,
    Fail,
}

impl Severity {
    pub fn title(self) -> &'static str {
        match self {
            Severity::NotApplicable => "Not applicable",
            Severity::Ok => "OK",
            Severity::Info => "Info",
            Severity::NeedsAccess => "Needs read access",
            Severity::Warn => "Warn",
            Severity::Fail => "Fail",
        }
    }

    /// Shown as a flag on the overview (#235: Fail only; Warn stays on the
    /// host and Security pages).
    pub fn flags(self) -> bool {
        self == Severity::Fail
    }
}

/// One thing a check found on one host.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Finding {
    /// Check id from [`CHECKS`].
    pub check: String,
    pub severity: Severity,
    /// One line: what was found.
    pub detail: String,
    /// Stable key of what was found (path, port, fingerprint …): with the
    /// host and the check it names an accept mark or a baseline item.
    pub key: String,
    /// Lines that show it (a crontab line, a log line, a rule).
    pub evidence: Vec<String>,
    /// Set when it is a baseline item: Approve adds it to the baseline
    /// (#237) instead of an accept mark.
    pub approve: Option<baseline::Item>,
}

impl Finding {
    pub fn new(
        check: &str,
        severity: Severity,
        key: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            check: check.into(),
            severity,
            key: key.into(),
            detail: detail.into(),
            ..Default::default()
        }
    }

    pub fn evidence(mut self, lines: impl IntoIterator<Item = String>) -> Self {
        self.evidence.extend(lines);
        self
    }

    pub fn title(&self) -> &'static str {
        check_title(&self.check)
    }
}

/// A check Telepad runs: id, title, whether it needs root, and what to do.
#[derive(Debug, Clone, Copy)]
pub struct CheckInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub needs_root: bool,
    /// One sentence for the manual / tooltip: what to do when it fires.
    pub advice: &'static str,
}

macro_rules! checks {
    ($( $id:literal, $title:literal, $root:literal, $advice:literal; )*) => {
        /// Every check, in the order the manual lists them.
        pub const CHECKS: &[CheckInfo] = &[$( CheckInfo { id: $id, title: $title, needs_root: $root, advice: $advice } ),*];
    };
}

checks! {
    // #235
    "exposed_service", "Sensitive service on all interfaces", false, "Bind the service to 127.0.0.1 or a private address, or firewall the port.";
    "mail_queue", "Mail queue", false, "Look at the top senders: a large or growing queue often means a mailbox or script sends spam.";
    "audit_result", "Host audit result", false, "Open the evidence lines and fix what the audit script reported.";
    "audit_stale", "Audit result is stale", false, "The audit job stopped writing its result: check its cron entry and log.";
    // #236
    "helper", "Security read helper", true, "Set up security read access… installs or renews the read-only helper.";
    "read_access", "Read access", true, "Some checks could not read what they need: Set up security read access….";
    // #237
    "startup_new", "New startup entry", true, "Check who added it; approve it if it is yours, else remove it and look for how it got there.";
    "startup_suspicious", "Startup entry runs from a temporary or hidden place", true, "Programs started from /tmp, /dev/shm, hidden folders or a download piped to a shell are a classic foothold.";
    "ssh_key_new", "New SSH key", true, "A key nobody approved can log in without a password: remove it unless it is known.";
    "ssh_key_nologin", "SSH key on an account without a login shell", true, "Service accounts rarely need SSH keys: remove the key or explain it.";
    "proc_deleted", "Process runs a deleted or in-memory program", true, "Programs that deleted themselves after starting are typical of malware.";
    "proc_temp", "Process runs from a temporary or hidden folder", true, "Find out what started it; legitimate software rarely runs from /tmp or hidden folders.";
    "proc_disguised", "Process hides what it is", true, "Its name or title imitates another program (a kernel thread, a system daemon).";
    "proc_cpu", "Unknown process keeps the CPU busy", true, "A process that holds most of a CPU for a long time can be a miner.";
    "conn_interpreter", "Shell or script interpreter holds an outbound connection", true, "This is how a reverse shell looks: find the process and its parent.";
    "conn_smtp", "Outbound mail from a host that does not send mail", true, "Mark the host as a mail sender if it should send mail, else find the sender.";
    "conn_new", "New outbound destination", true, "Approve destinations the host normally talks to.";
    "mount_noexec", "Temporary folder allows running programs", false, "Mount /tmp, /var/tmp and /dev/shm with noexec,nosuid.";
    "sudo_risky", "Risky passwordless sudo rule", true, "Restrict the rule to fixed arguments or remove NOPASSWD: these programs can start a root shell or read any file.";
    "writable_exec", "Root runs a program anyone can change", true, "Fix the permissions of the program or its folder.";
    "firewall_drift", "Firewall rules in memory differ from the saved rules", true, "Save the rules or reload the saved ones: the running rules are lost on reboot.";
    "integrity", "Changed package files", true, "A program or library differs from its package: reinstall it and find out why.";
    // #238
    "ioc_match", "Indicator of compromise seen", false, "Investigate the host: one of your IOCs is in its connections, processes or files.";
    // #239
    "log_spray", "Password spraying or brute force", true, "Block the addresses, lock or reset the targeted accounts, turn on lockout.";
    "log_success_after_fail", "Login succeeded after failures", true, "Treat the account as compromised until the owner confirms the login.";
    "log_burst", "Burst of logins", true, "Many logins in seconds from one address: a script uses this account.";
    "log_injection", "Injection attempt in mail", true, "Someone tries to run commands through mail addresses: block the address and check that the mail software is patched.";
    "log_webshell", "Possible web shell request", true, "A script page outside the application answered: look for the file and remove it.";
    // #240
    "app_webshell", "Web shell pattern in a web root", true, "Inspect the file; remove it if it is not part of the application.";
    "app_recent_script", "Script file changed in a web root", true, "Approve it if you deployed it, else inspect it.";
    "app_public_secret", "Secret or dump in a public folder", true, "Move it out of the web root: anyone can download it.";
    "app_rule", "Known-unsafe setting", true, "Change the setting as the rule's reference explains, also in templates the application rebuilds its config from.";
    "app_pid_stale", "Service reports running but its process is gone", true, "Restart the service and check why it stopped.";
    "app_cron_block", "Cron entry outside an application's managed block", true, "Entries outside the block the application manages were added by hand or by someone else.";
    "app_eol", "Application past end of support", false, "Upgrade to a supported release.";
}

/// Title of check `id` (the id itself when unknown).
pub fn check_title(id: &str) -> &'static str {
    CHECKS
        .iter()
        .find(|c| c.id == id)
        .map_or("Unknown check", |c| c.title)
}

pub fn check_info(id: &str) -> Option<&'static CheckInfo> {
    CHECKS.iter().find(|c| c.id == id)
}

/// Editable security settings (`settings` table `security_settings`, JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Ports that must not listen on every interface (#235).
    pub sensitive_ports: Vec<(u16, String)>,
    /// Mail queue Warn / Fail (#235).
    pub mailq_warn: u32,
    pub mailq_fail: u32,
    /// An audit result older than this (hours) is stale (#235).
    pub audit_max_age_hours: u32,
    /// CPU % that counts as busy, and how many rounds in a row (#237).
    pub cpu_busy_pct: u32,
    pub cpu_busy_rounds: u32,
    /// Programs whose passwordless sudo rule is risky (#237).
    pub risky_sudo: Vec<String>,
    /// Log rules (#239): one account failed from ≥ `spray_addresses`
    /// addresses, one address failed on ≥ `spray_accounts` accounts, a
    /// success from an address with ≥ `success_after` failures, ≥
    /// `burst_logins` successes within `burst_secs`.
    pub spray_addresses: u32,
    pub spray_accounts: u32,
    pub success_after: u32,
    pub burst_logins: u32,
    pub burst_secs: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sensitive_ports: DEFAULT_PORTS
                .iter()
                .map(|(p, n)| (*p, n.to_string()))
                .collect(),
            mailq_warn: 200,
            mailq_fail: 1000,
            audit_max_age_hours: 26,
            cpu_busy_pct: 80,
            cpu_busy_rounds: 3,
            risky_sudo: RISKY_SUDO.iter().map(|s| s.to_string()).collect(),
            spray_addresses: 5,
            spray_accounts: 5,
            success_after: 5,
            burst_logins: 5,
            burst_secs: 10,
        }
    }
}

impl Settings {
    /// Read the JSON setting; anything unreadable is the default.
    pub fn from_json(s: &str) -> Self {
        serde_json::from_str(s).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.mailq_warn == 0 || self.mailq_fail < self.mailq_warn {
            return Err("Mail queue: Fail must be at least Warn, and Warn above 0".into());
        }
        if !(1..=24 * 30).contains(&self.audit_max_age_hours) {
            return Err("Audit result age: 1 to 720 hours".into());
        }
        if !(10..=100).contains(&self.cpu_busy_pct) || !(1..=100).contains(&self.cpu_busy_rounds) {
            return Err("CPU: 10 to 100 %, 1 to 100 rounds".into());
        }
        for (p, n) in &self.sensitive_ports {
            if *p == 0 || n.trim().is_empty() || n.contains(['\n', '|']) {
                return Err(format!("Port {p}: needs a number above 0 and a name"));
            }
        }
        for s in &self.risky_sudo {
            if s.trim().is_empty() || s.contains(['/', ' ', '\n']) {
                return Err(format!("Risky sudo program \"{s}\": one program name"));
            }
        }
        if [
            self.spray_addresses,
            self.spray_accounts,
            self.success_after,
            self.burst_logins,
            self.burst_secs,
        ]
        .contains(&0)
        {
            return Err("Log rule thresholds must be above 0".into());
        }
        Ok(())
    }
}

/// Services that should not listen on every interface (#235).
pub const DEFAULT_PORTS: &[(u16, &str)] = &[
    (11211, "memcached"),
    (6379, "Redis"),
    (3306, "MySQL / MariaDB"),
    (5432, "PostgreSQL"),
    (27017, "MongoDB"),
    (9200, "Elasticsearch / OpenSearch"),
    (9300, "Elasticsearch / OpenSearch cluster"),
    (2379, "etcd"),
    (2375, "Docker API (no TLS)"),
    (2376, "Docker API"),
    (10250, "Kubelet"),
    (15672, "RabbitMQ management"),
    (5984, "CouchDB"),
    (8086, "InfluxDB"),
    (7071, "mail server admin console"),
    (10000, "Webmin"),
];

/// Programs with documented shell or file-read escapes (GTFOBins-style):
/// a passwordless sudo rule for them is as good as root (#237).
pub const RISKY_SUDO: &[&str] = &[
    "vi",
    "vim",
    "nano",
    "emacs",
    "ed",
    "less",
    "more",
    "man",
    "find",
    "awk",
    "gawk",
    "sed",
    "tar",
    "zip",
    "unzip",
    "rsync",
    "env",
    "perl",
    "python",
    "python3",
    "ruby",
    "php",
    "node",
    "lua",
    "bash",
    "sh",
    "dash",
    "zsh",
    "su",
    "cp",
    "mv",
    "tee",
    "dd",
    "cat",
    "chmod",
    "chown",
    "git",
    "apt",
    "apt-get",
    "yum",
    "dnf",
    "rpm",
    "dpkg",
    "pip",
    "npm",
    "make",
    "docker",
    "systemctl",
    "journalctl",
    "nmap",
    "tcpdump",
    "openssl",
    "crontab",
    "mount",
    "postfix",
    "postconf",
    "postmap",
    "sendmail",
    "exim",
    "exim4",
    "mysql",
    "psql",
    "ssh",
    "scp",
    "socat",
    "nc",
    "wget",
    "curl",
];

/// An accepted finding (#235): known and accepted, so it stops flagging but
/// stays visible (`telepad.db` `sec_accepts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accept {
    pub alias: String,
    pub check: String,
    pub key: String,
    pub note: String,
    /// Who accepted it (this computer's user name).
    pub who: String,
    pub at: i64,
}

/// Per-host security options (`telepad.db` `sec_hosts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostOpts {
    /// The host sends mail itself (#237: outbound SMTP is expected).
    pub mail_sender: bool,
    /// Profiles of #240 turned off for this host.
    pub profiles_off: Vec<String>,
}

/// What `telepad.db` holds for the Security page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stored {
    pub settings: Settings,
    pub accepts: Vec<Accept>,
    pub iocs: Vec<ioc::Ioc>,
    pub hosts: std::collections::BTreeMap<String, HostOpts>,
    /// Certificates (#233, #234): thresholds and per-host options.
    pub cert_settings: crate::certs::CertSettings,
    pub cert_hosts: std::collections::BTreeMap<String, crate::certs::HostCertOpts>,
}

/// The host's state for the summary row: worst severity and counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub worst: Severity,
    pub fail: usize,
    pub warn: usize,
    pub needs_access: usize,
    pub info: usize,
    pub accepted: usize,
}

impl Summary {
    pub fn of<'a>(findings: impl IntoIterator<Item = (&'a Finding, bool)>) -> Self {
        let mut s = Summary::default();
        for (f, accepted) in findings {
            if accepted {
                s.accepted += 1;
                continue;
            }
            s.worst = s.worst.max(f.severity);
            match f.severity {
                Severity::Fail => s.fail += 1,
                Severity::Warn => s.warn += 1,
                Severity::NeedsAccess => s.needs_access += 1,
                Severity::Info => s.info += 1,
                _ => {}
            }
        }
        s
    }
}

/// Facts the live tier reads every round (#235, #237).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveSec {
    pub meta: Meta,
    pub procs: Vec<Proc>,
    pub conns: Vec<Conn>,
    pub mailq: Option<MailQueue>,
    /// What could not be read (`N|` lines).
    pub noaccess: Vec<String>,
}

/// Facts the slow tier reads (every 6 hours by default).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlowSec {
    pub meta: Meta,
    /// Startup entries: files and their meaningful lines (#237).
    pub startup: Vec<baseline::Entry>,
    pub keys: Vec<AccountKey>,
    pub mounts: Vec<(String, String)>,
    /// Passwordless sudo rules and `Cmnd_Alias` lines (file, rule).
    pub sudo: Vec<(String, String)>,
    /// Programs root starts that anyone may change (path, why).
    pub writable: Vec<(String, String)>,
    pub firewall: Vec<Firewall>,
    pub audits: Vec<Audit>,
    /// Applications the profiles of #240 know.
    pub apps: Vec<App>,
    pub noaccess: Vec<String>,
}

/// `===SECMETA===` of one run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub version: u32,
    pub mode: String,
    pub uid: Option<u32>,
    pub user: String,
    /// The host's clock (Unix seconds).
    pub now: Option<i64>,
    /// `helper` (as root through #236) or `inline` (as the login user).
    pub via: String,
    /// Helper only: its SHA-256, `ls -ln` mode|uid|gid of itself and of its
    /// sudoers file, and that file's lines.
    pub sha: String,
    pub self_stat: String,
    pub sudoers_stat: String,
    pub sudoers_lines: Vec<String>,
    /// From the collection script: `root`, `usable`, `norule` or `absent`.
    pub helper: String,
}

impl Meta {
    pub fn root(&self) -> bool {
        self.uid == Some(0)
    }
}

/// A process one of the process rules picked out on the host.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proc {
    pub pid: u32,
    pub user: String,
    pub cpu: Option<f32>,
    /// Why the host listed it: deleted, temp, hidden, kthread-title,
    /// kthread-name, title, cpu.
    pub why: String,
    pub exe: String,
    pub args: String,
}

/// An established TCP connection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conn {
    /// The local port is not a listening one.
    pub outbound: bool,
    pub local: String,
    pub remote_ip: String,
    pub remote_port: u16,
    /// First program in `users:((...))`, and its pid.
    pub process: String,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailQueue {
    /// `postfix` or `exim`.
    pub tool: String,
    pub count: u32,
    /// Senders by queued messages, most first.
    pub senders: Vec<(String, u32)>,
}

/// One line of an account's `authorized_keys` (#237).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountKey {
    pub user: String,
    pub shell: String,
    pub path: String,
    pub kind: String,
    pub fingerprint: String,
    pub comment: String,
    pub options: String,
}

impl AccountKey {
    pub fn login_shell(&self) -> bool {
        !(self.shell.is_empty()
            || ["nologin", "false", "sync", "shutdown", "halt"]
                .iter()
                .any(|n| self.shell.ends_with(n)))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Firewall {
    /// `ipv4`, `ipv6` or `firewalld`.
    pub kind: String,
    pub running: String,
    pub saved: String,
    pub file: String,
}

/// A host audit result (#235): a result file or the Lynis report.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audit {
    pub path: String,
    pub name: String,
    /// `ok`, `warn`, `fail` or empty when the file gives none.
    pub status: String,
    /// When it was written (its `time=` line, else the file's mtime).
    pub time: Option<i64>,
    pub lines: Vec<String>,
    /// Lynis: hardening index, warnings and suggestions.
    pub lynis: Option<(Option<u32>, u32, u32)>,
}

/// An application a profile of #240 knows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    pub profile: String,
    pub version: String,
    pub detail: String,
}

/// Result of the daily package integrity job (#237).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Integrity {
    pub meta: Meta,
    pub tool: String,
    /// `rpm -Va` / `debsums` / `dpkg --verify` lines of changed files.
    pub changed: Vec<String>,
    pub noaccess: Vec<String>,
}

/// Result of the daily application scan (#240).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppScan {
    pub meta: Meta,
    pub roots: Vec<String>,
    /// Files with a web shell pattern: path, uid|mode|mtime, sha, pattern.
    pub shells: Vec<WebFile>,
    /// Script files in the roots: path and mtime (the baseline of #240).
    pub scripts: Vec<WebFile>,
    /// Dumps / archives / config copies in public folders.
    pub dumps: Vec<WebFile>,
    pub rules: Vec<RuleHit>,
    pub pids: Vec<PidFile>,
    /// Lines outside an application's managed crontab block (file, line).
    pub cron_block: Vec<(String, String)>,
    pub noaccess: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebFile {
    pub path: String,
    pub mtime: Option<i64>,
    pub sha: String,
    pub pattern: String,
}

/// One advisory rule checked in one file (#240).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleHit {
    pub rule: String,
    pub file: String,
    pub unsafe_found: bool,
    pub safe_found: bool,
    pub noaccess: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PidFile {
    pub path: String,
    pub pid: u32,
    pub alive: bool,
}

/// The last result of a background security read, kept in `update.db`.
#[derive(Debug, Clone, PartialEq)]
pub enum JobRead {
    Integrity(Integrity),
    AppScan(AppScan),
    Certs(crate::certs::CertRead),
}

impl JobRead {
    /// Its name in `update.db`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Integrity(_) => "integrity",
            Self::AppScan(_) => "appscan",
            Self::Certs(_) => "certs",
        }
    }
}

/// JSON of a job result for `update.db` (the app crate has no JSON library).
pub fn to_json<T: Serialize>(x: &T) -> Option<String> {
    serde_json::to_string(x).ok()
}

pub fn from_json<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_str(s).ok()
}

/// Hide secrets in a command or config line before it is shown or stored:
/// values after password / token / secret keys and `mysql -p<password>`.
pub fn mask(line: &str) -> String {
    use std::sync::OnceLock;
    static KEYED: OnceLock<Option<regex::Regex>> = OnceLock::new();
    static MYSQL: OnceLock<Option<regex::Regex>> = OnceLock::new();
    let keyed = KEYED.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)((?:^|[^A-Za-z])(?:pass(?:word|wd)?|pwd|secret|token|api[_-]?key|auth[_-]?key|credentials?)[A-Za-z0-9_]*\s*[=:]\s*|--?(?:pass(?:word|wd)?|token|secret|api[_-]?key)[ =])("[^"]*"|'[^']*'|[^\s"';|&]+)"#,
        )
        .ok()
    });
    let mysql = MYSQL.get_or_init(|| regex::Regex::new(r"(\s-p)([^\s]+)").ok());
    let mut out = crate::history::mask_secrets(line);
    if let Some(re) = keyed {
        out = re.replace_all(&out, "${1}***").into_owned();
    }
    if let Some(re) = mysql {
        out = re.replace_all(&out, "${1}***").into_owned();
    }
    out
}

/// `s` as one single-quoted shell word. The scripts are passed this way, not
/// as `$(cat <<EOF …)`: bash 3.2 (macOS `sh`) cannot parse `case … )`
/// patterns inside a command substitution.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The collection script's security part: `secread.sh` as `TPSEC`, run
/// through the helper when it is set up (#236), else inline.
pub fn collect_block() -> String {
    format!(
        "TPSEC={}\n{}",
        shell_quote(&SCRIPT.replace('\r', "")),
        COLLECT_CALL
    )
}

const COLLECT_CALL: &str = r#"TPSH=/usr/local/libexec/telepad-secread
tp_sec_state=absent
if [ "$(id -u 2>/dev/null)" = 0 ]; then tp_sec_state=root
elif [ -f "$TPSH" ]; then
  if sudo -n -l "$TPSH" >/dev/null 2>&1; then tp_sec_state=usable; else tp_sec_state=norule; fi
fi
echo "===SECHELPER==="
echo "state=$tp_sec_state"
tp_sec() {
  if [ "$tp_sec_state" = usable ]; then printf '%s\n' "$1" | sudo -n "$TPSH" 2>/dev/null
  else printf '%s\n' "$1" | sh -c "$TPSEC" telepad-secread 2>/dev/null; fi
}
tp_sec live
[ -n "$TP_SLOW" ] && tp_sec slow
"#;

/// A security job script (#237 integrity, #240 appscan, #238 hunt, #239
/// logs): the mode and its data lines go on stdin of `secread.sh`, inline or
/// through the helper.
pub fn job_script(mode: &str, data: &[String]) -> String {
    let mut input = String::from(mode);
    input.push('\n');
    for d in data {
        input.push_str(d);
        input.push('\n');
    }
    format!(
        "TPSEC={}\nTPIN={}\nTPSH=/usr/local/libexec/telepad-secread\n\
         if [ \"$(id -u 2>/dev/null)\" != 0 ] && [ -f \"$TPSH\" ] && sudo -n -l \"$TPSH\" >/dev/null 2>&1; then\n  \
         printf '%s' \"$TPIN\" | sudo -n \"$TPSH\" 2>/dev/null\nelse\n  printf '%s' \"$TPIN\" | sh -c \"$TPSEC\" telepad-secread 2>/dev/null\nfi\n",
        shell_quote(&SCRIPT.replace('\r', "")),
        shell_quote(&input)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_masked_in_lines() {
        let m = mask("0 2 * * * root mysqldump -uroot -phunter2 --password=hunter2 db | gzip");
        assert!(!m.contains("hunter2"), "{m}");
        assert!(m.contains("-p***") && m.contains("--password=***"), "{m}");
        assert!(!mask("export API_KEY='abc123'").contains("abc123"));
        assert!(!mask("TOKEN=xyz curl x").contains("xyz"));
        assert_eq!(mask("mkdir -p /srv/app"), "mkdir -p /srv/app");
        assert_eq!(
            mask("ops ALL=(ALL) NOPASSWD: ALL"),
            "ops ALL=(ALL) NOPASSWD: ALL"
        );
        assert!(!mask("DB_PASSWORD=s3cr3t ./run").contains("s3cr3t"));
    }

    #[test]
    fn checks_have_unique_ids_and_advice() {
        let mut ids: Vec<&str> = CHECKS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(
            CHECKS
                .iter()
                .all(|c| !c.advice.is_empty() && !c.title.is_empty())
        );
    }

    #[test]
    fn severity_orders_from_harmless_to_worst() {
        assert!(Severity::Fail > Severity::Warn);
        assert!(Severity::Warn > Severity::NeedsAccess);
        assert!(Severity::NeedsAccess > Severity::Info);
        assert!(Severity::Ok > Severity::NotApplicable);
    }

    #[test]
    fn settings_round_trip_and_validate() {
        let s = Settings::default();
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert!(s.validate().is_ok());
        assert_eq!(Settings::from_json("not json"), s);
        let bad = Settings {
            mailq_fail: 10,
            ..Settings::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn scripts_embed_secread_as_quoted_words() {
        assert!(SCRIPT.contains(&format!("TPV={SCRIPT_VERSION}")));
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        let b = collect_block();
        assert!(b.starts_with("TPSEC='") && !b.contains("$(cat <<"));
        assert!(b.contains("tp_sec live") && b.contains("===SECHELPER==="));
        let j = job_script("hunt", &["text|it's $(reboot)".into()]);
        assert!(j.contains("TPIN='hunt\ntext|it'\\''s $(reboot)\n'"), "{j}");
    }
}
