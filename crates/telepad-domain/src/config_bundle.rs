//! Every Telepad setting as one value (#226): what an import would change, and
//! what is wrong with it. JSON, zip and backups are in
//! `telepad_core::config_bundle`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::{HostEntry, Inventory, SetKind};
use crate::history::Entry;
use crate::prefs::{Current, WorkspacePrefs};
use crate::store::ImportMode;
use crate::strategy::{Every, Strategy};

/// `format` of a [`TelepadConfig`] document.
pub const FORMAT: &str = "telepad/config";
/// Version of the JSON document; a newer one is refused.
pub const VERSION: u32 = 1;
/// `format` of a zip's `manifest.json`.
pub const ZIP_FORMAT: &str = "telepad/config-zip";

/// One saved database connection, without its password.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DbConnection {
    pub key: String,
    pub user: String,
    pub database: String,
    pub save_password: bool,
    pub read_only: bool,
}

impl From<&crate::db::Profile> for DbConnection {
    fn from(p: &crate::db::Profile) -> Self {
        Self {
            key: p.key.clone(),
            user: p.user.clone(),
            database: p.database.clone(),
            save_password: p.save_password,
            read_only: p.read_only,
        }
    }
}

impl DbConnection {
    pub fn profile(&self) -> crate::db::Profile {
        crate::db::Profile {
            key: self.key.clone(),
            user: self.user.clone(),
            database: self.database.clone(),
            save_password: self.save_password,
            read_only: self.read_only,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NamedLayout {
    pub label: String,
    pub layout: String,
}

/// `preference.db`: named workspaces (#94).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspaces {
    /// Layout of `<own>`.
    pub own: String,
    pub custom: Vec<NamedLayout>,
    /// `<own>`, `<none>` or a custom label.
    pub current: String,
}

impl From<&WorkspacePrefs> for Workspaces {
    fn from(p: &WorkspacePrefs) -> Self {
        Self {
            own: p.own.clone(),
            custom: p
                .custom
                .iter()
                .map(|(label, layout)| NamedLayout {
                    label: label.clone(),
                    layout: layout.clone(),
                })
                .collect(),
            current: p.current.label().to_string(),
        }
    }
}

/// `update.db`: the Update Strategy (#122) and hosts paused one by one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrategyConf {
    pub paused: bool,
    pub ping_on: bool,
    pub ping_secs: u32,
    pub live_on: bool,
    pub live_secs: u32,
    pub slow_on: bool,
    pub slow_secs: u32,
    pub static_on: bool,
    pub static_secs: u32,
    pub ssh_retry_secs: u32,
    pub paused_hosts: Vec<String>,
}

impl Default for StrategyConf {
    fn default() -> Self {
        Self::of(&Strategy::default(), &[])
    }
}

impl StrategyConf {
    pub fn of(s: &Strategy, paused_hosts: &[String]) -> Self {
        Self {
            paused: s.paused,
            ping_on: s.ping.on,
            ping_secs: s.ping.secs,
            live_on: s.live.on,
            live_secs: s.live.secs,
            slow_on: s.slow.on,
            slow_secs: s.slow.secs,
            static_on: s.static_info.on,
            static_secs: s.static_info.secs,
            ssh_retry_secs: s.ssh_retry,
            paused_hosts: paused_hosts.to_vec(),
        }
    }

    pub fn strategy(&self) -> Strategy {
        let e = |on, secs| Every { on, secs };
        Strategy {
            paused: self.paused,
            ping: e(self.ping_on, self.ping_secs),
            live: e(self.live_on, self.live_secs),
            slow: e(self.slow_on, self.slow_secs),
            static_info: e(self.static_on, self.static_secs),
            ssh_retry: self.ssh_retry_secs,
        }
    }
}

/// Everything Telepad keeps as configuration, as one JSON document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelepadConfig {
    pub format: String,
    pub version: u32,
    /// Hosts, global OpenSSH text, Remote Desktop settings, groups,
    /// clusters, Portainers (`telepad.db`; no token, no password).
    pub inventory: Inventory,
    /// The `settings` table of `telepad.db` (view settings, software update,
    /// file window folders and transfer options, hidden grid columns, Host
    /// Management file).
    pub settings: BTreeMap<String, String>,
    /// Saved database connections (`telepad.db`; never a password).
    pub db_connections: Vec<DbConnection>,
    pub workspaces: Workspaces,
    pub strategy: StrategyConf,
    /// `SSH_IDENTITY_FILE` from `.env` (a path, never the key); empty = none.
    pub identity_file: String,
    /// The Security page's IOC list (#238).
    pub iocs: Vec<crate::security::ioc::Ioc>,
}

