//! File operations (#63): names and modes checked, and what came of an
//! operation.

use super::Entry;
use super::undo::Change;

/// What a recursive operation did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub done: usize,
    /// `path: reason`, one per failed item.
    pub errors: Vec<String>,
    /// What can be undone (#255).
    pub changes: Vec<Change>,
    /// Items the Recycle Bin did not take, and why: they are still there.
    pub refused: Vec<(Entry, String)>,
}

/// Size of one item: files and folders inside, total bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measure {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// The walk stopped at `MAX_WALK` entries (or a folder could not be read).
    pub partial: bool,
}

/// Check a new name typed by the user: one path element, not `.` / `..`.
/// `local`: also refuse characters this computer cannot store.
pub fn check_name(name: &str, local: bool) -> Result<(), String> {
    if name.is_empty() {
        return Err("The name is empty".into());
    }
    if name == "." || name == ".." {
        return Err(format!("\"{name}\" is not a valid name"));
    }
    if name.contains('/') || name.contains('\0') {
        return Err("A name cannot contain / ".into());
    }
    if name.trim() != name {
        return Err("A name cannot start or end with a space".into());
    }
    if name.chars().any(char::is_control) {
        return Err("A name cannot contain control characters".into());
    }
    if local && cfg!(windows) {
        if let Some(c) = name.chars().find(|c| r#"\<>:"|?*"#.contains(*c)) {
            return Err(format!("A name cannot contain {c} on Windows"));
        }
        if name.ends_with('.') {
            return Err("A name cannot end with a dot on Windows".into());
        }
    } else if local && name.contains('\\') {
        return Err("A name cannot contain \\".into());
    }
    Ok(())
}

/// Mode for folders inside a recursive change: like `chmod -R`, plus `x`
/// wherever `r` is set, so folders stay openable (`chmod -R u=rw,go=r` would
/// lock everyone out of them).
pub fn dir_mode(mode: u32) -> u32 {
    let mut m = mode & 0o7777;
    for (r, x) in [(0o400, 0o100), (0o040, 0o010), (0o004, 0o001)] {
        if m & r != 0 {
            m |= x;
        }
    }
    m
}

/// Mode for files inside a recursive change: the read / write bits of `mode`;
/// execute only where the file already had some `x` (`chmod -R a+X`
/// style), and never setuid / setgid / sticky, so a folder's `2775` does not
/// turn every file into an executable.
pub fn file_mode(mode: u32, old: Option<u32>) -> u32 {
    let rw = mode & 0o666;
    if old.is_some_and(|o| o & 0o111 != 0) {
        rw | (mode & 0o111)
    } else {
        rw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_path_element() {
        for ok in ["a", "my site", "it's \"x\"", "ünï ñame", ".env", "a..b"] {
            assert!(check_name(ok, false).is_ok(), "{ok}");
        }
        for bad in [
            "", ".", "..", "a/b", "../x", "a\0b", " lead", "trail ", "a\nb",
        ] {
            assert!(check_name(bad, false).is_err(), "{bad:?}");
        }
        assert!(check_name("a\\b", true).is_err());
        if cfg!(windows) {
            assert!(check_name("a:b", true).is_err());
            assert!(check_name("x.", true).is_err());
            // The host side takes what POSIX takes.
            assert!(check_name("a:b", false).is_ok());
        }
    }

    #[test]
    fn files_inside_never_become_executable_or_setgid() {
        assert_eq!(file_mode(0o2775, Some(0o644)), 0o664);
        assert_eq!(file_mode(0o2775, Some(0o755)), 0o775);
        assert_eq!(file_mode(0o750, Some(0o700)), 0o750);
        assert_eq!(file_mode(0o640, None), 0o640);
        assert_eq!(file_mode(0o4755, Some(0o755)), 0o755);
    }

    #[test]
    fn dir_mode_keeps_folders_openable() {
        assert_eq!(dir_mode(0o644), 0o755);
        assert_eq!(dir_mode(0o640), 0o750);
        assert_eq!(dir_mode(0o600), 0o700);
        assert_eq!(dir_mode(0o755), 0o755);
        assert_eq!(dir_mode(0o000), 0o000);
    }
}
