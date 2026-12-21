//! Favorites and folders visited last in the file windows (#249), kept per
//! computer in the `settings` table (`files_places:<alias>`, JSON).

use serde::{Deserialize, Serialize};

/// Folders kept in the visited list.
pub const RECENT_MAX: usize = 15;

/// Prefix of the settings key; the rest is the host's alias, or
/// [`crate::config::LOCAL_ALIAS`] for this computer.
pub const KEY: &str = "files_places:";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    pub favorites: Vec<Favorite>,
    /// Newest first.
    pub recent: Vec<String>,
    /// How its folders are shown (#260).
    pub views: super::view::Views,
}

/// Windows paths differ only in case for the same folder.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.contains('\\') && a.to_lowercase() == b.to_lowercase())
}

impl Places {
    /// Unreadable text (edited by hand) counts as no places.
    pub fn from_setting(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_setting(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `path` was opened: it goes to the front. `false` when it already was.
    pub fn visit(&mut self, path: &str) -> bool {
        if path.is_empty() || self.recent.first().is_some_and(|p| same(p, path)) {
            return false;
        }
        self.recent.retain(|p| !same(p, path));
        self.recent.insert(0, path.to_string());
        self.recent.truncate(RECENT_MAX);
        true
    }

    pub fn is_favorite(&self, path: &str) -> bool {
        self.favorites.iter().any(|f| same(&f.path, path))
    }

    /// `false` when it is one already.
    pub fn add(&mut self, name: &str, path: &str) -> bool {
        if path.is_empty() || self.is_favorite(path) {
            return false;
        }
        self.favorites.push(Favorite {
            name: name.to_string(),
            path: path.to_string(),
        });
        true
    }

    pub fn remove(&mut self, path: &str) -> bool {
        let n = self.favorites.len();
        self.favorites.retain(|f| !same(&f.path, path));
        self.favorites.len() < n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visited_folders_are_newest_first_without_repeats() {
        let mut p = Places::default();
        for i in 0..20 {
            assert!(p.visit(&format!("/srv/{i}")));
        }
        assert_eq!(p.recent.len(), RECENT_MAX);
        assert!(!p.visit("/srv/19") && !p.visit(""));
        assert!(p.visit("/srv/10"));
        assert_eq!(p.recent[..2], ["/srv/10", "/srv/19"]);
        assert_eq!(p.recent.iter().filter(|x| *x == "/srv/10").count(), 1);
        assert!(p.visit("/SRV/10"), "hosts tell case apart");
        if cfg!(windows) {
            p.visit(r"C:\Users");
            assert!(!p.visit(r"c:\users"));
        }
    }

    #[test]
    fn favorites_round_trip_and_bad_text_is_empty() {
        let mut p = Places::default();
        assert!(p.add("Web", "/srv/www") && !p.add("again", "/srv/www"));
        p.visit("/tmp");
        assert_eq!(Places::from_setting(&p.to_setting()), p);
        assert_eq!(Places::from_setting("{oops"), Places::default());
        assert!(
            Places::from_setting(r#"{"recent":["/a"]}"#)
                .favorites
                .is_empty()
        );
        assert!(p.remove("/srv/www") && !p.remove("/srv/www"));
    }
}
