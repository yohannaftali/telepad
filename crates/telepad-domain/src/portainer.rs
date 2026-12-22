//! Portainer servers, their environments, stacks and containers (#171, #173):
//! values and rules. The tunnel, tokens, certificate and API are
//! `telepad_core::portainer`.

use serde::{Deserialize, Serialize};

use crate::config::HostEntry;

/// Oldest Portainer whose API takes an access token (`X-API-Key`).
pub const MIN_VERSION: &str = "2.11.0";

/// A registered Portainer server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Portainer {
    /// Unique (any case), shown in the list and the page title.
    pub name: String,
    /// The Telepad host the tunnel goes through.
    pub alias: String,
    /// Portainer's port on that host (reached as 127.0.0.1:port there).
    pub port: u16,
    pub https: bool,
    /// Pinned SHA-256 of the HTTPS certificate (`AB:CD:…`), empty until the
    /// first read.
    pub fingerprint: String,
}

impl Portainer {
    /// The keyring entry of its token.
    pub fn token_key(&self) -> String {
        token_key(&self.name)
    }

    /// Its web UI for the browser (Open in Portainer): the host's address.
    pub fn web_url(&self, host: &HostEntry) -> String {
        let addr = if host.hostname.is_empty() {
            host.alias.as_str()
        } else {
            host.hostname.as_str()
        };
        let addr = if addr.contains(':') {
            format!("[{addr}]")
        } else {
            addr.to_string()
        };
        let scheme = if self.https { "https" } else { "http" };
        format!("{scheme}://{addr}:{}/", self.port)
    }
}

/// Key of its token in the password store.
pub fn token_key(name: &str) -> String {
    format!("portainer:{}", name.to_lowercase())
}

/// A name is one line of 1 to 64 characters.
pub fn check_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("A name is needed".into());
    }
    if n.chars().count() > 64 {
        return Err("The name is longer than 64 characters".into());
    }
    if n.chars().any(char::is_control) {
        return Err("The name must be one line".into());
    }
    Ok(())
}

/// One environment (endpoint) of a Portainer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Environment {
    pub id: i64,
    pub name: String,
    /// Portainer's endpoint type (1 Docker, 2 Agent, 3 Azure, 4 Edge,
    /// 5 Kubernetes, 6 Kubernetes agent, 7 Kubernetes Edge).
    pub kind: i64,
    pub url: String,
    /// `None` when Portainer does not say.
    pub up: Option<bool>,
    pub stacks: Option<u64>,
    pub running: Option<u64>,
    pub total: Option<u64>,
}

impl Environment {
    pub fn kind_name(&self) -> &'static str {
        kind_name(self.kind)
    }

    pub fn kubernetes(&self) -> bool {
        matches!(self.kind, 5..=7)
    }

    /// The address its URL points to (`tcp://192.0.2.10:9001` →
    /// `192.0.2.10`); empty for the local socket and Edge agents.
    pub fn address(&self) -> &str {
        let u = self.url.trim();
        let Some((scheme, rest)) = u.split_once("://") else {
            return "";
        };
        if scheme.eq_ignore_ascii_case("unix") || scheme.eq_ignore_ascii_case("npipe") {
            return "";
        }
        let host = rest.split(['/', '?']).next().unwrap_or("");
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        if let Some(v6) = host.strip_prefix('[') {
            return v6.split(']').next().unwrap_or("");
        }
        match host.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
            _ => host,
        }
    }

    /// Runs on the Portainer's own host (local socket).
    pub fn local(&self) -> bool {
        let u = self.url.trim().to_lowercase();
        u.starts_with("unix://") || u.starts_with("npipe://")
    }
}

pub fn kind_name(kind: i64) -> &'static str {
    match kind {
        1 => "Docker",
        2 => "Docker (agent)",
        3 => "Azure ACI",
        4 => "Docker (Edge)",
        5 => "Kubernetes",
        6 => "Kubernetes (agent)",
        7 => "Kubernetes (Edge)",
        _ => "Other",
    }
}

