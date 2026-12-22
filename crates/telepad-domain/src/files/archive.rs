//! What an archive holds and what an extraction would write (#258).

use super::{Entry, Kind};

/// How existing files are treated.
pub use super::transfer::Decision;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    File,
    Dir,
    Link(String),
    /// Device, pipe, socket.
    Other,
}

/// One entry of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// As stored, `/` separated, without a trailing `/`.
    pub path: String,
    pub kind: ItemKind,
    pub size: u64,
    /// Compressed size (zip).
    pub packed: Option<u64>,
    pub mtime: Option<i64>,
    pub encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub format: Format,
    pub items: Vec<Item>,
    /// Size of the archive file.
    pub file_size: u64,
}

impl Index {
    pub fn encrypted(&self) -> bool {
        self.items.iter().any(|i| i.encrypted)
    }
}

/// The entries shown for folder `inside` (`""` = the top) of an archive:
/// folders that are only implied by deeper paths are made up.
pub fn entries_at(ix: &Index, inside: &str) -> Vec<Entry> {
    let prefix = if inside.is_empty() {
        String::new()
    } else {
        format!("{}/", inside.trim_end_matches('/'))
    };
    let mut out: std::collections::BTreeMap<String, Entry> = Default::default();
    for it in &ix.items {
        let p = it.path.trim_start_matches("./").trim_start_matches('/');
        let Some(rest) = p.strip_prefix(prefix.as_str()) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let (first, deeper) = match rest.split_once('/') {
            Some((a, _)) => (a, true),
            None => (rest, false),
        };
        let is_dir = deeper || it.kind == ItemKind::Dir;
        let e = Entry {
            name: first.to_string(),
            kind: match (&it.kind, is_dir) {
                (_, true) => Kind::Dir,
                (ItemKind::Link(_), _) => Kind::Link,
                (ItemKind::Other, _) => Kind::Other,
                _ => Kind::File,
            },
            size: if is_dir { 0 } else { it.size },
            mtime: if deeper { None } else { it.mtime },
            hidden: first.starts_with('.'),
            ..Default::default()
        };
        match out.get(first) {
            Some(old) if old.kind == Kind::Dir && !deeper && is_dir => {
                out.insert(
                    first.to_string(),
                    Entry {
                        mtime: e.mtime,
                        ..old.clone()
                    },
                );
            }
            Some(old) if old.kind == Kind::Dir => {}
            _ => {
                out.insert(first.to_string(), e);
            }
        }
    }
    out.into_values().collect()
}

/// A file to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// Position in [`Index::items`].
    pub index: usize,
    /// Below the folder extracted to, `/` separated.
    pub rel: String,
    pub size: u64,
    pub mtime: Option<i64>,
}

/// What an extraction will do, before it starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub files: Vec<Planned>,
    /// Folders to create, parents first.
    pub dirs: Vec<String>,
    /// (path in the archive, why it is not written).
    pub refused: Vec<(String, String)>,
    pub bytes: u64,
    /// Files that are there already: (rel, size, mtime there).
    pub existing: Vec<(String, u64, Option<i64>)>,
    /// Some files need the password.
    pub encrypted: bool,
}

/// What an extraction or compression did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub files: u64,
    pub bytes: u64,
    /// (name, why): not written.
    pub skipped: Vec<(String, String)>,
    pub errors: Vec<(String, String)>,
    pub cancelled: bool,
}
