//! Application state: [`Model`] (changed only by [`crate::update`]) and
//! [`Drafts`] (what views may edit directly: form text, filter, toggles).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use std::collections::{BTreeMap, BTreeSet};

use telepad_domain::authorized_keys::{KeyAction, KeyOutcome};
use telepad_domain::collector::Scope;
use telepad_domain::config::{Access, HostEntry, HostSet, Inventory, SetKind};
use telepad_domain::model::HostReport;
use telepad_domain::store::{self, ImportMode, ImportSummary, ThemePref, UiPrefs};
use telepad_domain::strategy::Strategy;
use telepad_domain::update::{Check, UpdateConfig};

/// How long a status-bar message stays visible.
pub const MESSAGE_TTL: Duration = Duration::from_secs(6);

#[derive(Debug, Default)]
pub struct State {
    pub model: Model,
    pub drafts: Drafts,
}

#[derive(Debug, Default)]
pub struct Model {
    pub db_path: Option<PathBuf>,
    /// The generated file ssh reads.
    pub ssh_config_path: Option<PathBuf>,
    pub hosts: Vec<HostState>,
    pub selected: Option<usize>,
    /// Which overview shows while no host is selected.
    pub overview: OverviewPage,
    pub last_refresh: Option<Instant>,
    /// Hosts queued or being collected right now (from the runtime).
    pub busy: usize,
    pub message: Option<(String, Instant)>,
    pub fatal: Option<String>,
    /// Set when `telepad.db` was written by an incompatible newer Telepad (#180).
    pub fatal_newer: Option<telepad_domain::store::NewerSchema>,
    /// Set when `telepad.db` is from a newer Telepad but opened compatibly (#180).
    pub newer_db: Option<i32>,
    /// Host id + alias waiting for delete confirmation.
    pub pending_delete: Option<(i64, String)>,
    /// A PDF export above [`crate::grid::PDF_ASK_ABOVE`] rows waiting for Yes (#153).
    pub table_ask: Option<(crate::grid::TableData, crate::grid::Format)>,
    /// Select this host id once the host list is reloaded (after a save).
    pub select_after_load: Option<i64>,
    pub import: Option<ImportDialog>,
    pub update: UpdateState,
    /// Last "Public keys…" run: one result per host as they come in.
    pub key_run: Option<KeyRun>,
    /// Open database windows.
    pub db: Vec<crate::db::DbSession>,
    /// Last database window id handed out.
    pub db_next: crate::db::DbId,
    /// Host Management window.
    pub host_sync: Option<crate::hostsync::HostSync>,
    /// File windows (#62), one per host.
    pub files: Vec<crate::files::FileSession>,
    pub files_next: crate::files::FmId,
    /// The shelf of the file windows (#251), shared by all of them.
    pub file_shelf: Vec<crate::files::ShelfItem>,
    /// Files copied or cut in a file window (#254), for all of them.
    pub file_clip: Option<crate::files::Clip>,
    /// Favorites and visited folders per computer whose files were opened
    /// (#249); the key is its alias.
    pub file_places: std::collections::BTreeMap<String, telepad_domain::files::places::Places>,
    /// Inner windows of the main window (#77).
    pub ws: crate::workspace::Workspace,
    /// Authorized keys page (#78): what each host's `authorized_keys` holds,
    /// by alias.
    pub auth_keys: std::collections::BTreeMap<String, AkHost>,
    /// The live layout and sidebar state last seen: a change goes to the
    /// current workspace (layout) or `telepad.db` (sidebar).
    pub ws_saved: (String, bool),
    /// Named workspaces (#94), as in `preference.db`.
    pub wss: telepad_domain::prefs::WorkspacePrefs,
    /// `preference.db` is open; when not, nothing is saved there.
    pub prefs_ok: bool,
    /// The workspaces changed since they were last written.
    pub prefs_dirty: bool,
    /// When they were last written (autosave at most once a second).
    pub prefs_written: Option<Instant>,
    /// `ui_workspace` from `telepad.db` as loaded; kept as it is (the
    /// layouts live in `preference.db` now).
    pub ws_legacy: String,
    /// Telepad may close now (#99: nothing to lose, or the user said Yes).
    pub quit: bool,
    /// Key pairs on this computer (#101, My keys tab).
    pub my_keys: crate::mykeys::MyKeys,
    /// Saved Remote Desktop settings by alias (#102).
    pub rdp: std::collections::BTreeMap<String, telepad_domain::rdp::RdpSettings>,
    /// What Telepad checks by itself and how often (#122, `update.db`).
    pub strategy: Strategy,
    /// `update.db` is open; when not, nothing is saved there.
    pub strategy_ok: bool,
    /// Since when automatic checks are paused (this session).
    pub paused_at: Option<Instant>,
    /// Last ping round, and whether one is running.
    pub last_ping: Option<Instant>,
    pub pinging: bool,
    /// Hosts paused one by one (#122), by alias, as in `update.db`.
    pub paused_hosts: BTreeSet<String>,
    /// Facts from `update.db` waiting for their host to be loaded, by alias.
    pub restored: std::collections::BTreeMap<String, telepad_domain::strategy::SavedFacts>,
    /// Log info pages (#126), one per host.
    pub logins: Vec<crate::logins::LoginSession>,
    pub logins_next: crate::logins::LogId,
    /// Key sshd accepted for Telepad's login, by alias (from the last Log
    /// info read): shown on the Authorized keys page.
    pub telepad_key: std::collections::BTreeMap<String, String>,
    /// My Computer (#129): this computer's report, read without SSH while
    /// its page is open.
    pub local: LocalHost,
    /// When My Computer's slow facts were last read (#211: Windows Update,
    /// installed programs; at the Update Strategy's slow interval).
    pub local_slow: Option<Instant>,
    /// What the user changes on this computer (#332).
    pub local_work: crate::local::LocalWork,
    /// Groups and clusters (#144, #145) with descriptions, in display order.
    pub sets: BTreeMap<SetKind, Vec<HostSet>>,
    /// They have been read (restored `group:` / `cluster:` pages wait for it).
    pub sets_loaded: bool,
    /// Open "Hosts - [name]" pages.
    pub set_pages: Vec<crate::sets::SetPage>,
    pub set_pages_next: crate::sets::SetPageId,
    /// Registered Portainers (#171) with their last read.
    pub portainers: Vec<crate::portainer::PtRow>,
    /// They have been read (restored `portainer:` pages wait for it).
    pub portainers_loaded: bool,
    /// Open "Portainer - [name]" pages.
    pub pt_pages: Vec<crate::portainer::PtPage>,
    /// Config page (#226).
    pub config: crate::config::ConfigPage,
    pub pt_pages_next: crate::portainer::PtPageId,
    /// Open stack editors (#173).
    pub pt_editors: Vec<crate::portainer::StackEditor>,
    pub pt_editors_next: crate::portainer::EditorId,
    /// A host page's Open stack waiting for the Portainers' reads (#176).
    pub pt_pending_open: Option<(String, String)>,
    /// Security page (#235-#240): settings, accepts, baselines, IOCs, findings.
    pub security: crate::security::SecModel,
}

