//! Self-update: where it looks and what it found. Checking, downloading and
//! replacing is `telepad_core::update`.

use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_REPO: &str = "yohannaftali/telepad";
/// How often the GUI checks again while it is running.
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// After a failed check, try again this soon.
pub const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(30 * 60);

/// Stored in the `settings` table (`update_*` keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateConfig {
    pub enabled: bool,
    /// GitHub `owner/name` that publishes the releases.
    pub repo: String,
    /// Download, verify and install a newer release as soon as a check finds
    /// it; the new version runs after the next restart. Off by default.
    pub auto_install: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            repo: DEFAULT_REPO.into(),
            auto_install: false,
        }
    }
}

impl UpdateConfig {
    /// The repo becomes part of a URL, so only GitHub's own name characters pass.
    pub fn validate(&self) -> Result<(), String> {
        let part = |s: &str| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        match self.repo.split_once('/') {
            Some((owner, name)) if part(owner) && part(name) => Ok(()),
            _ => Err("Repository must be a GitHub owner/name, e.g. yohannaftali/telepad".into()),
        }
    }

    pub fn api_url(&self) -> String {
        format!("https://api.github.com/repos/{}/releases/latest", self.repo)
    }

    /// Redirects to `.../releases/tag/<tag>` of the latest release (no API).
    pub fn latest_url(&self) -> String {
        format!("https://github.com/{}/releases/latest", self.repo)
    }

    /// Release downloads must come from this repo on github.com.
    pub fn download_prefix(&self) -> String {
        format!("https://github.com/{}/releases/download/", self.repo)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// URL of `<name>.sha256` in the same release.
    pub sha256_url: String,
}

#[derive(Debug, Clone)]
pub struct Check {
    pub version: String,
    pub notes: Option<String>,
    pub page_url: String,
    /// The download for this OS/arch, if the release has one (with its .sha256).
    pub asset: Option<Asset>,
    pub newer: bool,
}

pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub fn asset_name(version: &str) -> String {
    format!("telepad-{version}-{}.zip", platform_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_validation() {
        assert!(UpdateConfig::default().validate().is_ok());
        for bad in [
            "", "telepad", "a/b/c", "../x", "a/b?x=1", "a b/c", "/telepad", "a/.git",
        ] {
            let c = UpdateConfig {
                repo: bad.into(),
                ..UpdateConfig::default()
            };
            assert!(c.validate().is_err(), "{bad}");
        }
        assert_eq!(
            UpdateConfig::default().api_url(),
            "https://api.github.com/repos/yohannaftali/telepad/releases/latest"
        );
    }
}
