//! Named workspaces (#94). `preference.db` is `telepad_core::prefs`.

pub const NONE_LABEL: &str = "<none>";
pub const OWN_LABEL: &str = "<own>";
pub const MAX_LABEL: usize = 40;

/// Which workspace is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Current {
    /// No windows; nothing is saved while it is current.
    None,
    /// The default workspace.
    #[default]
    Own,
    Custom(String),
}

impl Current {
    pub fn label(&self) -> &str {
        match self {
            Current::None => NONE_LABEL,
            Current::Own => OWN_LABEL,
            Current::Custom(l) => l,
        }
    }

    pub fn parse(s: &str) -> Current {
        match s {
            NONE_LABEL => Current::None,
            OWN_LABEL | "" => Current::Own,
            l => Current::Custom(l.to_string()),
        }
    }
}

/// Everything `preference.db` holds about workspaces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkspacePrefs {
    /// Layout of `<own>` (`workspace::Workspace::save` text).
    pub own: String,
    /// Custom workspaces: (label, layout), sorted by label ignoring case.
    pub custom: Vec<(String, String)>,
    pub current: Current,
}

impl WorkspacePrefs {
    pub fn layout(&self, c: &Current) -> Option<&str> {
        match c {
            Current::None => None,
            Current::Own => Some(&self.own),
            Current::Custom(l) => self
                .custom
                .iter()
                .find(|(x, _)| x == l)
                .map(|(_, v)| v.as_str()),
        }
    }

    pub fn layout_mut(&mut self, c: &Current) -> Option<&mut String> {
        match c {
            Current::None => None,
            Current::Own => Some(&mut self.own),
            Current::Custom(l) => self.custom.iter_mut().find(|(x, _)| x == l).map(|(_, v)| v),
        }
    }

    pub fn sort(&mut self) {
        self.custom.sort_by_key(|a| a.0.to_lowercase());
    }

    /// A new label: trimmed, 1–40 characters, one line, not `<none>` /
    /// `<own>`, not used yet (case does not matter). Returns the trimmed label.
    pub fn check_label(&self, label: &str) -> Result<String, String> {
        let l = label.trim();
        if l.is_empty() {
            return Err("Type a name for the workspace.".into());
        }
        if l.chars().count() > MAX_LABEL {
            return Err(format!("At most {MAX_LABEL} characters."));
        }
        if l.chars().any(char::is_control) {
            return Err("One line, without tabs or control characters.".into());
        }
        if l.eq_ignore_ascii_case(NONE_LABEL) || l.eq_ignore_ascii_case(OWN_LABEL) {
            return Err(format!("{NONE_LABEL} and {OWN_LABEL} are built in."));
        }
        if self
            .custom
            .iter()
            .any(|(x, _)| x.to_lowercase() == l.to_lowercase())
        {
            return Err(format!("A workspace named \"{l}\" exists already."));
        }
        Ok(l.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_checked() {
        let p = WorkspacePrefs {
            custom: vec![("Ops".into(), String::new())],
            ..Default::default()
        };
        assert_eq!(p.check_label("  web team  ").unwrap(), "web team");
        assert!(p.check_label("   ").is_err());
        assert!(p.check_label("ops").is_err(), "case-insensitive duplicate");
        assert!(p.check_label("<own>").is_err());
        assert!(p.check_label("<NONE>").is_err());
        assert!(p.check_label("a\tb").is_err());
        assert!(p.check_label(&"x".repeat(41)).is_err());
        assert!(p.check_label(&"é".repeat(40)).is_ok());
    }
}