/// A key added to / revoked from several hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRun {
    pub action: KeyAction,
    pub fingerprint: String,
    pub comment: String,
    /// Host alias and its result (None while it runs).
    pub results: Vec<(String, Option<KeyOutcome>)>,
}

impl KeyRun {
    pub fn finished(&self) -> usize {
        self.results.iter().filter(|(_, r)| r.is_some()).count()
    }

    pub fn running(&self) -> bool {
        self.finished() < self.results.len()
    }
}

/// Values views bind to widgets directly. Changing them never does I/O.
#[derive(Debug)]
pub struct Drafts {
    pub filter: String,
    pub ports_nginx_only: bool,
    pub editor: Option<Editor>,
    pub update_form: UpdateConfig,
    pub update_form_error: Option<String>,
    /// Overview order (header clicks); column widths are kept by the table itself.
    pub sort: crate::table::Sort,
    /// Host list: one line per host (default) or detailed rows. Saved in the database.
    pub compact_host_list: bool,
    /// Host list grouped into Down / Up / Not checked yet. Saved in the database.
    pub group_by_status: bool,
    /// Overview as cards instead of the table. Saved in the database.
    pub overview_cards: bool,
    /// System / Light / Dark. Saved in the database.
    pub theme: ThemePref,
    /// Editor colour scheme key (#183); empty = follow the app theme.
    pub editor_scheme: String,
    /// Editor keyboard shortcut profile key (#205); empty = VS Code.
    pub editor_keymap: String,
    /// "How it runs" window.
    pub run_info: Option<RunInfoView>,
    /// "Import from pasted text" window.
    pub paste: Option<PasteImport>,
    /// "Public keys…" window.
    pub keys: Option<KeysDraft>,
    /// Form fields of each database window.
    pub db: std::collections::BTreeMap<crate::db::DbId, crate::db::DbDraft>,
    /// Host Management window: filter, selection, edit form.
    pub host_sync: crate::hostsync::HostSyncDraft,
    /// File windows: path bars, filters, selection.
    pub files: std::collections::BTreeMap<crate::files::FmId, crate::files::FileDraft>,
    /// Open-windows picker in the top bar (#92).
    pub win_picker: PickerDraft,
    /// Workspace dropdown in the top bar (#94).
    pub ws_picker: PickerDraft,
    /// "Add workspace" dialog (#94).
    pub ws_add: Option<WsAddDraft>,
    /// Custom workspace waiting for the delete confirmation (#94).
    pub ws_delete: Option<String>,
    /// Size of the workspace area as last drawn (for Tile / Stack).
    pub ws_area: [f32; 2],
    /// The leave question (#99): what would be lost by leaving.
    pub ws_leave: Option<LeaveAsk>,
    /// Update Strategy page (#122): the form and why Save refused it.
    pub strategy: StrategyDraft,
    /// Log info pages (#126): sort, filters, page.
    pub logins: std::collections::BTreeMap<crate::logins::LogId, crate::logins::LoginDraft>,
    /// Groups / Clusters pages and their host pages (#144, #145).
    pub sets: crate::sets::SetsDraft,
    /// Portainers page form and delete question (#171).
    pub pt: crate::portainer::PtDraft,
    /// Config page tabs, form and JSON text (#226).
    pub config: crate::config::ConfigDraft,
    /// Sort, filter boxes and page of every table (#153), by table key.
    pub tables: std::collections::BTreeMap<String, crate::grid::TableState>,
    /// Security page form fields (#235-#240).
    pub security: crate::security::SecDraft,
}

