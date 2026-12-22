//! Transfers (#62, #131, #256): settings, what is copied, decisions for
//! existing files, and events. The copying is `telepad_core::files::transfer`.

use super::error::FileError;

/// What `Remote::probe` saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// A folder itself, not a link to one.
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    /// Permission bits, where there are any.
    pub perm: Option<u32>,
}

/// How file contents travel (#131, Transfer settings).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TransferMode {
    /// Text for known text files ([`is_text_name`]), else binary.
    #[default]
    Default,
    /// Line endings changed to the target's (CRLF on Windows, else LF).
    Text,
    /// Bytes unchanged.
    Binary,
}

impl TransferMode {
    pub const ALL: [TransferMode; 3] = [Self::Default, Self::Text, Self::Binary];
    pub fn title(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Text => "Text",
            Self::Binary => "Binary",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Text => "text",
            Self::Binary => "binary",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "text" => Self::Text,
            "binary" => Self::Binary,
            _ => Self::Default,
        }
    }
}

/// Transfer settings of a file window (#131), saved per host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub mode: TransferMode,
    /// New and updated files only: an existing target is replaced only when
    /// the source is newer, without asking.
    pub newer_only: bool,
    /// Folder names (or `*` / `?` patterns) never copied, e.g. `node_modules`.
    pub exclude: Vec<String>,
    /// Small files sent at once over this many SFTP connections (#256);
    /// 1..=[`MAX_PARALLEL`], `0` read as [`PARALLEL`].
    pub parallel: u8,
    /// SHA-256 of both sides after the copy (#256).
    pub verify: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: TransferMode::default(),
            newer_only: false,
            exclude: vec![],
            parallel: PARALLEL,
            verify: false,
        }
    }
}

/// Small files at once by default (#256).
pub const PARALLEL: u8 = 3;
/// At most: below sshd's default `MaxSessions` (10), whatever the login
/// has open besides.
pub const MAX_PARALLEL: u8 = 6;

/// Files larger than this always travel as binary.
pub const MAX_TEXT: u64 = 64 * 1024 * 1024;

impl Options {
    /// A folder of this name is left out.
    pub fn excluded(&self, name: &str) -> bool {
        self.exclude.iter().any(|p| glob(p, name))
    }
    /// This file travels as text.
    pub fn text_for(&self, name: &str, size: u64) -> bool {
        size <= MAX_TEXT
            && match self.mode {
                TransferMode::Binary => false,
                TransferMode::Text => true,
                TransferMode::Default => is_text_name(name),
            }
    }
    /// `node_modules; .git, dist` → the list.
    pub fn parse_exclude(text: &str) -> Vec<String> {
        text.split([';', ',', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
    /// Connections for small files.
    pub fn parallel(&self) -> usize {
        match self.parallel {
            0 => usize::from(PARALLEL),
            n => usize::from(n.min(MAX_PARALLEL)),
        }
    }
    /// Saved form: `mode|newer|exclude;exclude|parallel|verify`.
    pub fn to_setting(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.mode.key(),
            u8::from(self.newer_only),
            self.exclude.join(";"),
            self.parallel(),
            u8::from(self.verify)
        )
    }
    pub fn from_setting(s: &str) -> Self {
        let mut it = s.splitn(5, '|');
        Self {
            mode: TransferMode::parse(it.next().unwrap_or("")),
            newer_only: it.next() == Some("1"),
            exclude: Self::parse_exclude(it.next().unwrap_or("")),
            parallel: it
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(PARALLEL)
                .clamp(1, MAX_PARALLEL),
            verify: it.next() == Some("1"),
        }
    }
}

/// `*` (any run) and `?` (one character), ASCII case ignored.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let n: Vec<char> = name.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Known text files for the Default mode, by extension or name.
pub fn is_text_name(name: &str) -> bool {
    const EXT: &[&str] = &[
        "txt",
        "md",
        "markdown",
        "rst",
        "log",
        "csv",
        "tsv",
        "sh",
        "bash",
        "zsh",
        "ps1",
        "bat",
        "cmd",
        "conf",
        "cfg",
        "cnf",
        "ini",
        "env",
        "properties",
        "toml",
        "yml",
        "yaml",
        "json",
        "xml",
        "html",
        "htm",
        "css",
        "scss",
        "less",
        "js",
        "mjs",
        "cjs",
        "ts",
        "tsx",
        "jsx",
        "vue",
        "php",
        "py",
        "rb",
        "pl",
        "lua",
        "go",
        "rs",
        "java",
        "kt",
        "c",
        "h",
        "cpp",
        "hpp",
        "cs",
        "sql",
        "service",
        "timer",
        "socket",
        "rules",
        "htaccess",
        "gitignore",
        "dockerignore",
        "editorconfig",
        "svg",
    ];
    const NAMES: &[&str] = &[
        "dockerfile",
        "makefile",
        "readme",
        "license",
        "authorized_keys",
    ];
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    if NAMES.contains(&base) {
        return true;
    }
    match base.rsplit_once('.') {
        Some((_, ext)) => EXT.contains(&ext),
        None => false,
    }
}

/// Line endings made CRLF (`crlf`) or LF; `None` for binary data (a NUL
/// byte), which is then copied unchanged.
pub fn convert_eol(bytes: &[u8], crlf: bool) -> Option<Vec<u8>> {
    if bytes.contains(&0) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 32);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {}
            b'\n' => {
                if crlf {
                    out.push(b'\r');
                }
                out.push(b'\n');
            }
            b => out.push(b),
        }
        i += 1;
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

/// One file or folder to copy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    pub src: String,
    pub dst: String,
    /// Path shown to the user (relative to the source folder).
    pub label: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    pub perm: Option<u32>,
    /// The target exists already: (size, mtime).
    pub exists: Option<(u64, Option<i64>)>,
    /// Bytes of a `<dst>.telepad-part` left by an earlier attempt (#256).
    pub part: Option<u64>,
    /// Go on from `part`: the app set it when the source is unchanged
    /// since that attempt.
    pub resume: bool,
    /// Moved by renaming it, a folder with everything in it (#254).
    pub whole: bool,
    /// Cannot be copied or moved, and why; it is left alone and reported.
    pub refuse: Option<String>,
}