impl Default for TelepadConfig {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            inventory: Inventory::default(),
            settings: BTreeMap::new(),
            db_connections: Vec::new(),
            workspaces: Workspaces::default(),
            strategy: StrategyConf::default(),
            identity_file: String::new(),
            iocs: Vec::new(),
        }
    }
}

/// A problem with a document; `line` when JSON parsing found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: Option<usize>,
    pub text: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.text),
            None => f.write_str(&self.text),
        }
    }
}

/// Everything the database layers would refuse, listed at once.
pub fn validate(c: &TelepadConfig) -> Vec<String> {
    let mut p = Vec::new();
    if c.format != FORMAT {
        p.push(format!("format is \"{}\", expected \"{FORMAT}\"", c.format));
    }
    if c.version > VERSION {
        p.push(format!(
            "version {} is from a newer Telepad (this one reads up to {VERSION})",
            c.version
        ));
    }
    for i in &c.iocs {
        if let Err(e) = crate::security::ioc::validate(i.kind, &i.value) {
            p.push(format!("IOC {}: {e}", i.value));
        }
    }
    let mut aliases = BTreeSet::new();
    for h in &c.inventory.hosts {
        if let Err(e) = h.validate() {
            p.push(format!("host {}: {e}", h.alias));
        }
        if !aliases.insert(h.alias.to_lowercase()) {
            p.push(format!("host {} appears twice", h.alias));
        }
    }
    for (alias, r) in &c.inventory.rdp {
        if let Err(e) = r.validate() {
            p.push(format!("{alias} (Remote Desktop): {e}"));
        }
        if !aliases.contains(&alias.to_lowercase()) {
            p.push(format!("Remote Desktop settings for {alias}: no such host"));
        }
    }
    for (kind, sets) in &c.inventory.sets {
        let mut seen = BTreeSet::new();
        for s in sets {
            if let Err(e) = crate::config::check_set_name(*kind, &s.name) {
                p.push(e);
            }
            if !seen.insert(s.name.to_lowercase()) {
                p.push(format!("{} {} appears twice", kind.title(), s.name));
            }
        }
    }
    let mut names = BTreeSet::new();
    for pt in &c.inventory.portainers {
        if let Err(e) = crate::portainer::check_name(&pt.name) {
            p.push(format!("Portainer {}: {e}", pt.name));
        }
        if !names.insert(pt.name.to_lowercase()) {
            p.push(format!("Portainer {} appears twice", pt.name));
        }
        if !aliases.contains(&pt.alias.to_lowercase()) {
            p.push(format!("Portainer {}: no host {}", pt.name, pt.alias));
        }
        if pt.port == 0 {
            p.push(format!("Portainer {}: port 0", pt.name));
        }
    }
    for (k, v) in &c.settings {
        if k.trim().is_empty() {
            p.push("a setting has an empty name".into());
        }
        if k.starts_with("ui_theme") && !["system", "light", "dark"].contains(&v.as_str()) {
            p.push(format!("{k}: system, light or dark"));
        }
    }
    let mut keys = BTreeSet::new();
    for d in &c.db_connections {
        if d.key.trim().is_empty() {
            p.push("a database connection has an empty key".into());
        } else if !keys.insert(d.key.clone()) {
            p.push(format!("database connection {} appears twice", d.key));
        }
    }
    let mut wp = WorkspacePrefs::default();
    for w in &c.workspaces.custom {
        match wp.check_label(&w.label) {
            Ok(l) => wp.custom.push((l, w.layout.clone())),
            Err(e) => p.push(format!("workspace \"{}\": {e}", w.label)),
        }
    }
    let cur = c.workspaces.current.trim();
    if !cur.is_empty()
        && cur != crate::prefs::OWN_LABEL
        && cur != crate::prefs::NONE_LABEL
        && !wp.custom.iter().any(|(l, _)| l == cur)
    {
        p.push(format!("current workspace \"{cur}\" is not in the list"));
    }
    if let Err(e) = c.strategy.strategy().validate() {
        p.push(format!("Update Strategy: {e}"));
    }
    if c.identity_file.contains(['\n', '\r']) {
        p.push("identity_file: one line".into());
    }
    p
}