/// The Update Strategy page's form (#122). `paused` is not part of it (the
/// top bar's Pause button changes it at once).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StrategyDraft {
    pub form: Strategy,
    pub error: Option<String>,
    /// Narrows the page's host list.
    pub host_filter: String,
}

impl StrategyDraft {
    /// The form differs from what is saved.
    pub fn changed(&self, saved: &Strategy) -> bool {
        Strategy {
            paused: saved.paused,
            ..self.form
        } != *saved
    }
}

/// Leaving the workspace would throw work away (#99): the list shown before
/// Yes / Back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveAsk {
    /// Workspace to go to; `None`: Telepad closes.
    pub to: Option<telepad_domain::prefs::Current>,
    /// Custom workspace deleted after leaving it.
    pub delete: Option<String>,
    /// (window, what is lost).
    pub items: Vec<(String, String)>,
    /// File transfers that keep running in the background.
    pub background: usize,
}

/// "Add workspace" dialog: the label being typed and why it was refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WsAddDraft {
    pub label: String,
    pub error: Option<String>,
}

/// A searchable dropdown (select2 style): the search text and the
/// highlighted row of the filtered list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PickerDraft {
    pub query: String,
    pub highlight: usize,
}

/// `text` matches `query` when it contains every word of it, ignoring case.
pub fn matches_query(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|w| text.contains(&w.to_lowercase()))
}

/// "Public keys…" window: the pasted key, the chosen hosts and the
/// confirmation being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeysDraft {
    /// Which view of the Authorized keys page is shown (#78).
    pub tab: KeysTab,
    /// By server: the host whose keys are shown.
    pub server: Option<String>,
    /// By public key: the key (fingerprint) whose servers are shown.
    pub open_key: Option<String>,
    /// Narrows the server and key lists (alias, comment, fingerprint, group).
    pub list_filter: String,
    /// Add into this group (#85): the `#` line that names it; empty = no group.
    pub group: String,
    pub text: String,
    /// Narrows the host list (alias, address, description, OS).
    pub filter: String,
    /// Host ids.
    pub selected: BTreeSet<i64>,
    /// Waiting for the user to type the action word.
    pub confirm: Option<KeyAction>,
    pub typed: String,
    /// My keys tab (#101): selection and its dialogs.
    pub mine: crate::mykeys::MyKeysDraft,
}