/// What to do with a file that exists at the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Overwrite,
    Skip,
    /// Overwrite only when the source is newer.
    NewerOnly,
    /// Copy under a free name beside it: `name (2).ext` (#256).
    KeepBoth,
}

impl Decision {
    pub const ALL: [Decision; 4] = [Self::Overwrite, Self::Skip, Self::NewerOnly, Self::KeepBoth];
    pub fn title(self) -> &'static str {
        match self {
            Self::Overwrite => "Overwrite",
            Self::Skip => "Skip",
            Self::NewerOnly => "Newer only",
            Self::KeepBoth => "Keep both",
        }
    }
}

impl Item {
    /// Copy this item, given the user's decision for existing files.
    pub fn should_copy(&self, d: Option<Decision>) -> bool {
        match (self.exists, d) {
            (None, _) | (Some(_), Some(Decision::Overwrite | Decision::KeepBoth)) => true,
            (Some(_), Some(Decision::Skip) | None) => false,
            (Some((_, dst)), Some(Decision::NewerOnly)) => match (self.mtime, dst) {
                (Some(s), Some(d)) => s > d,
                _ => true,
            },
        }
    }
}

/// Source: (path, is folder).
pub type Source = (String, bool);

/// What the runner reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Item index started.
    Start(usize),
    /// Bytes of the current file.
    Bytes(u64),
    /// Item done: `Ok(true)` copied, `Ok(false)` skipped, `Err` failed
    /// (`FileError::Cancelled` when the copy was cancelled, #300).
    Done(usize, Result<bool, FileError>),
    /// Item written under another name: Keep both (#256).
    Wrote(usize, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(src_m: Option<i64>, dst: Option<(u64, Option<i64>)>) -> Item {
        Item {
            mtime: src_m,
            exists: dst,
            ..Default::default()
        }
    }

    #[test]
    fn decisions_for_existing_files() {
        assert!(item(None, None).should_copy(None), "new files always copy");
        let older = item(Some(10), Some((1, Some(20))));
        let newer = item(Some(30), Some((1, Some(20))));
        assert!(
            !older.should_copy(None),
            "undecided existing files are skipped"
        );
        assert!(older.should_copy(Some(Decision::Overwrite)));
        assert!(!older.should_copy(Some(Decision::Skip)));
        assert!(!older.should_copy(Some(Decision::NewerOnly)));
        assert!(newer.should_copy(Some(Decision::NewerOnly)));
        assert!(item(None, Some((1, None))).should_copy(Some(Decision::NewerOnly)));
    }
}

#[cfg(test)]
mod options_tests {
    use super::*;

    #[test]
    fn transfer_settings_text_mode_and_excludes() {
        assert!(glob("node_*", "node_modules"));
        assert!(glob("*.git", "repo.GIT"));
        assert!(glob("?ist", "dist"));
        assert!(!glob("dist", "distro"));
        let o = Options {
            mode: TransferMode::Default,
            newer_only: true,
            exclude: Options::parse_exclude("node_modules; .git, dist\n"),
            parallel: 5,
            verify: true,
        };
        assert_eq!(o.exclude, ["node_modules", ".git", "dist"]);
        assert_eq!(Options::from_setting(&o.to_setting()), o);
        assert_eq!(Options::from_setting(""), Options::default());
        // Saved before #256: three parts.
        let old = Options::from_setting("binary|1|dist");
        assert_eq!(
            (old.parallel(), old.verify, old.exclude.clone()),
            (3, false, vec!["dist".to_string()])
        );
        assert_eq!(
            Options::from_setting("text|0||99|1").parallel(),
            usize::from(MAX_PARALLEL)
        );
        assert!(o.excluded(".git") && !o.excluded("src"));
        assert!(o.text_for("deploy.sh", 10) && o.text_for("Dockerfile", 10));
        assert!(!o.text_for("photo.jpg", 10));
        assert!(!o.text_for("huge.log", MAX_TEXT + 1));
        let bin = Options {
            mode: TransferMode::Binary,
            ..Default::default()
        };
        assert!(!bin.text_for("a.txt", 1));
        let text = Options {
            mode: TransferMode::Text,
            ..Default::default()
        };
        assert!(text.text_for("noext", 1));
        assert_eq!(convert_eol(b"a\r\nb\nc", true).unwrap(), b"a\r\nb\r\nc");
        assert_eq!(convert_eol(b"a\r\nb\nc\r\n", false).unwrap(), b"a\nb\nc\n");
        assert_eq!(
            convert_eol(b"bin\0\n", false),
            None,
            "binary stays as it is"
        );
    }
}
