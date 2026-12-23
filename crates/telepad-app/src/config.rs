//! Config page (#226): model, form, messages and effects. The messages are
//! handled in `update.rs` (`config_msg`), which can reload the workspaces and
//! the settings after a save or an import.

use std::path::PathBuf;

use telepad_domain::config_bundle::{
    AreaChange, Bundle, ConfigFile, DbConnection, Manifest, Problem, TelepadConfig,
};
use telepad_domain::files::places::Places;
use telepad_domain::history::Entry;
use telepad_domain::prefs::WorkspacePrefs;
use telepad_domain::store::{ImportMode, ThemePref, UiPrefs};
use telepad_domain::strategy::Strategy;
use telepad_domain::update::UpdateConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CfgTab {
    #[default]
    Files,
    Settings,
    Json,
}

impl CfgTab {
    pub const ALL: [CfgTab; 3] = [CfgTab::Files, CfgTab::Settings, CfgTab::Json];

    pub fn title(self) -> &'static str {
        match self {
            CfgTab::Files => "Files",
            CfgTab::Settings => "Settings",
            CfgTab::Json => "JSON",
        }
    }
}

/// Where a change waiting for Apply came from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Form,
    Json,
    Zip(PathBuf),
}

/// A save or import shown as a preview until the user clicks Apply.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub source: Source,
    pub config: TelepadConfig,
    pub manifest: Option<Manifest>,
    pub history: Vec<Entry>,
    pub mode: ImportMode,
    /// Recomputed when the mode changes.
    pub areas: Vec<AreaChange>,
}

/// The Config page's model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConfigPage {
    pub files: Vec<ConfigFile>,
    /// As read from the files (with the workspaces and the strategy as the
    /// app holds them).
    pub current: Option<TelepadConfig>,
    /// Hosts in the database whose name is no alias: not in `current`, and
    /// deleted by a Replace (#318).
    pub unnamed: Vec<String>,
    pub loading: bool,
    /// "Exporting…", "Reading the zip…", "Applying…": buttons wait.
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    pub pending: Option<Pending>,
    /// Problems of the JSON document (Save refused).
    pub problems: Vec<Problem>,
    /// After an apply: what to do by hand, the backups written.
    pub notes: Vec<String>,
    pub backups: Vec<PathBuf>,
    /// What is being applied (workspaces and strategy follow on success).
    pub applying: Option<Pending>,
}

/// Fields of the Settings tab.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Form {
    pub theme: ThemePref,
    pub sidebar_collapsed: bool,
    pub overview_cards: bool,
    /// Editor colour scheme key; empty = follow the app theme.
    pub editor_scheme: String,
    /// Editor keyboard profile key; empty = VS Code.
    pub editor_keymap: String,
    pub update_enabled: bool,
    pub update_repo: String,
    pub update_auto_install: bool,
    /// Host Management's OpenSSH config; empty = `~/.ssh/config`.
    pub hostsync_path: String,
    /// `.env` `SSH_IDENTITY_FILE`.
    pub identity_file: String,
    pub db_connections: Vec<DbConnection>,
}

const THEME: &str = "ui_theme";
const SIDEBAR: &str = "ui_sidebar_collapsed";
const CARDS: &str = "ui_overview_cards";
const SCHEME: &str = "ui_editor_scheme";
const KEYMAP: &str = "ui_editor_keymap";
const UPDATE_ENABLED: &str = "update_enabled";
const UPDATE_REPO: &str = "update_repo";
const UPDATE_AUTO: &str = "update_auto_install";
const HOSTSYNC: &str = "hostsync_config_path";

impl Form {
    pub fn of(c: &TelepadConfig) -> Self {
        let get = |k: &str| c.settings.get(k).cloned().unwrap_or_default();
        let flag = |k: &str, default: bool| {
            c.settings
                .get(k)
                .map_or(default, |v| v != "0" && !v.is_empty())
        };
        let upd = UpdateConfig::default();
        Self {
            theme: ThemePref::parse(&get(THEME)),
            sidebar_collapsed: flag(SIDEBAR, false),
            overview_cards: flag(CARDS, false),
            editor_scheme: get(SCHEME),
            editor_keymap: get(KEYMAP),
            update_enabled: flag(UPDATE_ENABLED, upd.enabled),
            update_repo: c.settings.get(UPDATE_REPO).cloned().unwrap_or(upd.repo),
            update_auto_install: c
                .settings
                .get(UPDATE_AUTO)
                .map_or(upd.auto_install, |v| v == "1"),
            hostsync_path: get(HOSTSYNC),
            identity_file: c.identity_file.clone(),
            db_connections: c.db_connections.clone(),
        }
    }