/// The workspaces after a save / import: `Replace` takes the document's,
/// `Merge` adds its custom ones (same label: the document wins), takes its
/// `<own>` when it has one and keeps the current workspace.
pub fn merge_workspaces(
    current: &WorkspacePrefs,
    w: &Workspaces,
    mode: ImportMode,
) -> WorkspacePrefs {
    let parse_current = |s: &str| match s.trim() {
        crate::prefs::NONE_LABEL => Current::None,
        crate::prefs::OWN_LABEL | "" => Current::Own,
        l => Current::Custom(l.to_string()),
    };
    let mut out = match mode {
        ImportMode::Replace => WorkspacePrefs {
            own: w.own.clone(),
            custom: Vec::new(),
            current: parse_current(&w.current),
        },
        ImportMode::Merge => {
            let mut p = current.clone();
            if !w.own.is_empty() {
                p.own = w.own.clone();
            }
            p
        }
    };
    for n in &w.custom {
        let label = n.label.trim();
        match out
            .custom
            .iter_mut()
            .find(|(l, _)| l.eq_ignore_ascii_case(label))
        {
            Some(slot) => slot.1 = n.layout.clone(),
            None => out.custom.push((label.to_string(), n.layout.clone())),
        }
    }
    if let Current::Custom(l) = &out.current
        && !out.custom.iter().any(|(x, _)| x == l)
    {
        out.current = Current::Own;
    }
    out.sort();
    out
}

/// Hosts paused one by one after a save / import.
pub fn merge_paused(current: &[String], incoming: &[String], mode: ImportMode) -> Vec<String> {
    let mut set: BTreeSet<String> = match mode {
        ImportMode::Replace => BTreeSet::new(),
        ImportMode::Merge => current.iter().cloned().collect(),
    };
    set.extend(incoming.iter().cloned());
    set.into_iter().collect()
}

/// What a save / import changes in one area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AreaChange {
    pub area: &'static str,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

impl AreaChange {
    pub fn any(&self) -> bool {
        self.added + self.changed + self.removed > 0
    }
}

/// Count what `incoming` adds, changes and (`Replace`) removes per area,
/// keyed like the databases key them.
fn keyed<K: Ord, V: PartialEq>(
    area: &'static str,
    cur: &BTreeMap<K, V>,
    new: &BTreeMap<K, V>,
    mode: ImportMode,
) -> AreaChange {
    let mut a = AreaChange {
        area,
        ..Default::default()
    };
    for (k, v) in new {
        match cur.get(k) {
            None => a.added += 1,
            Some(old) if old != v => a.changed += 1,
            Some(_) => {}
        }
    }
    if mode == ImportMode::Replace {
        a.removed = cur.keys().filter(|k| !new.contains_key(*k)).count();
    }
    a
}

fn one(area: &'static str, differs: bool) -> AreaChange {
    AreaChange {
        area,
        changed: usize::from(differs),
        ..Default::default()
    }
}