impl KeysDraft {
    /// Hosts the window lists (matching the filter), as indices into `m.hosts`.
    pub fn listed(&self, m: &Model) -> Vec<usize> {
        let f = self.filter.trim();
        (0..m.hosts.len())
            .filter(|&i| matches_filter(f, &m.hosts[i]))
            .collect()
    }

    /// Selected hosts that still exist and have SSH, in list order.
    pub fn chosen<'a>(&self, m: &'a Model) -> Vec<&'a HostEntry> {
        m.hosts
            .iter()
            .map(|h| &h.entry)
            .filter(|e| key_selectable(e) && e.id.is_some_and(|id| self.selected.contains(&id)))
            .collect()
    }
}

/// The views of the Authorized keys page (#78).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeysTab {
    /// One host's keys.
    #[default]
    ByServer,
    /// Every key and the hosts that have it.
    ByKey,
    /// Paste a key, pick hosts, confirm, see the results (#49).
    AddRevoke,
    /// The key pairs on this computer: generate, convert (#101).
    MyKeys,
    /// Keys of every account on every host (#237), read-only.
    AllAccounts,
}

/// One host's `authorized_keys` as last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AkHost {
    Loading,
    Ready(telepad_domain::authorized_keys::HostKeys),
    Failed(String),
}

/// One distinct key (by fingerprint) and the hosts whose `authorized_keys`
/// hold it, for the "By public key" view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHolders {
    pub fingerprint: String,
    /// The first line seen (type, data, comment) and whether Telepad can manage it.
    pub key: telepad_domain::authorized_keys::PublicKey,
    pub supported: bool,
    /// Comments seen for it on any host.
    pub comments: Vec<String>,
    /// Groups it is in on any host (#85); empty = no group anywhere.
    pub groups: Vec<String>,
    /// Aliases, in host order; `true` = Telepad logs in to that host with it.
    pub hosts: Vec<(String, bool)>,
}

/// Every key found on the loaded hosts, grouped by fingerprint, in the order
/// first seen (hosts in inventory order).
pub fn key_holders(m: &Model) -> Vec<KeyHolders> {
    let mut out: Vec<KeyHolders> = Vec::new();
    for h in &m.hosts {
        let Some(AkHost::Ready(hk)) = m.auth_keys.get(h.entry.alias.as_str()) else {
            continue;
        };
        for ak in &hk.keys {
            let fp = ak.key.fingerprint();
            let login = hk.login.contains(&fp);
            let i = match out.iter().position(|k| k.fingerprint == fp) {
                Some(i) => i,
                None => {
                    out.push(KeyHolders {
                        fingerprint: fp.clone(),
                        key: ak.key.clone(),
                        supported: ak.supported,
                        comments: Vec::new(),
                        groups: Vec::new(),
                        hosts: Vec::new(),
                    });
                    out.len() - 1
                }
            };
            let k = &mut out[i];
            if !ak.key.comment.is_empty() && !k.comments.contains(&ak.key.comment) {
                k.comments.push(ak.key.comment.clone());
            }
            if let Some(g) = &ak.group
                && !k.groups.contains(g)
            {
                k.groups.push(g.clone());
            }
            if !k.hosts.iter().any(|(a, _)| *a == h.entry.alias) {
                k.hosts.push((h.entry.alias.to_string(), login));
            }
        }
    }
    out
}

/// Every group name found on the loaded hosts, A–Z (#85).
pub fn key_groups(m: &Model) -> Vec<String> {
    let mut g: Vec<String> = m
        .auth_keys
        .values()
        .filter_map(|v| match v {
            AkHost::Ready(h) => Some(h.keys.iter().filter_map(|k| k.group.clone())),
            _ => None,
        })
        .flatten()
        .collect();
    g.sort_by_key(|s| s.to_lowercase());
    g.dedup();
    g
}

/// A host the key window can change: saved, with SSH (not RDP-only).
pub fn key_selectable(e: &HostEntry) -> bool {
    e.id.is_some() && e.access != Access::Rdp
}

/// Text the user pastes, and why parts of it could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasteImport {
    pub text: String,
    pub problems: Vec<String>,
}

/// The "How it runs" window: waiting for the host, or the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunInfoView {
    Loading { host: String, container: String },
    Ready(telepad_domain::docker_actions::RunInfo),
}

