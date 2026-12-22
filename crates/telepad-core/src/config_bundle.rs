//! Config page (#226): the files Telepad keeps its configuration in, all of
//! that configuration as one JSON document ([`TelepadConfig`]), and a zip to
//! move it to another computer.
//!
//! Storage stays SQLite (`telepad.db`, `preference.db`, `update.db`,
//! `history.db`); JSON is only the editable / exported form. Passwords and
//! tokens live in the OS password store and private keys in their files:
//! neither is ever part of a [`TelepadConfig`] or a zip.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{HostEntry, Inventory, SetKind};
use crate::files::places;
use crate::history::Entry;
use crate::prefs::{Current, WorkspacePrefs};
use crate::store::{ImportMode, Store};
use crate::strategy::{Every, Strategy};

/// `format` of a [`TelepadConfig`] document.
pub const FORMAT: &str = "telepad/config";
/// Version of the JSON document; a newer one is refused.
pub const VERSION: u32 = 1;
/// `format` of a zip's `manifest.json`.
pub const ZIP_FORMAT: &str = "telepad/config-zip";
pub const MANIFEST: &str = "manifest.json";
pub const CONFIG: &str = "config.json";
pub const HISTORY: &str = "history.json";
/// The one `.env` value Telepad reads (fallback key for hosts without
/// IdentityFile).
pub const ENV_KEY: &str = "SSH_IDENTITY_FILE";
/// A zip entry larger than this is refused (64 MiB).
const ENTRY_MAX: u64 = 64 << 20;
/// At most this many history entries go into an export.
pub const HISTORY_MAX: usize = 50_000;

/// Where this Telepad's files are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paths {
    pub db: PathBuf,
    pub prefs: PathBuf,
    pub history: PathBuf,
    pub update: PathBuf,
    /// Generated from `telepad.db` (`telepad.ssh_config`).
    pub ssh_config: PathBuf,
    /// The OpenSSH config the first run imported from, if one is found.
    pub config: Option<PathBuf>,
}

impl Paths {
    /// The files of the workspace whose `telepad.db` is `db`, with the same
    /// `--prefs` / `--history` / `--update-db` overrides the app takes.
    pub fn for_db(
        db: &Path,
        ssh_config: &Path,
        cli_config: Option<&str>,
        cli_prefs: Option<&str>,
        cli_history: Option<&str>,
        cli_update: Option<&str>,
    ) -> Self {
        Self {
            db: db.to_path_buf(),
            prefs: crate::prefs::prefs_path(db, cli_prefs),
            history: crate::history::history_path(db, cli_history),
            update: crate::strategy::strategy_path(db, cli_update),
            ssh_config: ssh_config.to_path_buf(),
            config: crate::resolve_config(cli_config),
        }
    }

    /// `.env` next to the generated ssh config (where the collector reads it).
    pub fn env(&self) -> PathBuf {
        self.ssh_config
            .parent()
            .unwrap_or(Path::new("."))
            .join(".env")
    }
}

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

/// Read the configuration: `telepad.db` from `store`, the workspaces and the
/// strategy as the caller holds them (the app's model is newer than the file
/// while its writer threads catch up), `.env` from `paths`.
pub fn collect(
    store: &Store,
    paths: &Paths,
    workspaces: &WorkspacePrefs,
    strategy: &Strategy,
    paused_hosts: &[String],
) -> Result<TelepadConfig, String> {
    let s = |e: crate::store::StoreError| e.to_string();
    let mut paused: Vec<String> = paused_hosts.to_vec();
    paused.sort();
    Ok(TelepadConfig {
        inventory: store.inventory().map_err(s)?,
        settings: store.settings_all().map_err(s)?,
        db_connections: store
            .db_profiles()
            .map_err(s)?
            .iter()
            .map(DbConnection::from)
            .collect(),
        workspaces: workspaces.into(),
        strategy: StrategyConf::of(strategy, &paused),
        identity_file: env_value(&paths.env()).unwrap_or_default(),
        iocs: store
            .security()
            .map_err(s)?
            .iocs
            .into_iter()
            .map(|mut i| {
                i.id = 0;
                i
            })
            .collect(),
        ..Default::default()
    })
}

