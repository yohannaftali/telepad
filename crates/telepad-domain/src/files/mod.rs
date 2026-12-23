//! Files and folders as a file window shows them (#62). SFTP and this
//! computer's disk are `telepad_core::files`.

pub mod archive;
pub mod batch;
pub mod between;
pub mod charset;
pub mod checksum;
pub mod compare;
pub mod edit;
pub mod error;
pub mod latex;
pub mod markup;
pub mod ops;
pub mod places;
pub mod preview;
pub mod search;
pub mod sftp;
pub mod syntax;
pub mod text;
pub mod transfer;
pub mod trash;
pub mod undo;
pub mod usage;
pub mod view;

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    File,
    Dir,
    Link,
    Other,
}

/// One row of a pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// A link that points to a folder.
    pub link_dir: bool,
    pub size: u64,
    /// Seconds since 1970 (UTC).
    pub mtime: Option<i64>,
    /// Unix mode bits (permissions only), when known.
    pub perm: Option<u32>,
    pub owner: String,
    /// Dot file, or the Windows hidden attribute.
    pub hidden: bool,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir || (self.kind == Kind::Link && self.link_dir)
    }
}

/// `rwxr-xr-x` for the permission bits.
pub fn perm_text(perm: Option<u32>) -> String {
    let Some(p) = perm else {
        return String::new();
    };
    let mut s = String::with_capacity(9);
    // setuid / setgid / sticky show as s / t in the x place (S / T without x), like `ls -l`.
    for (shift, special, mark) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let b = (p >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        let x = b & 1 != 0;
        s.push(match (p & special != 0, x) {
            (true, true) => mark,
            (true, false) => mark.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    s
}

/// `2026-11-19 07:41` (UTC) for a time in seconds since 1970.
pub fn time_text(secs: Option<i64>) -> String {
    let Some(t) = secs else {
        return String::new();
    };
    let days = t.div_euclid(86_400);
    let rem = t.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Parent of a local folder; `None` at a root.
pub fn local_parent(path: &str) -> Option<String> {
    Path::new(path)
        .parent()
        .map(|p| p.display().to_string())
        .filter(|p| !p.is_empty())
}

pub fn local_join(dir: &str, name: &str) -> String {
    Path::new(dir).join(name).display().to_string()
}

/// Room on the drive / file system a folder is on (#250).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_bits_show_like_ls() {
        assert_eq!(perm_text(Some(0o2755)), "rwxr-sr-x");
        assert_eq!(perm_text(Some(0o1777)), "rwxrwxrwt");
        assert_eq!(perm_text(Some(0o4644)), "rwSr--r--");
        assert_eq!(perm_text(Some(0o644)), "rw-r--r--");
    }

    #[test]
    fn formats_times() {
        assert_eq!(time_text(Some(0)), "1970-01-01 00:00");
        assert_eq!(time_text(Some(1_763_538_060)), "2025-11-19 07:41");
        assert_eq!(time_text(None), "");
    }
}