impl Default for Drafts {
    fn default() -> Self {
        Self {
            filter: String::new(),
            ports_nginx_only: false,
            editor: None,
            update_form: UpdateConfig::default(),
            update_form_error: None,
            sort: crate::table::Sort::default(),
            compact_host_list: true,
            group_by_status: false,
            overview_cards: false,
            theme: ThemePref::System,
            editor_scheme: String::new(),
            editor_keymap: String::new(),
            run_info: None,
            paste: None,
            keys: None,
            db: Default::default(),
            host_sync: Default::default(),
            files: Default::default(),
            win_picker: PickerDraft::default(),
            ws_picker: PickerDraft::default(),
            ws_add: None,
            ws_delete: None,
            ws_area: [1200.0, 700.0],
            ws_leave: None,
            strategy: StrategyDraft::default(),
            logins: Default::default(),
            sets: Default::default(),
            pt: Default::default(),
            config: Default::default(),
            tables: Default::default(),
            security: Default::default(),
        }
    }
}

/// The two overview pages under the host list's buttons.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum OverviewPage {
    /// Every host as a table or cards.
    #[default]
    Hosts,
    /// Every container of every host, grouped by stack.
    Docker,
}

#[derive(Debug, Clone)]
pub struct HostState {
    pub entry: HostEntry,
    pub report: Option<HostReport>,
    pub error: Option<telepad_domain::collector::ReadError>,
    pub loading: bool,
    pub updated: Option<Instant>,
    pub elapsed: Option<Duration>,
    /// Last successful read of hostname / OS / kernel / CPU model (daily).
    pub static_at: Option<Seen>,
    /// Last successful read of addresses, ports and updates (every 6 hours).
    pub slow_at: Option<Seen>,
    /// Facts from `update.db` (#122) while there is no report of this
    /// session yet: shown as last known, and kept by the first collection.
    pub known: Option<HostReport>,
    /// Last ping check (#122): `Some(None)` = no reply.
    pub ping: Option<Option<f32>>,
    pub ping_at: Option<Instant>,
    /// The host answered a ping check once (hosts that drop ICMP never are
    /// marked down by ping), and how many checks in a row it missed since.
    pub ping_replied: bool,
    pub ping_misses: u8,
    /// The last check got no ping reply but the SSH port was open (#125).
    pub port_open: bool,
    /// Last attempt found the host down (no ping reply and SSH port closed;
    /// behind a proxy: two SSH failures in a row): check it before SSH.
    pub no_ping: bool,
    /// SSH attempts in a row that failed (#125).
    pub ssh_fails: u8,
    /// Last time ssh was actually tried (not skipped by a failed ping).
    pub ssh_at: Option<Instant>,
    /// The overview flag of its security findings (#235), kept by
    /// `security::refresh`.
    pub security_flag: Option<crate::table::Flag>,
    /// The overview flag of its certificates (#233), kept by
    /// `security::refresh_certs`.
    pub cert_flag: Option<crate::table::Flag>,
}

/// The [`HostState`] of My Computer (#129): the only one that exists without
/// a host, its entry is [`HostEntry::local`].
#[derive(Debug, Clone)]
pub struct LocalHost(HostState);

impl Default for LocalHost {
    fn default() -> Self {
        Self(HostState::new(HostEntry::local()))
    }
}

impl std::ops::Deref for LocalHost {
    type Target = HostState;
    fn deref(&self) -> &HostState {
        &self.0
    }
}

impl std::ops::DerefMut for LocalHost {
    fn deref_mut(&mut self) -> &mut HostState {
        &mut self.0
    }
}

impl HostState {
    /// Nothing read yet.
    pub fn new(entry: HostEntry) -> Self {
        Self {
            entry,
            report: Default::default(),
            error: Default::default(),
            loading: Default::default(),
            updated: Default::default(),
            elapsed: Default::default(),
            static_at: Default::default(),
            slow_at: Default::default(),
            known: Default::default(),
            ping: Default::default(),
            ping_at: Default::default(),
            ping_replied: Default::default(),
            ping_misses: Default::default(),
            port_open: Default::default(),
            no_ping: Default::default(),
            ssh_fails: Default::default(),
            ssh_at: Default::default(),
            security_flag: Default::default(),
            cert_flag: Default::default(),
        }
    }