pub fn to_json(c: &TelepadConfig) -> String {
    serde_json::to_string_pretty(c).unwrap_or_default()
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

/// Parse and check a document; nothing may be written unless this is `Ok`.
pub fn parse(text: &str) -> Result<TelepadConfig, Vec<Problem>> {
    let c: TelepadConfig = serde_json::from_str(text).map_err(|e| {
        vec![Problem {
            line: Some(e.line()),
            text: e.to_string(),
        }]
    })?;
    let problems = validate(&c);
    if problems.is_empty() {
        Ok(c)
    } else {
        Err(problems
            .into_iter()
            .map(|text| Problem { line: None, text })
            .collect())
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
                (h.alias.clone(), h)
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
fn iocs(c: &TelepadConfig) -> BTreeMap<String, String> {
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

/// Write `telepad.db`'s part (one transaction for the inventory, one for
/// settings and connections) and `.env`'s key. Workspaces and the strategy
/// are written by the caller through its own writers (see
/// [`merge_workspaces`], [`merge_paused`]).
pub fn apply_store(
    store: &mut Store,
    paths: &Paths,
    c: &TelepadConfig,
    mode: ImportMode,
) -> Result<(), String> {
    let problems = validate(c);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    store
        .import(&c.inventory, mode)
        .map_err(|e| e.to_string())?;
    let conns: Vec<_> = c.db_connections.iter().map(DbConnection::profile).collect();
    store
        .apply_config_tables(&c.settings, &conns, mode == ImportMode::Replace)
        .map_err(|e| e.to_string())?;
    if mode == ImportMode::Replace {
        let ids: Vec<i64> = store
            .security()
            .map_err(|e| e.to_string())?
            .iocs
            .iter()
            .map(|i| i.id)
            .collect();
        store.delete_iocs(&ids).map_err(|e| e.to_string())?;
    }
    store.save_iocs(&c.iocs).map_err(|e| e.to_string())?;
    let set = match mode {
        ImportMode::Merge => (!c.identity_file.is_empty()).then_some(c.identity_file.as_str()),
        ImportMode::Replace => Some(c.identity_file.as_str()),
    };
    if let Some(v) = set
        && env_value(&paths.env()).unwrap_or_default() != v
    {
        set_env_value(&paths.env(), v)?;
    }
    Ok(())
}

/// Favorites and visited folders in the settings, by computer (#249).
pub fn places(c: &TelepadConfig) -> Vec<(String, places::Places)> {
    c.settings
        .iter()
        .filter_map(|(k, v)| {
            let alias = k.strip_prefix(places::KEY)?;
            Some((alias.to_string(), places::Places::from_setting(v)))
        })
        .collect()
}

/// What must be done by hand after an import on another computer.
pub fn after_import_notes(c: &TelepadConfig) -> Vec<String> {
    let mut notes = Vec::new();
    for d in &c.db_connections {
        if d.save_password {
            notes.push(format!(
                "Database {}: type its password again (passwords are never exported)",
                d.key
            ));
        }
    }
    for p in &c.inventory.portainers {
        notes.push(format!(
            "Portainer {}: paste its API token again (tokens are never exported)",
            p.name
        ));
    }
    let mut missing = BTreeSet::new();
    for h in &c.inventory.hosts {
        if let Some(f) = &h.identity_file
            && !f.trim().is_empty()
            && !crate::expand_home(f).is_file()
        {
            missing.insert(f.clone());
        }
    }
    if !c.identity_file.is_empty() && !crate::expand_home(&c.identity_file).is_file() {
        missing.insert(c.identity_file.clone());
    }
    for f in missing {
        notes.push(format!("Key file {f} is not on this computer"));
    }
    if !c.identity_file.is_empty() {
        notes.push("The fallback key (.env) is used after Telepad restarts".into());
    }
    notes
}

// ---------------------------------------------------------------- .env

/// `SSH_IDENTITY_FILE` from a `.env` file.
pub fn env_value(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    crate::dotenv_value(dir, ENV_KEY)
}

/// Set (or with `""` remove) `SSH_IDENTITY_FILE` in `.env`, keeping every
/// other line; written via a temporary file.
pub fn set_env_value(path: &Path, value: &str) -> Result<(), String> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let line = format!("{ENV_KEY}={value}");
    let mut done = value.is_empty();
    let mut out: Vec<String> = Vec::new();
    for l in old.lines() {
        let is_key = l
            .trim()
            .split_once('=')
            .is_some_and(|(k, _)| k.trim() == ENV_KEY);
        if !is_key {
            out.push(l.to_string());
        } else if !done {
            out.push(line.clone());
            done = true;
        }
    }
    if !done {
        out.push(line);
    }
    if old.is_empty() && value.is_empty() {
        return Ok(());
    }
    let mut text = out.join("\n");
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = part_path(path);
    let e = |x: std::io::Error| format!("{}: {x}", path.display());
    std::fs::write(&part, bytes).map_err(e)?;
    let _ = crate::platform::restrict_to_owner(&part);
    std::fs::rename(&part, path).map_err(|x| {
        let _ = std::fs::remove_file(&part);
        e(x)
    })
}

fn part_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".telepad-part");
    PathBuf::from(s)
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

/// Every file Telepad reads its configuration from.
pub fn files(p: &Paths) -> Vec<ConfigFile> {
    let mut v = vec![
        file(
            &p.db,
            "Hosts, groups, clusters, Remote Desktop settings, Portainers, database connections, settings",
            false,
            true,
        ),
        file(&p.prefs, "Named workspaces", false, true),
        file(
            &p.update,
            "Update Strategy, paused hosts, last known facts (cache)",
            false,
            true,
        ),
        file(
            &p.history,
            "Log of transfers, file operations, SQL and Portainer actions",
            true,
            true,
        ),
        file(
            &p.ssh_config,
            "Generated from telepad.db for ssh -F (never edit)",
            true,
            false,
        ),
        file(
            &p.env(),
            "SSH_IDENTITY_FILE: fallback key path",
            false,
            false,
        ),
    ];
    if let Some(c) = &p.config {
        v.push(file(
            c,
            "OpenSSH config the first run imported (read while telepad.db is empty)",
            true,
            false,
        ));
    }
    v
}

fn file(path: &Path, role: &'static str, read_only: bool, sqlite: bool) -> ConfigFile {
    let meta = std::fs::metadata(path).ok();
    ConfigFile {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_path_buf(),
        role,
        exists: meta.as_ref().is_some_and(|m| m.is_file()),
        size: meta.as_ref().map_or(0, |m| m.len()),
        modified: meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64),
        schema: if sqlite { schema_of(path) } else { None },
        read_only,
    }
}

fn schema_of(path: &Path) -> Option<i32> {
    if !path.is_file() {
        return None;
    }
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = rusqlite::Connection::open_with_flags(path, flags).ok()?;
    c.query_row("PRAGMA user_version", [], |r| r.get(0)).ok()
}

// ---------------------------------------------------------------- backup

/// `20261130-0815`-style stamp of Unix seconds (UTC).
pub fn stamp(now: i64) -> String {
    crate::history::format_utc(now)
        .replace('-', "")
        .replace(' ', "-")
        .replace(':', "")
}

/// Copy each SQLite file that a save / import may change to
/// `<file>.telepad-<stamp>.bak` (consistent copy via `VACUUM INTO`,
/// owner-only), before anything is written.
pub fn backup(p: &Paths, with_history: bool, now: i64) -> Result<Vec<PathBuf>, String> {
    let mut list = vec![&p.db, &p.prefs, &p.update];
    if with_history {
        list.push(&p.history);
    }
    let mut out = Vec::new();
    for src in list {
        if !src.is_file() {
            continue;
        }
        let mut name = src.as_os_str().to_owned();
        name.push(format!(".telepad-{}.bak", stamp(now)));
        let dst = PathBuf::from(name);
        let flags =
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let e = |x: rusqlite::Error| format!("backup of {}: {x}", src.display());
        let c = rusqlite::Connection::open_with_flags(src, flags).map_err(e)?;
        let _ = std::fs::remove_file(&dst);
        c.execute("VACUUM INTO ?1", [dst.to_string_lossy()])
            .map_err(e)?;
        let _ = crate::platform::restrict_to_owner(&dst);
        out.push(dst);
    }
    Ok(out)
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

/// `telepad-config-<date>.zip`.
pub fn zip_name(now: i64) -> String {
    format!(
        "telepad-config-{}.zip",
        crate::history::format_utc(now)
            .get(..10)
            .unwrap_or("export")
    )
}

/// Write `config.json` (+ `history.json` when `history` is `Some`) with a
/// `manifest.json` to `path`, via `<path>.telepad-part`.
pub fn export_zip(
    path: &Path,
    p: &Paths,
    c: &TelepadConfig,
    history: Option<&[Entry]>,
    now: i64,
) -> Result<(), String> {
    let mut contents = vec![CONFIG.to_string()];
    if history.is_some() {
        contents.push(HISTORY.to_string());
    }
    let manifest = Manifest {
        schemas: [&p.db, &p.prefs, &p.update, &p.history]
            .into_iter()
            .filter_map(|f| {
                let n = f.file_name()?.to_string_lossy().into_owned();
                Some((n, schema_of(f)?))
            })
            .collect(),
        created_at: now,
        contents,
        ..Default::default()
    };
    let part = part_path(path);
    let e = |x: &dyn std::fmt::Display| format!("{}: {x}", path.display());
    let file = std::fs::File::create(&part).map_err(|x| e(&x))?;
    let mut z = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o600);
    let mut put = |name: &str, text: String| -> Result<(), String> {
        z.start_file(name, opts).map_err(|x| e(&x))?;
        z.write_all(text.as_bytes()).map_err(|x| e(&x))
    };
    put(
        MANIFEST,
        serde_json::to_string_pretty(&manifest).map_err(|x| e(&x))?,
    )?;
    put(CONFIG, to_json(c))?;
    if let Some(h) = history {
        put(HISTORY, serde_json::to_string_pretty(h).map_err(|x| e(&x))?)?;
    }
    z.finish().map_err(|x| e(&x))?;
    let _ = crate::platform::restrict_to_owner(&part);
    std::fs::rename(&part, path).map_err(|x| {
        let _ = std::fs::remove_file(&part);
        e(&x)
    })
}

/// Export from files alone (`telepad-check --export-config`): workspaces
/// and strategy read from their databases.
pub fn export_headless(
    store: &Store,
    p: &Paths,
    out: &Path,
    with_history: bool,
    now: i64,
) -> Result<TelepadConfig, String> {
    let s = |e: crate::store::StoreError| e.to_string();
    let wss = crate::prefs::Prefs::open(&p.prefs)
        .and_then(|x| x.load())
        .map_err(s)?;
    let loaded = crate::strategy::UpdateDb::open(&p.update)
        .and_then(|u| u.load(now))
        .map_err(s)?;
    let c = collect(store, p, &wss, &loaded.strategy, &loaded.paused_hosts)?;
    let history = if with_history {
        Some(
            crate::history::History::open(&p.history, now)
                .and_then(|h| h.all(HISTORY_MAX))
                .map_err(s)?,
        )
    } else {
        None
    };
    export_zip(out, p, &c, history.as_deref(), now)?;
    Ok(c)
}

/// Read a zip written by [`export_zip`]; refuses other zips, a newer
/// document version and entries over 64 MiB.
pub fn read_zip(path: &Path) -> Result<Bundle, String> {
    let e = |x: &dyn std::fmt::Display| format!("{}: {x}", path.display());
    let file = std::fs::File::open(path).map_err(|x| e(&x))?;
    let mut z = zip::ZipArchive::new(file).map_err(|x| e(&x))?;
    let mut read = |name: &str| -> Result<Option<String>, String> {
        let mut f = match z.by_name(name) {
            Ok(f) => f,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(x) => return Err(e(&x)),
        };
        if f.size() > ENTRY_MAX {
            return Err(e(&format!("{name} is larger than 64 MiB")));
        }
        let mut s = String::new();
        f.by_ref()
            .take(ENTRY_MAX)
            .read_to_string(&mut s)
            .map_err(|x| e(&x))?;
        Ok(Some(s))
    };
    let manifest: Manifest = match read(MANIFEST)? {
        Some(t) => serde_json::from_str(&t).map_err(|x| e(&format!("{MANIFEST}: {x}")))?,
        None => return Err(e(&"not a Telepad config zip (no manifest.json)")),
    };
    if manifest.format != ZIP_FORMAT {
        return Err(e(&format!(
            "not a Telepad config zip (format \"{}\")",
            manifest.format
        )));
    }
    if manifest.config_version > VERSION {
        return Err(e(&format!(
            "written by Telepad {} (config version {}); this Telepad reads up to {VERSION}: update Telepad first",
            manifest.telepad, manifest.config_version
        )));
    }
    let text = read(CONFIG)?.ok_or_else(|| e(&"no config.json"))?;
    let config = parse(&text).map_err(|ps| {
        e(&format!(
            "{CONFIG}: {}",
            ps.iter()
                .map(Problem::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        ))
    })?;
    let history = match read(HISTORY)? {
        Some(t) => serde_json::from_str(&t).map_err(|x| e(&format!("{HISTORY}: {x}")))?,
        None => Vec::new(),
    };
    Ok(Bundle {
        manifest,
        config,
        history,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::HostSet;

    fn host(alias: &str, ip: &str) -> HostEntry {
        HostEntry {
            alias: alias.into(),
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

    fn paths(dir: &Path) -> Paths {
        Paths {
            db: dir.join("telepad.db"),
            prefs: dir.join("preference.db"),
            history: dir.join("history.db"),
            update: dir.join("update.db"),
            ssh_config: dir.join("telepad.ssh_config"),
            config: None,
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn json_round_trip_and_validation() {
        let c = sample();
        assert_eq!(validate(&c), Vec::<String>::new());
        let back = parse(&to_json(&c)).unwrap();
        assert_eq!(back, c);

        let err = parse("{\n  \"format\": \"telepad/config\",\n  \"version\": 1,\n  oops\n}")
            .unwrap_err();
        assert_eq!(err[0].line, Some(4), "{err:?}");

        let mut bad = sample();
        bad.version = VERSION + 1;
        bad.inventory.hosts.push(host("web-01", "192.0.2.11"));
        bad.inventory.portainers[0].alias = "nowhere".into();
        bad.strategy.live_secs = 1;
        bad.workspaces.current = "Missing".into();
        bad.settings.insert("ui_theme".into(), "pink".into());
        let p = validate(&bad);
        for want in [
            "newer Telepad",
            "appears twice",
            "no host nowhere",
            "Update Strategy",
            "current workspace",
            "ui_theme",
        ] {
            assert!(p.iter().any(|x| x.contains(want)), "{want}: {p:?}");
        }
    }

    #[test]
    fn zip_round_trip_into_empty_databases_gives_the_same_config() {
        let dir = tmp("round");
        let p = paths(&dir);
        let c = sample();
        let mut history = vec![Entry {
            at: Some(1_700_000_000),
            kind: crate::history::Kind::Sql,
            host: "db-01".into(),
            title: "UPDATE shop".into(),
            outcome: crate::history::Outcome::RolledBack,
            ..Default::default()
        }];
        history[0].target = "db-01/container/shop-db".into();
        let zip_path = dir.join(zip_name(1_764_489_600));
        assert!(
            zip_path.ends_with("telepad-config-2025-11-30.zip"),
            "{zip_path:?}"
        );
        export_zip(&zip_path, &p, &c, Some(&history), 1_764_489_600).unwrap();
        assert!(!part_path(&zip_path).exists());

        let b = read_zip(&zip_path).unwrap();
        assert_eq!(b.manifest.format, ZIP_FORMAT);
        assert_eq!(b.manifest.contents, [CONFIG, HISTORY]);
        assert_eq!(b.config, c);
        assert_eq!(b.history, history);

        // Into a fresh telepad.db (another computer).
        let other = tmp("round-other");
        let q = paths(&other);
        let mut store = Store::open(&q.db).unwrap();
        apply_store(&mut store, &q, &b.config, ImportMode::Replace).unwrap();
        let wss = merge_workspaces(
            &WorkspacePrefs::default(),
            &b.config.workspaces,
            ImportMode::Replace,
        );
        let paused = merge_paused(&[], &b.config.strategy.paused_hosts, ImportMode::Replace);
        let mut again = collect(&store, &q, &wss, &b.config.strategy.strategy(), &paused).unwrap();
        // Ids are the new database's own.
        for h in &mut again.inventory.hosts {
            h.id = None;
        }
        assert_eq!(again, c);
        assert_eq!(env_value(&q.env()).as_deref(), Some("~/.ssh/id_lab"));
        let mut elsewhere = b.config.clone();
        elsewhere.inventory.hosts[0].identity_file = Some("~/.ssh/no-such-key-226".into());
        let notes = after_import_notes(&elsewhere);
        assert!(notes.iter().any(|n| n.contains("no-such-key-226")));
        assert!(
            notes
                .iter()
                .any(|n| n.contains("Database web-01/container/shop-db"))
        );
        assert!(notes.iter().any(|n| n.contains("Portainer Lab")));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn a_zip_never_holds_secrets() {
        let dir = tmp("secrets");
        let p = paths(&dir);
        let zip_path = dir.join("x.zip");
        export_zip(&zip_path, &p, &sample(), None, 0).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        let names: Vec<String> = z
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.to_string()))
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        let mut all = String::new();
        for n in names {
            z.by_name(&n).unwrap().read_to_string(&mut all).unwrap();
        }
        for word in ["\"password\"", "\"token\"", "PRIVATE KEY", "secret"] {
            assert!(!all.contains(word), "{word} in the zip");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_zips_and_newer_versions_are_refused() {
        let dir = tmp("refuse");
        let path = dir.join("other.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"hi").unwrap();
        z.finish().unwrap();
        assert!(read_zip(&path).unwrap_err().contains("no manifest.json"));

        let newer = dir.join("newer.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&newer).unwrap());
        let m = Manifest {
            config_version: VERSION + 1,
            telepad: "9.9.9".into(),
            ..Default::default()
        };
        z.start_file(MANIFEST, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(serde_json::to_string(&m).unwrap().as_bytes())
            .unwrap();
        z.finish().unwrap();
        let e = read_zip(&newer).unwrap_err();
        assert!(e.contains("update Telepad first"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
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

    #[test]
    fn env_keeps_other_lines_and_backup_copies_the_databases() {
        let dir = tmp("env");
        let p = paths(&dir);
        std::fs::write(p.env(), "OTHER=1\nSSH_IDENTITY_FILE=~/.ssh/old\n# note\n").unwrap();
        set_env_value(&p.env(), "~/.ssh/new").unwrap();
        assert_eq!(
            std::fs::read_to_string(p.env()).unwrap(),
            "OTHER=1\nSSH_IDENTITY_FILE=~/.ssh/new\n# note\n"
        );
        set_env_value(&p.env(), "").unwrap();
        assert_eq!(
            std::fs::read_to_string(p.env()).unwrap(),
            "OTHER=1\n# note\n"
        );

        let store = Store::open(&p.db).unwrap();
        drop(store);
        let b = backup(&p, false, 1_764_489_600).unwrap();
        assert_eq!(b.len(), 1);
        assert!(
            b[0].to_string_lossy()
                .ends_with("telepad.db.telepad-20251130-080000.bak"),
            "{b:?}"
        );
        assert!(Store::open(&b[0]).is_ok());
        let listed = files(&p);
        assert_eq!(listed[0].name, "telepad.db");
        assert!(listed[0].exists && listed[0].schema.is_some());
        assert!(listed[4].read_only, "generated ssh config");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
