//! Copy or move between two places (#254): the job and what came of it.

use super::transfer::{Options, Source};
use super::undo::Change;

/// What to copy or move, and where to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    /// Paths on the source computer.
    pub sources: Vec<Source>,
    /// Folder on the target computer.
    pub dest: String,
    pub mv: bool,
    /// Source and target are the same computer.
    pub same: bool,
    /// The target is this computer (its rules for names apply).
    pub to_local: bool,
    /// Transfer settings; between two computers only. Inside one computer
    /// every byte and every folder goes along.
    pub opts: Options,
}

impl Job {
    pub fn excluded(&self, name: &str) -> bool {
        !self.same && self.opts.excluded(name)
    }
}

/// What `run` did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub copied: usize,
    pub skipped: usize,
    pub failed: usize,
    /// Items moved by a rename that replaced nothing: these can be moved
    /// back (#255).
    pub renamed: Vec<Change>,
    /// Source folders of a move that are still there: not everything in them
    /// was moved.
    pub kept: Vec<String>,
}