    /// What the next automatic collection needs from this host: the tiers
    /// that are on and due.
    pub fn scope_at(&self, now: Instant, st: &Strategy) -> Scope {
        if self.entry.access == Access::Rdp {
            return Scope::FULL;
        }
        let due = |t: Option<Seen>, every: telepad_domain::strategy::Every| {
            every.on && t.is_none_or(|t| t.age(now) >= every.every())
        };
        Scope {
            static_info: due(self.static_at, st.static_info),
            slow: due(self.slow_at, st.slow),
            ping_first: self.no_ping
                && self
                    .ssh_at
                    .is_some_and(|t| now.saturating_duration_since(t) < st.ssh_retry_every()),
        }
    }

    /// The report to show: this session's, else the last known facts.
    pub fn shown(&self) -> Option<&HostReport> {
        self.report.as_ref().or(self.known.as_ref())
    }

    pub fn online(&self) -> Option<bool> {
        match (&self.error, &self.report) {
            (Some(_), _) => Some(false),
            (None, Some(_)) => Some(true),
            _ => None,
        }
    }
}

/// A moment in the past: `at` minus `before`. Saved times can lie before
/// this computer's monotonic clock started (e.g. facts from yesterday after a
/// reboot), which an [`Instant`] cannot hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub at: Instant,
    pub before: Duration,
}

impl Seen {
    pub fn at(t: Instant) -> Self {
        Self {
            at: t,
            before: Duration::ZERO,
        }
    }

    /// `age` before `now`.
    pub fn ago(age: Duration, now: Instant) -> Self {
        Self {
            at: now,
            before: age,
        }
    }

    pub fn age(self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at) + self.before
    }
}

/// Add/edit form. Text fields are kept as typed and validated on save.
#[derive(Debug, Clone)]
pub struct Editor {
    pub entry: HostText,
    pub port: String,
    pub identity: String,
    pub options: String,
    pub monitored: bool,
    pub access: Access,
    pub error: Option<String>,
    pub confirm_delete: bool,
    pub cloned_from: Option<String>,
    /// Private keys found in ~/.ssh, offered next to the IdentityFile field.
    pub key_choices: Vec<String>,
    /// Remote Desktop section (#102): on = settings are saved for the host.
    pub rdp_on: bool,
    pub rdp: telepad_domain::rdp::RdpSettings,
    /// Text fields bound to numbers (port, window width / height).
    pub rdp_port: String,
    pub rdp_width: String,
    pub rdp_height: String,
    /// What is saved now (to know whether Save changes it).
    pub rdp_saved: Option<telepad_domain::rdp::RdpSettings>,
    /// Settings to write once the host itself is saved.
    pub rdp_pending: Option<Option<telepad_domain::rdp::RdpSettings>>,
    /// Windows Credential Manager (#108): a password is saved for the
    /// address (`None` while unknown), the two password fields, the result.
    pub rdp_cred_saved: Option<bool>,
    pub rdp_cred_pass: telepad_domain::secret::Secret,
    pub rdp_cred_pass2: telepad_domain::secret::Secret,
    pub rdp_cred_note: Option<Result<String, String>>,
    /// Save / Forget is on its way to the password store (#299).
    pub rdp_cred_busy: bool,
}

/// What the host dialog's text fields hold: any text, until it is saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostText {
    /// The host being edited; `None` for a new one.
    pub id: Option<i64>,
    pub alias: String,
    pub hostname: String,
    pub user: String,
    pub note: String,
    pub group: String,
    pub cluster: String,
}

impl HostText {
    pub fn set(&self, kind: SetKind) -> &str {
        match kind {
            SetKind::Group => &self.group,
            SetKind::Cluster => &self.cluster,
        }
    }

    pub fn set_mut(&mut self, kind: SetKind) -> &mut String {
        match kind {
            SetKind::Group => &mut self.group,
            SetKind::Cluster => &mut self.cluster,
        }
    }
}

impl Editor {
    /// The dialog for a host that does not exist yet.
    pub fn empty() -> Self {
        Self {
            cloned_from: None,
            port: Access::Ssh.default_port().to_string(),
            identity: String::new(),
            options: String::new(),
            monitored: true,
            access: Access::Ssh,
            entry: HostText::default(),
            error: None,
            confirm_delete: false,
            key_choices: Vec::new(),
            rdp_on: false,
            rdp: Default::default(),
            rdp_port: String::new(),
            rdp_width: "1600".into(),
            rdp_height: "900".into(),
            rdp_saved: None,
            rdp_pending: None,
            rdp_cred_saved: None,
            rdp_cred_pass: Default::default(),
            rdp_cred_pass2: Default::default(),
            rdp_cred_note: None,
            rdp_cred_busy: false,
        }
    }