/// One stack of a Portainer. Its environment variables are never read:
/// they often hold secrets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Stack {
    pub id: i64,
    pub name: String,
    /// 1 Swarm, 2 Compose, 3 Kubernetes.
    pub kind: i64,
    pub env: i64,
    pub active: Option<bool>,
    /// Portainer is deploying it (Status 3, e.g. after an update, #173).
    pub deploying: bool,
    /// The last deploy failed (Status 4).
    pub failed: bool,
    /// Unix seconds; `None` when not known.
    pub created: Option<i64>,
    pub updated: Option<i64>,
    pub created_by: String,
    pub updated_by: String,
}

impl Stack {
    /// active, inactive, deploying, error.
    pub fn state(&self) -> &'static str {
        if self.deploying {
            "deploying"
        } else if self.failed {
            "error"
        } else {
            match self.active {
                Some(true) => "active",
                Some(false) => "inactive",
                None => "",
            }
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            1 => "Swarm",
            2 => "Compose",
            3 => "Kubernetes",
            _ => "Other",
        }
    }
}

/// What one read of a Portainer gives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub version: String,
    pub environments: Vec<Environment>,
    pub stacks: Vec<Stack>,
}

/// Why a read failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// No token saved for this Portainer.
    NoToken,
    /// The SSH tunnel did not start, or nothing answers on the port.
    Unreachable(String),
    /// The certificate is not the pinned one.
    CertChanged {
        pinned: String,
        seen: String,
    },
    /// The stack changed in Portainer since the editor loaded it (#173).
    Changed,
    /// 401 / 403: the token is wrong, expired or revoked.
    Rejected,
    /// Older than [`MIN_VERSION`].
    TooOld(String),
    Other(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::NoToken => write!(f, "No API token saved: Edit and paste one"),
            ReadError::Unreachable(e) => write!(f, "Unreachable: {e}"),
            ReadError::CertChanged { pinned, seen } => write!(
                f,
                "The HTTPS certificate changed (was {}, now {}): accept it only if you know why",
                short_fp(pinned),
                short_fp(seen)
            ),
            ReadError::Changed => write!(
                f,
                "The stack was changed in Portainer since you opened it: Reload, or Overwrite with your version"
            ),
            ReadError::Rejected => write!(
                f,
                "Token rejected (401): create a new access token in Portainer (My account ▸ Access tokens)"
            ),
            ReadError::TooOld(v) => write!(
                f,
                "Portainer {v} is too old: access tokens need {MIN_VERSION} or later"
            ),
            ReadError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// `AB:CD:EF:…` cut to the first 8 bytes for messages.
pub fn short_fp(fp: &str) -> String {
    let parts: Vec<&str> = fp.split(':').collect();
    if parts.len() > 8 {
        format!("{}…", parts[..8].join(":"))
    } else {
        fp.to_string()
    }
}

/// `true` for [`MIN_VERSION`] or later (and versions that do not parse:
/// the API answers decide then).
pub fn version_ok(v: &str) -> bool {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let min = semver::Version::new(2, 11, 0);
    let mut parts = clean.split(['-', '+']).next().unwrap_or("").split('.');
    let mut num = || parts.next().and_then(|x| x.parse::<u64>().ok());
    match (num(), num(), num()) {
        (Some(a), b, c) => semver::Version::new(a, b.unwrap_or(0), c.unwrap_or(0)) >= min,
        _ => true,
    }
}

/// A stack variable (`Env` of a Portainer stack).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// Variables from `.env` text (a file or pasted, #173): `NAME=value` per
/// line, blank lines and `#` comments skipped, an optional `export `,
/// values in '…' kept as written, in "…" with `\n` `\t` `\"` `\\`
/// escapes, unquoted values trimmed and cut at ` #`. A later line for the
/// same name wins. Any bad line: an error naming it, nothing taken.
pub fn parse_env_text(text: &str) -> Result<Vec<EnvVar>, String> {
    let mut out: Vec<EnvVar> = Vec::new();
    let mut bad = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((k, v)) = line.split_once('=') else {
            bad.push(format!("line {}: no '=' ({})", i + 1, short_line(line)));
            continue;
        };
        let name = k.trim();
        if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
            bad.push(format!(
                "line {}: '{}' is not a variable name",
                i + 1,
                short_line(name)
            ));
            continue;
        }
        let v = v.trim();
        let value = if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
            v[1..v.len() - 1].to_string()
        } else if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
            unescape(&v[1..v.len() - 1])
        } else {
            v.split(" #").next().unwrap_or("").trim_end().to_string()
        };
        match out.iter_mut().find(|e| e.name == name) {
            Some(e) => e.value = value,
            None => out.push(EnvVar {
                name: name.to_string(),
                value,
            }),
        }
    }
    if bad.is_empty() {
        Ok(out)
    } else {
        let more = if bad.len() > 5 {
            format!(" (and {} more)", bad.len() - 5)
        } else {
            String::new()
        };
        Err(format!("{}{more}", bad[..bad.len().min(5)].join("; ")))
    }
}

