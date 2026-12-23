//! What an import does and which view settings exist. The database is
//! `telepad_core::store`.

use std::path::PathBuf;

/// A SQLite file written by a newer Telepad whose minimum compatible schema
/// exceeds what this build supports (#180).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerSchema {
    pub path: PathBuf,
    pub kind: &'static str,
    pub found: i32,
    pub supported: i32,
    pub min_compatible: Option<i32>,
}

impl std::fmt::Display for NewerSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} was written by a newer Telepad ({} {})",
            self.path.display(),
            self.kind,
            self.found
        )
    }
}

impl NewerSchema {
    /// Plain explanation shown on the fatal screen and printed by `telepad-check`.
    pub fn explanation(&self) -> String {
        format!(
            "{} was upgraded by a newer Telepad ({} {}). This copy is Telepad {} \
             (supports up to {} {}) and cannot open it. Your data is unchanged — \
             update Telepad to open it.",
            self.path.display(),
            self.kind,
            self.found,
            crate::update::CURRENT_VERSION,
            self.kind,
            self.supported
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Add new aliases, update existing ones, keep the rest.
    Merge,
    /// Make the inventory exactly the imported file.
    Replace,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    /// Names of the hosts a Replace deletes, rows whose name is no alias
    /// included (#318).
    pub removed: Vec<String>,
}

/// Colour theme: follow the OS, or always light / dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub const ALL: [ThemePref; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// View settings kept in the database so they survive restarts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiPrefs {
    /// One line per host in the host list (default), or the detailed three-line rows.
    pub compact_host_list: bool,
    /// Host list grouped into Down / Up / Not checked yet.
    pub group_by_status: bool,
    /// Overview as cards instead of the table.
    pub overview_cards: bool,
    pub theme: ThemePref,
    /// Page sidebar shows icons only (#77).
    pub sidebar_collapsed: bool,
    /// Inner windows of the workspace (#77), as written by the app's
    /// `Workspace::save`; empty = default layout.
    pub workspace: String,
    /// Editor colour scheme (#183) by its key; empty = follow the app theme.
    pub editor_scheme: String,
    /// Editor keyboard shortcut profile (#205) by its key; empty = VS Code.
    pub editor_keymap: String,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            compact_host_list: true,
            group_by_status: false,
            overview_cards: false,
            theme: ThemePref::System,
            sidebar_collapsed: false,
            workspace: String::new(),
            editor_scheme: String::new(),
            editor_keymap: String::new(),
        }
    }
}

pub fn encode_options(o: &[(String, String)]) -> String {
    o.iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn decode_options(s: &str) -> Vec<(String, String)> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_once([' ', '\t', '=']) {
            Some((k, v)) => (k.to_string(), v.trim().to_string()),
            None => (l.to_string(), String::new()),
        })
        .collect()
}

pub fn options_text(o: &[(String, String)]) -> String {
    encode_options(o)
}
