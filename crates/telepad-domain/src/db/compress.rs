//! How a dump file is packed (#244).

/// How an export file is compressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compression {
    #[default]
    None,
    Gzip,
    Zip,
}

impl Compression {
    pub const ALL: [Compression; 3] = [Compression::None, Compression::Gzip, Compression::Zip];

    pub fn title(self) -> &'static str {
        match self {
            Compression::None => "None",
            Compression::Gzip => "gzip (.gz)",
            Compression::Zip => "zip (.zip)",
        }
    }

    /// What follows the format's extension: `""`, `".gz"`, `".zip"`.
    pub fn suffix(self) -> &'static str {
        match self {
            Compression::None => "",
            Compression::Gzip => ".gz",
            Compression::Zip => ".zip",
        }
    }

    /// By file name: the compression and the name without its suffix
    /// (`a.sql.gz` → gzip, `a.sql`).
    pub fn of_name(name: &str) -> (Compression, &str) {
        let lower = name.to_ascii_lowercase();
        for (c, ends) in [
            (Compression::Gzip, ".gz"),
            (Compression::Gzip, ".gzip"),
            (Compression::Zip, ".zip"),
        ] {
            if lower.ends_with(ends) {
                return (c, &name[..name.len() - ends.len()]);
            }
        }
        (Compression::None, name)
    }
}