    pub fn new(entry: HostEntry) -> Self {
        Self {
            port: entry.port.to_string(),
            identity: entry.identity_file.unwrap_or_default(),
            options: store::options_text(&entry.options),
            monitored: !entry.unmonitored,
            access: entry.access,
            entry: HostText {
                id: entry.id,
                alias: entry.alias.into(),
                hostname: entry.hostname,
                user: entry.user,
                note: entry.note,
                group: entry.group,
                cluster: entry.cluster,
            },
            ..Self::empty()
        }
    }

    /// The address Remote Desktop connects to (its credential's target).
    pub fn rdp_address(&self) -> String {
        let a = self.rdp.address.trim();
        if !a.is_empty() {
            return a.to_string();
        }
        let h = self.entry.hostname.trim();
        if h.is_empty() {
            self.entry.alias.trim().to_string()
        } else {
            h.to_string()
        }
    }

    /// `DOMAIN\user` (or `user`) for the credential.
    pub fn rdp_login(&self) -> String {
        let (d, u) = (self.rdp.domain.trim(), self.rdp.user.trim());
        let u = if u.is_empty() {
            self.entry.user.trim()
        } else {
            u
        };
        if d.is_empty() || u.is_empty() {
            u.to_string()
        } else {
            format!("{d}\\{u}")
        }
    }

    /// Fill the Remote Desktop section from saved settings (#102).
    pub fn set_rdp(&mut self, saved: Option<&telepad_domain::rdp::RdpSettings>) {
        self.rdp_saved = saved.cloned();
        self.rdp_on = saved.is_some();
        let r = saved.cloned().unwrap_or_default();
        self.rdp_port = if r.port == 0 {
            String::new()
        } else {
            r.port.to_string()
        };
        if let telepad_domain::rdp::Screen::Window { width, height } = r.screen {
            self.rdp_width = width.to_string();
            self.rdp_height = height.to_string();
        }
        self.rdp = r;
    }

    /// The Remote Desktop settings the form says (`None` = none saved).
    pub fn build_rdp(&self) -> Result<Option<telepad_domain::rdp::RdpSettings>, String> {
        if !self.rdp_on {
            return Ok(None);
        }
        let mut r = self.rdp.clone();
        r.address = r.address.trim().to_string();
        r.user = r.user.trim().to_string();
        r.domain = r.domain.trim().to_string();
        r.gateway = r.gateway.trim().to_string();
        r.port = match self.rdp_port.trim() {
            "" => 0,
            p => p
                .parse()
                .map_err(|_| "Remote Desktop port must be 1-65535 (or empty)".to_string())?,
        };
        if let telepad_domain::rdp::Screen::Window { .. } = r.screen {
            let n = |s: &str| {
                s.trim()
                    .parse::<u16>()
                    .map_err(|_| "Window size must be numbers".to_string())
            };
            r.screen = telepad_domain::rdp::Screen::Window {
                width: n(&self.rdp_width)?,
                height: n(&self.rdp_height)?,
            };
        }
        r.validate()?;
        Ok(Some(r))
    }

    /// New host with the connection settings (User, Port, IdentityFile) of `src`.
    pub fn clone_of(src: &HostEntry) -> Self {
        let mut ed = Self::empty();
        ed.cloned_from = Some(src.alias.to_string());
        ed.entry.user = src.user.clone();
        ed.port = src.port.to_string();
        ed.identity = src.identity_file.clone().unwrap_or_default();
        ed.access = src.access;
        ed
    }

    pub fn title(&self) -> String {
        match (&self.entry.id, &self.cloned_from) {
            (Some(_), _) => format!("Edit host — {}", self.entry.alias),
            (None, Some(src)) => format!("Add host — cloned from {src}"),
            (None, None) => "Add host".to_string(),
        }
    }

    /// Switch Access; a port still at the old default follows to the new one.
    pub fn set_access(&mut self, access: Access) {
        if self.port.trim() == self.access.default_port().to_string() {
            self.port = access.default_port().to_string();
        }
        self.access = access;
    }

