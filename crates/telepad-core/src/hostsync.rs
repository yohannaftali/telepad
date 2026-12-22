//! Host Management (#58): compare Telepad's hosts with an OpenSSH config file
//! and change that file without disturbing anything Telepad does not manage.
//!
//! The file is kept as its original lines, split into blocks. A block for a
//! single plain alias (`Host web1`, with the comment lines just above it) is a
//! managed host that can be replaced or removed; everything else — text before
//! the first `Host`, `Host *`, `Host a b`, wildcard patterns, `Match`,
//! `Include` — is copied as it is.

pub use telepad_domain::hostsync::*;

use std::io::Write;
use std::path::{Path, PathBuf};

/// Read the config; a missing file is an empty one.
pub fn read(path: &Path) -> Result<String, String> {
    match std::fs::read(path) {
        Ok(b) => String::from_utf8(b).map_err(|_| format!("{} is not UTF-8 text", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}

/// Write `new_text` if the file still holds `expected` (what was loaded).
/// A copy of the old file is kept as a timestamped `.bak` first; the write is
/// atomic (temp file + rename) and keeps the file's permissions. Returns the
/// backup path (`None` when the file did not exist).
pub fn write(path: &Path, expected: &str, new_text: &str) -> Result<Option<PathBuf>, String> {
    let now = read(path)?;
    if now != expected {
        return Err(format!(
            "{} was changed outside Telepad since it was loaded; click Reload and check again",
            path.display()
        ));
    }
    let existed = path.exists();
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(d) = dir {
        std::fs::create_dir_all(d).map_err(|e| format!("Cannot create {}: {e}", d.display()))?;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = if existed {
        let b = backup_path(path, secs);
        std::fs::copy(path, &b)
            .map_err(|e| format!("Cannot write the backup {}: {e}", b.display()))?;
        Some(b)
    } else {
        None
    };
    let tmp = path.with_file_name(format!(
        ".{}.telepad-tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(new_text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        if existed {
            let perms = std::fs::metadata(path)?.permissions();
            std::fs::set_permissions(&tmp, perms)?;
        } else {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
            }
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Cannot write {}: {e}", path.display()));
    }
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_with_backup_and_refuses_outside_changes() {
        let dir = std::env::temp_dir().join(format!("telepad-hostsync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config");
        assert_eq!(
            write(&path, "", "Host a\n").unwrap(),
            None,
            "new file, no backup"
        );
        assert_eq!(read(&path).unwrap(), "Host a\n");
        let b = write(&path, "Host a\n", "Host b\n").unwrap().unwrap();
        assert_eq!(read(&b).unwrap(), "Host a\n");
        assert!(
            b.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("config.telepad-")
        );
        assert!(
            write(&path, "Host a\n", "Host c\n")
                .unwrap_err()
                .contains("changed outside")
        );
        assert_eq!(read(&path).unwrap(), "Host b\n");
        assert!(!dir.join(".config.telepad-tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            backup_path(Path::new("/x/config"), 86_400 * 365 + 3661),
            PathBuf::from("/x/config.telepad-19710101-010101.bak")
        );
    }
}
