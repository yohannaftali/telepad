//! Disk use by folder (#259).

/// A file or folder with everything below it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub is_dir: bool,
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    /// Folders below (or this one) that could not be read.
    pub denied: u64,
    /// The files of a folder past `FILES_KEPT`, summed: `name` says how
    /// many.
    pub rest: bool,
    /// Largest first.
    pub children: Vec<Node>,
}

impl Node {
    /// The node at `path` (names below this one).
    pub fn at(&self, path: &[String]) -> Option<&Node> {
        let mut n = self;
        for name in path {
            n = n.children.iter().find(|c| c.is_dir && &c.name == name)?;
        }
        Some(n)
    }

    /// Without children: for Calculate size.
    pub fn total(&self) -> Node {
        Node {
            children: vec![],
            ..self.clone()
        }
    }
}

/// How a scan ended besides its tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub root: Node,
    pub cancelled: bool,
    pub timed_out: bool,
    /// Stopped at `MAX_ITEMS`.
    pub full: bool,
}

impl Scan {
    /// Not every byte below was counted.
    pub fn partial(&self) -> bool {
        self.cancelled || self.timed_out || self.full || self.root.denied > 0
    }
}
