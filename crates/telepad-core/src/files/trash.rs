//! The Recycle Bin / Trash of this computer (#255). The only place that uses
//! the `trash` crate, so another one can take over here.

use std::path::{Path, PathBuf};

/// What the system calls it.
pub const NAME: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// Whether an item can be taken out again by Telepad; macOS leaves that to
/// the Finder.
pub const CAN_RESTORE: bool = cfg!(not(target_os = "macos"));

/// An item put into the bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binned {
    /// Where it was, links in the folders above resolved, as the bin notes it.
    pub path: String,
    /// When (Unix seconds), to tell it from an older one of the same path.
    pub at: i64,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The path with its folder resolved; the item itself may be a link and is
/// taken as it is.
fn real(path: &str) -> PathBuf {
    let p = Path::new(path);
    let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else {
        return p.to_path_buf();
    };
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let text = dir.display().to_string();
    let dir = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)),
    };
    dir.join(name)
}

fn same(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Put one item into the bin. When that is not possible it stays where it is
/// and the error says why (network drive, too large …); it is never deleted
/// for good instead.
pub fn put(path: &str) -> Result<Binned, String> {
    let there = |p: &str| std::fs::symlink_metadata(p).is_ok();
    if !there(path) {
        return Err("it is gone".into());
    }
    let b = Binned {
        path: real(path).display().to_string(),
        at: now(),
    };
    trash::delete(path).map_err(|e| message(&e))?;
    if there(path) {
        return Err(format!("it did not go to the {NAME}"));
    }
    Ok(b)
}

/// Take an item out of the bin again, to where it was. Refused when
/// something is there now.
pub fn restore(b: &Binned) -> Result<(), String> {
    if std::fs::symlink_metadata(&b.path).is_ok() {
        return Err("something of this name is there now".into());
    }
    take_back(b)
}

#[cfg(not(target_os = "macos"))]
fn take_back(b: &Binned) -> Result<(), String> {
    let want = Path::new(&b.path);
    let items = trash::os_limited::list().map_err(|e| message(&e))?;
    let item = items
        .into_iter()
        .filter(|i| same(&i.original_path(), want))
        // The clocks of the bin's records count full seconds.
        .filter(|i| i.time_deleted < 0 || i.time_deleted >= b.at - 2)
        .max_by_key(|i| i.time_deleted)
        .ok_or_else(|| format!("it is no longer in the {NAME}"))?;
    if !want.parent().is_some_and(Path::is_dir) {
        return Err("the folder it was in is gone".into());
    }
    trash::os_limited::restore_all([item]).map_err(|e| message(&e))?;
    match std::fs::symlink_metadata(want) {
        Ok(_) => Ok(()),
        Err(_) => Err(format!("it did not come back from the {NAME}")),
    }
}

#[cfg(target_os = "macos")]
fn take_back(_: &Binned) -> Result<(), String> {
    Err("use Put Back in the Finder's Trash".into())
}

#[cfg(target_os = "macos")]
const _: fn(&Path, &Path) -> bool = same;

fn message(e: &trash::Error) -> String {
    match e {
        trash::Error::Unknown { description } | trash::Error::Os { description, .. } => {
            description.trim().trim_end_matches('.').to_string()
        }
        trash::Error::CouldNotAccess { .. } => "it cannot be accessed".into(),
        e => e.to_string(),
    }
}
