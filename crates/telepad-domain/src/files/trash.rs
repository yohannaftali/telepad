//! An item in the Recycle Bin (#255).

/// What the system calls it.
pub const NAME: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// An item put into the bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binned {
    /// Where it was, links in the folders above resolved, as the bin notes it.
    pub path: String,
    /// When (Unix seconds), to tell it from an older one of the same path.
    pub at: i64,
}