fn short_line(s: &str) -> String {
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(40).collect::<String>())
    } else {
        s.to_string()
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// Put `new` into `vars`: same names get the new value, others are added
/// at the end. (added, changed).
pub fn merge_env(vars: &mut Vec<EnvVar>, new: Vec<EnvVar>) -> (usize, usize) {
    let (mut added, mut changed) = (0, 0);
    for v in new {
        match vars.iter_mut().find(|e| e.name == v.name) {
            Some(e) if e.value != v.value => {
                e.value = v.value;
                changed += 1;
            }
            Some(_) => {}
            None => {
                vars.push(v);
                added += 1;
            }
        }
    }
    (added, changed)
}

/// A stack as the editor needs it (#173).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackDetail {
    pub id: i64,
    pub name: String,
    pub kind: i64,
    pub env_id: i64,
    pub active: Option<bool>,
    pub env: Vec<EnvVar>,
    /// Repository URL of a git-based stack (edited in Portainer).
    pub git: Option<String>,
    pub updated: Option<i64>,
    /// The compose file.
    pub file: String,
}

/// A container of a stack (#173), from Docker's `/containers/json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StackContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    /// running, exited, paused, created, restarting, dead.
    pub state: String,
    pub status: String,
    pub ports: String,
}

/// Docker's container list of one stack: compose project or swarm stack label.
pub fn containers_path(s: &Stack) -> String {
    let label = if s.kind == 1 {
        "com.docker.stack.namespace"
    } else {
        "com.docker.compose.project"
    };
    let filters = format!("{{\"label\":[\"{label}={}\"]}}", s.name);
    format!(
        "/api/endpoints/{}/docker/containers/json?all=1&filters={}",
        s.env,
        percent_encode(&filters)
    )
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// What the user can do to a stack or a container (#173).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    StackStart {
        id: i64,
        env: i64,
    },
    StackStop {
        id: i64,
        env: i64,
    },
    StackDelete {
        id: i64,
        env: i64,
    },
    Container {
        env: i64,
        id: String,
        op: ContainerOp,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerOp {
    Start,
    Stop,
    Kill,
    Restart,
    Pause,
    Resume,
    /// `volumes`: also its anonymous volumes (`v=1`).
    Remove {
        volumes: bool,
    },
}

impl ContainerOp {
    pub fn title(self) -> &'static str {
        match self {
            ContainerOp::Start => "Start",
            ContainerOp::Stop => "Stop",
            ContainerOp::Kill => "Kill",
            ContainerOp::Restart => "Restart",
            ContainerOp::Pause => "Pause",
            ContainerOp::Resume => "Resume",
            ContainerOp::Remove { .. } => "Remove",
        }
    }

    /// The actions that fit a container in `state` (Docker's State).
    pub fn for_state(state: &str) -> Vec<ContainerOp> {
        use ContainerOp::*;
        let rm = Remove { volumes: false };
        match state {
            "running" => vec![Stop, Restart, Pause, Kill, rm],
            "paused" => vec![Resume, Kill, rm],
            "restarting" => vec![Stop, Kill, rm],
            _ => vec![Start, rm],
        }
    }

    /// Asks first (and Remove offers the volume option).
    pub fn risky(self) -> bool {
        matches!(self, ContainerOp::Kill | ContainerOp::Remove { .. })
    }
}