/// Every area a save / import touches and what it does there.
pub fn preview(cur: &TelepadConfig, new: &TelepadConfig, mode: ImportMode) -> Vec<AreaChange> {
    let hosts = |c: &TelepadConfig| -> BTreeMap<String, HostEntry> {
        c.inventory
            .hosts
            .iter()
            .map(|h| {
                let mut h = h.clone();
                h.id = None;
                (h.alias.to_string(), h)
            })
            .collect()
    };
    let sets = |c: &TelepadConfig, k: SetKind| -> BTreeMap<String, String> {
        c.inventory
            .sets
            .get(&k)
            .map(|v| {
                v.iter()
                    .map(|s| (s.name.to_lowercase(), s.description.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let portainers = |c: &TelepadConfig| -> BTreeMap<String, String> {
        c.inventory
            .portainers
            .iter()
            .map(|p| (p.name.to_lowercase(), format!("{p:?}")))
            .collect()
    };
    let rdp = |c: &TelepadConfig| -> BTreeMap<String, String> {
        c.inventory
            .rdp
            .iter()
            .map(|(a, r)| (a.clone(), format!("{r:?}")))
            .collect()
    };
    let conns = |c: &TelepadConfig| -> BTreeMap<String, DbConnection> {
        c.db_connections
            .iter()
            .map(|d| (d.key.clone(), d.clone()))
            .collect()
    };
    let wss = |c: &TelepadConfig| -> BTreeMap<String, String> {
        let mut m: BTreeMap<String, String> = c
            .workspaces
            .custom
            .iter()
            .map(|n| (n.label.to_lowercase(), n.layout.clone()))
            .collect();
        m.insert(crate::prefs::OWN_LABEL.into(), c.workspaces.own.clone());
        m
    };
    let paused = |c: &TelepadConfig| -> BTreeMap<String, ()> {
        c.strategy
            .paused_hosts
            .iter()
            .map(|a| (a.clone(), ()))
            .collect()
    };
    let mut settings_new = new.settings.clone();
    if mode == ImportMode::Merge {
        for (k, v) in &cur.settings {
            settings_new.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    let global_differs = match mode {
        ImportMode::Merge => {
            !new.inventory.global.is_empty() && new.inventory.global != cur.inventory.global
        }
        ImportMode::Replace => new.inventory.global != cur.inventory.global,
    };
    let identity_differs = match mode {
        ImportMode::Merge => {
            !new.identity_file.is_empty() && new.identity_file != cur.identity_file
        }
        ImportMode::Replace => new.identity_file != cur.identity_file,
    };
    vec![
        keyed("Hosts", &hosts(cur), &hosts(new), mode),
        one("Global OpenSSH options", global_differs),
        keyed(
            "Groups",
            &sets(cur, SetKind::Group),
            &sets(new, SetKind::Group),
            mode,
        ),
        keyed(
            "Clusters",
            &sets(cur, SetKind::Cluster),
            &sets(new, SetKind::Cluster),
            mode,
        ),
        keyed("Remote Desktop settings", &rdp(cur), &rdp(new), mode),
        keyed("Portainers", &portainers(cur), &portainers(new), mode),
        keyed("Settings", &cur.settings, &settings_new, mode),
        keyed("Database connections", &conns(cur), &conns(new), mode),
        keyed("Workspaces", &wss(cur), &wss(new), mode),
        one(
            "Update Strategy",
            cur.strategy.strategy() != new.strategy.strategy(),
        ),
        keyed("Paused hosts", &paused(cur), &paused(new), mode),
        one("Fallback key (.env)", identity_differs),
        keyed("IOCs", &iocs(cur), &iocs(new), mode),
    ]
}

/// IOCs keyed by kind and value (#238).
pub fn iocs(c: &TelepadConfig) -> BTreeMap<String, String> {
    c.iocs
        .iter()
        .map(|i| {
            (
                format!("{}|{}", i.kind.as_str(), i.value),
                format!("{}|{:?}", i.note, i.expires),
            )
        })
        .collect()
}

// ---------------------------------------------------------------- files

/// One file the Config page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFile {
    pub name: String,
    pub path: PathBuf,
    /// What it holds.
    pub role: &'static str,
    pub exists: bool,
    pub size: u64,
    /// Unix seconds.
    pub modified: Option<i64>,
    /// `PRAGMA user_version` of a SQLite file.
    pub schema: Option<i32>,
    /// Generated or a cache: never edited.
    pub read_only: bool,
}

// ---------------------------------------------------------------- zip

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub format: String,
    /// Telepad version that wrote the zip.
    pub telepad: String,
    pub config_version: u32,
    /// `PRAGMA user_version` of each database file at export time.
    pub schemas: BTreeMap<String, i32>,
    /// Unix seconds.
    pub created_at: i64,
    pub contents: Vec<String>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            format: ZIP_FORMAT.into(),
            telepad: crate::update::CURRENT_VERSION.into(),
            config_version: VERSION,
            schemas: BTreeMap::new(),
            created_at: 0,
            contents: Vec::new(),
        }
    }
}

/// A zip's contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    pub manifest: Manifest,
    pub config: TelepadConfig,
    pub history: Vec<Entry>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::HostSet;

    fn host(alias: &str, ip: &str) -> HostEntry {
        HostEntry {
            alias: alias.parse().unwrap(),
            hostname: ip.into(),
            user: "admin".into(),
            port: 22,
            ..Default::default()
        }
    }

    fn sample() -> TelepadConfig {
        let mut c = TelepadConfig {
            iocs: vec![crate::security::ioc::Ioc {
                kind: crate::security::ioc::IocKind::Ip,
                value: "198.51.100.7".into(),
                note: "C2 of the lab".into(),
                source: "added by hand".into(),
                added: 1_700_000_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        c.inventory.hosts = vec![host("web-01", "192.0.2.10"), host("db-01", "192.0.2.20")];
        c.inventory.sets.insert(
            SetKind::Group,
            vec![HostSet {
                name: "Shop".into(),
                description: "front end".into(),
            }],
        );
        c.inventory.sets.insert(SetKind::Cluster, Vec::new());
        c.inventory.portainers = vec![crate::portainer::Portainer {
            name: "Lab".into(),
            alias: "web-01".into(),
            port: 9443,
            https: true,
            fingerprint: String::new(),
        }];
        c.settings.insert("ui_theme".into(), "dark".into());
        c.settings
            .insert("files_paths:web-01".into(), "C:\\Temp\n/srv".into());
        c.db_connections = vec![DbConnection {
            key: "web-01/container/shop-db".into(),
            user: "shop".into(),
            database: "shop".into(),
            save_password: true,
            read_only: true,
        }];
        c.workspaces = Workspaces {
            own: "overview".into(),
            custom: vec![NamedLayout {
                label: "Night shift".into(),
                layout: "keys".into(),
            }],
            current: "Night shift".into(),
        };
        c.strategy.live_secs = 120;
        c.strategy.paused_hosts = vec!["db-01".into()];
        c.identity_file = "~/.ssh/id_lab".into();
        c
    }

    #[test]
    fn merge_keeps_what_the_file_does_not_name_replace_does_not() {
        let cur = sample();
        let mut new = TelepadConfig::default();
        new.inventory.hosts = vec![host("web-01", "192.0.2.99"), host("app-01", "198.51.100.5")];
        new.settings.insert("ui_theme".into(), "light".into());

        let m = preview(&cur, &new, ImportMode::Merge);
        let get = |v: &[AreaChange], a: &str| v.iter().find(|x| x.area == a).cloned().unwrap();
        let h = get(&m, "Hosts");
        assert_eq!((h.added, h.changed, h.removed), (1, 1, 0));
        let s = get(&m, "Settings");
        assert_eq!((s.added, s.changed, s.removed), (0, 1, 0));
        assert!(
            !get(&m, "Fallback key (.env)").any(),
            "empty key leaves .env alone"
        );

        let r = preview(&cur, &new, ImportMode::Replace);
        let h = get(&r, "Hosts");
        assert_eq!((h.added, h.changed, h.removed), (1, 1, 1));
        assert_eq!(get(&r, "Portainers").removed, 1);
        assert_eq!(get(&r, "Database connections").removed, 1);
        assert!(get(&r, "Fallback key (.env)").any());

        let mut own = WorkspacePrefs {
            own: "mine".into(),
            custom: vec![("Day".into(), "a".into())],
            current: Current::Custom("Day".into()),
        };
        let w = Workspaces {
            own: String::new(),
            custom: vec![NamedLayout {
                label: "night".into(),
                layout: "b".into(),
            }],
            current: "<own>".into(),
        };
        let merged = merge_workspaces(&own, &w, ImportMode::Merge);
        assert_eq!(merged.own, "mine");
        assert_eq!(merged.custom.len(), 2);
        assert_eq!(merged.current, Current::Custom("Day".into()));
        own = merge_workspaces(&own, &w, ImportMode::Replace);
        assert_eq!(own.custom, [("night".to_string(), "b".to_string())]);
        assert_eq!(own.current, Current::Own);
        assert_eq!(
            merge_paused(&["a".into()], &["b".into()], ImportMode::Merge),
            ["a", "b"]
        );
        assert_eq!(
            merge_paused(&["a".into()], &["b".into()], ImportMode::Replace),
            ["b"]
        );
    }
}