    pub fn build(&self) -> Result<HostEntry, String> {
        let port = self
            .port
            .trim()
            .parse()
            .map_err(|_| "Port must be a number 1-65535".to_string())?;
        let id = self.identity.trim();
        let e = HostEntry {
            id: self.entry.id,
            alias: self.entry.alias.trim().parse()?,
            hostname: self.entry.hostname.trim().to_string(),
            user: self.entry.user.trim().to_string(),
            port,
            identity_file: (!id.is_empty()).then(|| id.to_string()),
            note: self.entry.note.trim().to_string(),
            options: store::decode_options(&self.options),
            unmonitored: !self.monitored,
            access: self.access,
            group: self.entry.group.clone(),
            cluster: self.entry.cluster.clone(),
        };
        e.validate()?;
        Ok(e)
    }
}

#[derive(Debug, Clone)]
pub struct ImportDialog {
    pub path: PathBuf,
    pub inventory: Inventory,
    pub mode: ImportMode,
    pub preview: Result<ImportSummary, String>,
    /// Pasted lines or hosts left out (shown in the preview).
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Installing,
    /// New exes are in place; a restart starts them.
    Installed(String),
}

#[derive(Debug, Clone, Default)]
pub struct UpdateState {
    /// None until the settings were read from the database.
    pub config: Option<UpdateConfig>,
    pub phase: UpdatePhase,
    pub last_check: Option<Instant>,
    /// Result of the last successful check.
    pub check: Option<Check>,
    pub error: Option<String>,
    /// "Later" hides the banner until the next start.
    pub later: bool,
    pub window: bool,
    /// The last check was started by the user: report "up to date" too.
    pub manual: bool,
    /// Checking from the newer-schema fatal screen: install as soon as a newer
    /// release is found (#180).
    pub fatal_install: bool,
}

impl UpdateState {
    pub fn enabled(&self) -> bool {
        self.config.as_ref().is_some_and(|c| c.enabled)
    }

    /// The release to advertise in the top bar, if any.
    pub fn banner(&self) -> Option<&Check> {
        self.check
            .as_ref()
            .filter(|c| c.newer && !self.later && self.phase == UpdatePhase::Idle)
    }

    pub fn can_install(&self) -> bool {
        self.phase == UpdatePhase::Idle
            && self
                .check
                .as_ref()
                .is_some_and(|c| c.newer && c.asset.is_some())
    }
}

impl Drafts {
    /// View settings to save; the sidebar comes from the model, the old
    /// `ui_workspace` is written back unchanged.
    pub fn ui_prefs(&self, m: &Model) -> UiPrefs {
        let ws = &m.ws;
        UiPrefs {
            compact_host_list: self.compact_host_list,
            group_by_status: self.group_by_status,
            overview_cards: self.overview_cards,
            theme: self.theme,
            sidebar_collapsed: ws.sidebar_collapsed,
            workspace: m.ws_legacy.clone(),
            editor_scheme: self.editor_scheme.clone(),
            editor_keymap: self.editor_keymap.clone(),
        }
    }
}

impl Model {
    pub fn online_count(&self) -> usize {
        self.hosts
            .iter()
            .filter(|h| h.online() == Some(true))
            .count()
    }

    pub fn offline_count(&self) -> usize {
        self.hosts
            .iter()
            .filter(|h| h.online() == Some(false))
            .count()
    }

    /// This host's automatic checks are paused (one by one, #122).
    pub fn host_paused(&self, h: &HostState) -> bool {
        self.paused_hosts.contains(h.entry.alias.as_str())
    }

    pub fn message_at(&self, now: Instant) -> Option<&str> {
        self.message
            .as_ref()
            .filter(|(_, t)| now.saturating_duration_since(*t) < MESSAGE_TTL)
            .map(|(m, _)| m.as_str())
    }
}

/// Search box match: alias, address, description, OS, reported hostname or a container name.
pub fn matches_filter(filter: &str, h: &HostState) -> bool {
    if filter.is_empty() {
        return true;
    }
    let f = filter.to_lowercase();
    let r = h.report.as_ref();
    [
        h.entry.alias.as_str(),
        h.entry.hostname.as_str(),
        h.entry.note.as_str(),
        r.map_or("", |r| r.os_pretty.as_str()),
        r.map_or("", |r| r.hostname.as_str()),
    ]
    .iter()
    .any(|s| s.to_lowercase().contains(&f))
        || r.is_some_and(|r| {
            r.docker
                .containers
                .iter()
                .any(|c| c.name.to_lowercase().contains(&f))
        })
}
