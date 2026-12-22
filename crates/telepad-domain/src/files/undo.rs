//! What a file operation changed, so that it can be undone (#255). Undoing is
//! `telepad_core::files::undo`.

use super::transfer::Found;
use super::trash::Binned;

/// One thing an operation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Renamed or moved inside one file system. `as_left`: what it looked
    /// like then.
    Renamed {
        from: String,
        to: String,
        as_left: Option<Found>,
    },
    /// Batch rename (#257): names in one folder, taken back together, as they
    /// may have been swapped. (Old name, new name, what it looked like.)
    RenamedMany {
        dir: String,
        items: Vec<(String, String, Option<Found>)>,
    },
    CreatedFolder(String),
    /// An empty file.
    CreatedFile(String),
    Mode {
        path: String,
        old: u32,
        new: u32,
    },
    /// Put into this computer's Recycle Bin.
    Binned {
        /// As the pane named it.
        path: String,
        bin: Binned,
    },
}

impl Change {
    /// The item it is about, for messages.
    pub fn path(&self) -> &str {
        match self {
            Change::Renamed { to, .. } => to,
            Change::RenamedMany { dir, .. } => dir,
            Change::CreatedFolder(p) | Change::CreatedFile(p) => p,
            Change::Mode { path, .. } | Change::Binned { path, .. } => path,
        }
    }
}