    /// `base` with this form's values; problems if a field is not valid.
    pub fn apply(&self, base: &TelepadConfig) -> Result<TelepadConfig, Vec<String>> {
        let mut problems = Vec::new();
        let repo = self.update_repo.trim();
        if self.update_enabled
            && (repo.split('/').count() != 2 || repo.split('/').any(str::is_empty))
        {
            problems.push("Software update: the repository is owner/name".into());
        }
        for (what, v) in [
            ("Host Management file", &self.hostsync_path),
            ("Fallback key", &self.identity_file),
        ] {
            if v.contains(['\n', '\r']) {
                problems.push(format!("{what}: one line"));
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        // Only fields the user changed are written: a default Telepad
        // never stored stays unstored.
        let was = Form::of(base);
        let mut c = base.clone();
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        let s = &mut c.settings;
        let mut put = |k: &str, changed: bool, v: String| {
            if changed {
                s.insert(k.into(), v);
            }
        };
        put(THEME, self.theme != was.theme, self.theme.as_str().into());
        put(
            SIDEBAR,
            self.sidebar_collapsed != was.sidebar_collapsed,
            flag(self.sidebar_collapsed),
        );
        put(
            CARDS,
            self.overview_cards != was.overview_cards,
            flag(self.overview_cards),
        );
        put(
            SCHEME,
            self.editor_scheme != was.editor_scheme,
            self.editor_scheme.clone(),
        );
        put(
            KEYMAP,
            self.editor_keymap != was.editor_keymap,
            self.editor_keymap.clone(),
        );
        put(
            UPDATE_ENABLED,
            self.update_enabled != was.update_enabled,
            flag(self.update_enabled),
        );
        put(UPDATE_REPO, repo != was.update_repo, repo.to_string());
        put(
            UPDATE_AUTO,
            self.update_auto_install != was.update_auto_install,
            flag(self.update_auto_install),
        );
        let path = self.hostsync_path.trim();
        if path != was.hostsync_path {
            if path.is_empty() {
                s.remove(HOSTSYNC);
            } else {
                s.insert(HOSTSYNC.into(), path.to_string());
            }
        }
        c.identity_file = self.identity_file.trim().to_string();
        c.db_connections = self.db_connections.clone();
        Ok(c)
    }
}

/// The Config page's form state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConfigDraft {
    pub tab: CfgTab,
    /// The JSON tab's text.
    pub json: String,
    /// The text as loaded: unsaved changes = `json != json_base`.
    pub json_base: String,
    pub form: Form,
    pub form_base: Form,
    /// Export: also `history.json`.
    pub with_history: bool,
}

impl ConfigDraft {
    pub fn json_dirty(&self) -> bool {
        self.json != self.json_base
    }

    pub fn form_dirty(&self) -> bool {
        self.form != self.form_base
    }
}

/// What the runtime read back after an apply.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub backups: Vec<PathBuf>,
    pub ui_prefs: UiPrefs,
    pub update_config: UpdateConfig,
    pub history_added: usize,
    /// Favorites and visited folders in it, by computer (#249).
    pub places: Vec<(String, Places)>,
    /// What must be done by hand after an import on another computer.
    pub notes: Vec<String>,
}

/// What [`CfgEffect::Load`] read.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub files: Vec<ConfigFile>,
    pub config: TelepadConfig,
    /// `config` as the JSON document of the JSON tab.
    pub json: String,
    /// [`ConfigPage::unnamed`].
    pub unnamed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CfgMsg {
    /// Sidebar: open (or raise) the page and read the files.
    Open,
    Refresh,
    Loaded(Result<Box<Read>, String>),
    Tab(CfgTab),
    /// Settings tab: preview the form's changes.
    SaveForm,
    RevertForm,
    /// JSON tab: check the document, then preview it.
    SaveJson,
    /// The JSON tab's document and the one it was loaded with (`None`: that
    /// one cannot be read), or what is wrong with it.
    JsonRead(Result<Box<(TelepadConfig, Option<TelepadConfig>)>, Vec<Problem>>),
    RevertJson,
    Export,
    /// `Ok(None)`: the dialog was cancelled.
    Exported(Result<Option<PathBuf>, String>),
    PickImport,
    ImportRead(Result<Option<(PathBuf, Box<Bundle>)>, String>),
    Mode(ImportMode),
    Apply,
    CancelPending,
    Applied(Result<Box<Applied>, String>),
    DismissNotes,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CfgEffect {
    /// Read the files → [`CfgMsg::Loaded`].
    Load {
        workspaces: WorkspacePrefs,
        strategy: Strategy,
        paused: Vec<String>,
    },
    /// Read the document of the JSON tab → [`CfgMsg::JsonRead`].
    ReadJson { json: String, base: String },
    /// Ask where, write the zip → [`CfgMsg::Exported`].
    Export {
        workspaces: WorkspacePrefs,
        strategy: Strategy,
        paused: Vec<String>,
        history: bool,
    },
    /// Ask for a zip and read it → [`CfgMsg::ImportRead`].
    PickImport,
    /// Back up, write `telepad.db` / `.env` / history → [`CfgMsg::Applied`].
    Apply {
        config: Box<TelepadConfig>,
        mode: ImportMode,
        history: Vec<Entry>,
    },
}