impl Action {
    /// Method and path (with query) of the request.
    pub fn request(&self) -> (&'static str, String) {
        match self {
            Action::StackStart { id, env } => {
                ("POST", format!("/api/stacks/{id}/start?endpointId={env}"))
            }
            Action::StackStop { id, env } => {
                ("POST", format!("/api/stacks/{id}/stop?endpointId={env}"))
            }
            Action::StackDelete { id, env } => (
                "DELETE",
                format!("/api/stacks/{id}?endpointId={env}&external=false"),
            ),
            Action::Container { env, id, op } => {
                let base = format!("/api/endpoints/{env}/docker/containers/{id}");
                match op {
                    ContainerOp::Remove { volumes } => (
                        "DELETE",
                        format!("{base}?force=true&v={}", if *volumes { 1 } else { 0 }),
                    ),
                    ContainerOp::Start => ("POST", format!("{base}/start")),
                    ContainerOp::Stop => ("POST", format!("{base}/stop")),
                    ContainerOp::Kill => ("POST", format!("{base}/kill")),
                    ContainerOp::Restart => ("POST", format!("{base}/restart")),
                    ContainerOp::Pause => ("POST", format!("{base}/pause")),
                    ContainerOp::Resume => ("POST", format!("{base}/unpause")),
                }
            }
        }
    }
}

/// The editor's Update the stack (#173).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackUpdate {
    pub id: i64,
    pub env: i64,
    pub file: String,
    pub vars: Vec<EnvVar>,
    pub prune: bool,
    /// Re-pull image and redeploy.
    pub repull: bool,
}

/// Why Telepad does not offer changes for a stack, if it does not.
pub fn stack_locked(s: &Stack, env: Option<&Environment>) -> Option<&'static str> {
    if s.kind == 3 {
        return Some("Kubernetes stacks are changed in Portainer");
    }
    if env.is_some_and(|e| matches!(e.kind, 4 | 7)) {
        return Some("Edge environments are changed in Portainer");
    }
    None
}

/// The Telepad host an environment runs on (#171): the Portainer's own
/// host for the local socket, else the host whose address or alias is the
/// URL's address, or whose alias is the environment's name (Edge).
pub fn env_host<'a>(
    env: &Environment,
    portainer_alias: &str,
    hosts: &'a [HostEntry],
) -> Option<&'a HostEntry> {
    if env.local() {
        return hosts.iter().find(|h| h.alias == portainer_alias);
    }
    let addr = env.address();
    if !addr.is_empty()
        && let Some(h) = hosts
            .iter()
            .find(|h| h.hostname.eq_ignore_ascii_case(addr) || h.alias.eq_ignore_ascii_case(addr))
    {
        return Some(h);
    }
    hosts
        .iter()
        .find(|h| !env.name.is_empty() && h.alias.eq_ignore_ascii_case(&env.name))
}

/// The page of an environment in Portainer's web UI.
pub fn env_url(base: &str, env: &Environment) -> String {
    let area = if env.kubernetes() {
        "kubernetes"
    } else {
        "docker"
    };
    format!("{base}#!/{}/{area}/dashboard", env.id)
}

/// The page of a stack in Portainer's web UI.
pub fn stack_url(base: &str, s: &Stack) -> String {
    if s.kind == 3 {
        format!("{base}#!/{}/kubernetes/applications", s.env)
    } else {
        format!(
            "{base}#!/{}/docker/stacks/{}?id={}&type={}&regular=true",
            s.env, s.name, s.id, s.kind
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_from_2_11_take_a_token() {
        assert!(version_ok("2.11.0"));
        assert!(version_ok("2.21.4"));
        assert!(version_ok("v2.19.4-ee"));
        assert!(version_ok("3.0"));
        assert!(!version_ok("2.10.9"));
        assert!(!version_ok("1.24.2"));
        assert!(version_ok("unknown"));
    }
}
