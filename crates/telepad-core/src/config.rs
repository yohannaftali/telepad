//! OpenSSH client config reader/writer. The host inventory lives in SQLite
//! (`store`); this module imports from and exports to the OpenSSH format, and
//! renders the file that `ssh -F` uses, so ssh stays the authority on every option.

pub use telepad_domain::config::*;

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
}

pub fn load(path: &Path) -> Result<Vec<HostEntry>, ConfigError> {
    Ok(load_inventory(path)?.hosts)
}

pub fn load_inventory(path: &Path) -> Result<Inventory, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(parse_inventory(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_repo_config_if_present() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("config");
        let Ok(inv) = load_inventory(&path) else {
            return;
        };
        assert!(!inv.hosts.is_empty());
        assert_eq!(parse_inventory(&to_ssh_config(&inv)), inv);
    }
}
