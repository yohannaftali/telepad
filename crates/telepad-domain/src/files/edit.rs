//! Whether a file is still the one that was loaded, and why a save failed
//! (#64).

/// What a file looked like when it was loaded or saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Stamp {
    pub size: u64,
    /// Seconds since 1970.
    pub mtime: Option<i64>,
    /// Sub-second part (this computer only; SFTP v3 has whole seconds).
    pub nanos: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The file is not what was loaded any more (`None`: it was deleted).
    Changed(Option<Stamp>),
    Failed(String),
}
