//! Transfers between a local folder and the other pane (the host over SFTP,
//! or this computer again for My Computer, #129): first a plan (folders
//! expanded, files that already exist found), then the copy with the user's
//! decisions for those files.

use super::error::FileError;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::sftp::{self, Attrs, Sftp};
use super::{Entry, Kind, list_local, local_join};

/// The right-hand pane of a file window: the host over SFTP, or this
/// computer ([`ThisComputer`], #129). "Upload" copies into it, "Download"
/// out of it.
pub trait Remote: Send {
    fn join(&self, dir: &str, name: &str) -> String;
    /// (size, mtime) when the path exists.
    fn exists(&mut self, path: &str) -> Option<(u64, Option<i64>)>;
    fn list(&mut self, dir: &str) -> Result<Vec<Entry>, String>;
    /// (size, mtime, permission bits) of a file.
    fn stat(&mut self, path: &str) -> Result<(u64, Option<i64>, Option<u32>), String>;
    fn mkdir(&mut self, path: &str) -> Result<(), String>;
    /// Write `src` to `path` (created or truncated).
    fn put(
        &mut self,
        src: &mut dyn Read,
        path: &str,
        perm: Option<u32>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String>;
    /// Read `path` into `dest`.
    fn get(
        &mut self,
        path: &str,
        dest: &mut dyn Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String>;
    /// Write `src` into `path` from byte `start` on, keeping what is
    /// before it (#256: a `.telepad-part` that goes on).
    fn put_at(
        &mut self,
        _src: &mut dyn Read,
        _path: &str,
        _start: u64,
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        Err("cannot go on with a partial file here".into())
    }
    /// Read `path` from byte `start` on (#256).
    fn get_from(
        &mut self,
        _path: &str,
        _start: u64,
        _dest: &mut dyn Write,
        _cancel: &AtomicBool,
        _progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        Err("cannot read from the middle of a file here".into())
    }
    /// Best effort: keep the source's time so "newer only" works next time.
    fn set_mtime(&mut self, path: &str, mtime: i64);
    fn remove(&mut self, path: &str) -> Result<(), String>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String>;
    /// Remove an empty folder (Synchronize's delete, #131).
    fn rmdir(&mut self, path: &str) -> Result<(), String>;
    /// What is at `path` itself, links not followed; `Ok(None)`: nothing (#254).
    fn probe(&mut self, path: &str) -> Result<Option<Found>, String>;
    /// Whether an item can be renamed from folder `a` into folder `b`: both
    /// on one file system. When that cannot be told, the rename is tried.
    fn same_fs(&mut self, a: &str, b: &str) -> bool;
    /// Last part of a path.
    fn name(&self, path: &str) -> String {
        path.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string()
    }
    /// Text files written here end lines with CRLF (Text mode, #131).
    fn crlf(&self) -> bool {
        false
    }
}

/// What [`Remote::probe`] saw.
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

impl Remote for Sftp {
    fn probe(&mut self, path: &str) -> Result<Option<Found>, String> {
        match self.lstat(path) {
            Ok(a) => Ok(Some(Found {
                dir: a.kind() == Kind::Dir,
                link: a.kind() == Kind::Link,
                size: a.size.unwrap_or(0),
                mtime: a.mtime.map(i64::from),
                perm: a.perm.map(|p| p & 0o7777),
            })),
            Err(e) if e.starts_with("No such file") => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }
    fn same_fs(&mut self, a: &str, b: &str) -> bool {
        match (self.fs_id(a), self.fs_id(b)) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
    fn join(&self, dir: &str, name: &str) -> String {
        sftp::join(dir, name)
    }
    fn exists(&mut self, path: &str) -> Option<(u64, Option<i64>)> {
        remote_exists(self, path)
    }
    fn list(&mut self, dir: &str) -> Result<Vec<Entry>, String> {
        Sftp::list(self, dir)
    }
    fn stat(&mut self, path: &str) -> Result<(u64, Option<i64>, Option<u32>), String> {
        let a = Sftp::stat(self, path)?;
        Ok((
            a.size.unwrap_or(0),
            a.mtime.map(i64::from),
            a.perm.map(|p| p & 0o7777),
        ))
    }
    fn mkdir(&mut self, path: &str) -> Result<(), String> {
        Sftp::mkdir(self, path, None)
    }
    fn put(
        &mut self,
        src: &mut dyn Read,
        path: &str,
        perm: Option<u32>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        self.upload(src, path, perm, cancel, progress).map(|_| ())
    }
    fn get(
        &mut self,
        path: &str,
        dest: &mut dyn Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        self.download(path, dest, cancel, progress).map(|_| ())
    }
    fn put_at(
        &mut self,
        src: &mut dyn Read,
        path: &str,
        start: u64,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        self.upload_at(src, path, start, cancel, progress)
            .map(|_| ())
    }
    fn get_from(
        &mut self,
        path: &str,
        start: u64,
        dest: &mut dyn Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        self.download_from(path, start, dest, cancel, progress)
            .map(|_| ())
    }
    fn set_mtime(&mut self, path: &str, m: i64) {
        let _ = self.setstat(
            path,
            Attrs {
                atime: Some(m as u32),
                mtime: Some(m as u32),
                ..Default::default()
            },
        );
    }
    fn remove(&mut self, path: &str) -> Result<(), String> {
        Sftp::remove(self, path)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        Sftp::rename(self, from, to)
    }
    fn rmdir(&mut self, path: &str) -> Result<(), String> {
        Sftp::rmdir(self, path)
    }
}

/// This computer as the right-hand pane (My Computer, #129).
#[derive(Debug, Default, Clone, Copy)]
pub struct ThisComputer;

/// Copy `src` to `dest` in chunks, reporting bytes and stopping on cancel.
fn pump(
    src: &mut dyn Read,
    dest: &mut dyn Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let n = src.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        dest.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        progress(n as u64);
    }
}

impl Remote for ThisComputer {
    fn probe(&mut self, path: &str) -> Result<Option<Found>, String> {
        match std::fs::symlink_metadata(path) {
            Ok(m) => Ok(Some(Found {
                dir: m.is_dir(),
                link: m.file_type().is_symlink(),
                size: m.len(),
                mtime: mtime_of(&m),
                perm: super::unix_mode(&m),
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }
    #[cfg(unix)]
    fn same_fs(&mut self, a: &str, b: &str) -> bool {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => true,
        }
    }
    /// The drive (or share) of the real folders: a junction can lead to
    /// another drive.
    #[cfg(not(unix))]
    fn same_fs(&mut self, a: &str, b: &str) -> bool {
        let drive = |p: &str| {
            let p = std::fs::canonicalize(p).ok()?;
            let c = p.components().next()?;
            Some(c.as_os_str().to_string_lossy().to_lowercase())
        };
        match (drive(a), drive(b)) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
    fn name(&self, path: &str) -> String {
        Path::new(path)
            .file_name()
            .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
    }
    fn join(&self, dir: &str, name: &str) -> String {
        local_join(dir, name)
    }
    fn exists(&mut self, path: &str) -> Option<(u64, Option<i64>)> {
        local_exists(path)
    }
    fn list(&mut self, dir: &str) -> Result<Vec<Entry>, String> {
        list_local(dir)
    }
    fn stat(&mut self, path: &str) -> Result<(u64, Option<i64>, Option<u32>), String> {
        let m = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
        Ok((m.len(), mtime_of(&m), local_mode(&m)))
    }
    fn mkdir(&mut self, path: &str) -> Result<(), String> {
        std::fs::create_dir(path).map_err(|e| format!("{path}: {e}"))
    }
    fn put(
        &mut self,
        src: &mut dyn Read,
        path: &str,
        _perm: Option<u32>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        let mut f = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
        pump(src, &mut f, cancel, progress)
    }
    fn get(
        &mut self,
        path: &str,
        dest: &mut dyn Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        pump(&mut f, dest, cancel, progress)
    }
    fn put_at(
        &mut self,
        src: &mut dyn Read,
        path: &str,
        start: u64,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        use std::io::Seek;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        f.set_len(start).map_err(|e| format!("{path}: {e}"))?;
        f.seek(std::io::SeekFrom::Start(start))
            .map_err(|e| format!("{path}: {e}"))?;
        pump(src, &mut f, cancel, progress)
    }
    fn get_from(
        &mut self,
        path: &str,
        start: u64,
        dest: &mut dyn Write,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        use std::io::Seek;
        let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        f.seek(std::io::SeekFrom::Start(start))
            .map_err(|e| format!("{path}: {e}"))?;
        pump(&mut f, dest, cancel, progress)
    }
    fn set_mtime(&mut self, path: &str, m: i64) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(m.max(0) as u64),
            );
        }
    }
    fn remove(&mut self, path: &str) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| format!("{path}: {e}"))
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(from, to).map_err(|e| format!("{to}: {e}"))
    }
    fn rmdir(&mut self, path: &str) -> Result<(), String> {
        std::fs::remove_dir(path).map_err(|e| format!("{path}: {e}"))
    }
    fn crlf(&self) -> bool {
        cfg!(windows)
    }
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
/// Files below this go in parallel; larger ones one after the other.
pub const SMALL: u64 = 1024 * 1024;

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

fn mtime_of(m: &std::fs::Metadata) -> Option<i64> {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// Most items one transfer may plan (keeps a mistaken `/` drag in check).
pub const MAX_ITEMS: usize = 100_000;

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

/// `name (2).ext`, `name (3).ext`, … for `path`: the first that `taken`
/// does not know.
pub fn free_name(path: &str, taken: &mut dyn FnMut(&str) -> bool) -> String {
    let cut = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir, name) = path.split_at(cut);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (2..)
        .map(|n| format!("{dir}{stem} ({n}){ext}"))
        .find(|p| !taken(p))
        .unwrap_or_else(|| path.to_string())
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

fn name_of(path: &str) -> String {
    let p = path.trim_end_matches(['/', '\\']);
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
}

fn remote_exists(s: &mut Sftp, path: &str) -> Option<(u64, Option<i64>)> {
    s.stat(path)
        .ok()
        .map(|a| (a.size.unwrap_or(0), a.mtime.map(i64::from)))
}

fn local_exists(path: &str) -> Option<(u64, Option<i64>)> {
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.len(), mtime_of(&m)))
}

/// Expand `sources` (folders recursively) into items copied into `dest_dir`.
/// Folders in `opts.exclude` are left out, also inside copied folders.
pub fn plan(
    s: &mut dyn Remote,
    dir: Direction,
    sources: &[Source],
    dest_dir: &str,
    opts: &Options,
    cancel: &AtomicBool,
) -> Result<Vec<Item>, FileError> {
    let mut out = Vec::new();
    for (src, is_dir) in sources {
        let name = name_of(src);
        let dst = match dir {
            Direction::Upload => s.join(dest_dir, &name),
            Direction::Download => local_join(dest_dir, &name),
        };
        walk(s, dir, src, &dst, &name, *is_dir, opts, &mut out, cancel)
            .map_err(|e| FileError::after(cancel, e))?;
    }
    Ok(out)
}

/// Items for one source (file or folder) copied to `dst`, as [`plan`] makes
/// them; Synchronize (#131) uses it for what one side lacks.
#[allow(clippy::too_many_arguments)]
pub fn plan_one(
    s: &mut dyn Remote,
    dir: Direction,
    src: &str,
    dst: &str,
    label: &str,
    is_dir: bool,
    opts: &Options,
    out: &mut Vec<Item>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    walk(s, dir, src, dst, label, is_dir, opts, out, cancel)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    s: &mut dyn Remote,
    dir: Direction,
    src: &str,
    dst: &str,
    label: &str,
    is_dir: bool,
    opts: &Options,
    out: &mut Vec<Item>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if is_dir && opts.excluded(&name_of(src)) {
        return Ok(());
    }
    if out.len() >= MAX_ITEMS {
        return Err(format!(
            "More than {MAX_ITEMS} files and folders; copy a smaller folder"
        ));
    }
    let exists = match dir {
        Direction::Upload => s.exists(dst),
        Direction::Download => local_exists(dst),
    };
    if is_dir {
        out.push(Item {
            src: src.into(),
            dst: dst.into(),
            label: format!("{label}/"),
            is_dir: true,
            exists,
            ..Default::default()
        });
        let children: Vec<(String, bool)> = match dir {
            Direction::Upload => list_local(src)?
                .into_iter()
                .filter(|e| e.kind != Kind::Link || e.link_dir || e.size > 0)
                .map(|e| (e.name.clone(), e.is_dir() && e.kind != Kind::Link))
                .collect(),
            Direction::Download => s
                .list(src)?
                .into_iter()
                // Links to folders are not followed (no loops); file links are copied as files.
                .filter(|e| !(e.kind == Kind::Link && e.link_dir))
                .map(|e| (e.name.clone(), e.kind == Kind::Dir))
                .collect(),
        };
        for (n, d) in children {
            let (cs, cd) = match dir {
                Direction::Upload => (local_join(src, &n), s.join(dst, &n)),
                Direction::Download => (s.join(src, &n), local_join(dst, &n)),
            };
            walk(
                s,
                dir,
                &cs,
                &cd,
                &format!("{label}/{n}"),
                d,
                opts,
                out,
                cancel,
            )?;
        }
        return Ok(());
    }
    let (size, mtime, perm) = match dir {
        Direction::Upload => {
            let m = std::fs::metadata(src).map_err(|e| format!("{src}: {e}"))?;
            (m.len(), mtime_of(&m), local_mode(&m))
        }
        Direction::Download => s.stat(src)?,
    };
    let part = format!("{dst}.telepad-part");
    let part = match dir {
        Direction::Upload => s.exists(&part),
        Direction::Download => local_exists(&part),
    }
    .map(|p| p.0)
    .filter(|&n| n > 0 && n < size);
    out.push(Item {
        src: src.into(),
        dst: dst.into(),
        label: label.into(),
        is_dir: false,
        size,
        mtime,
        perm,
        exists,
        part,
        ..Default::default()
    });
    Ok(())
}

#[cfg(unix)]
fn local_mode(m: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(m.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn local_mode(_: &std::fs::Metadata) -> Option<u32> {
    None
}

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

/// Copy the planned items in order; a failed item does not stop the rest.
/// Returns (copied, skipped, failed).
pub fn run(
    s: &mut dyn Remote,
    dir: Direction,
    items: &[Item],
    decisions: &HashMap<usize, Decision>,
    opts: &Options,
    cancel: &AtomicBool,
    events: &mut dyn FnMut(Event),
) -> (usize, usize, usize) {
    let no = AtomicBool::new(false);
    let ctl = Control { cancel, pause: &no };
    run_many(s, None, dir, items, decisions, opts, &ctl, events)
}

/// Stop and pause of a running transfer (#256).
pub struct Control<'a> {
    pub cancel: &'a AtomicBool,
    /// While set, a copy waits between chunks and goes on where it stopped.
    pub pause: &'a AtomicBool,
}

impl Control<'_> {
    /// Waits while paused; false when cancelled.
    fn wait(&self) -> bool {
        while self.pause.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !self.cancel.load(Ordering::Relaxed)
    }
}

/// Opens one more connection to the side items are copied to / from.
pub type Opener<'a> = &'a (dyn Fn() -> Result<Box<dyn Remote>, String> + Sync);

/// [`run`] with pause, and small files over up to `opts.parallel()`
/// connections when `open` can make more (#256). Folders first, in order;
/// files below [`SMALL`] are shared out, larger ones go one after the
/// other on `s`.
#[allow(clippy::too_many_arguments)]
pub fn run_many(
    s: &mut dyn Remote,
    open: Option<Opener<'_>>,
    dir: Direction,
    items: &[Item],
    decisions: &HashMap<usize, Decision>,
    opts: &Options,
    ctl: &Control<'_>,
    events: &mut dyn FnMut(Event),
) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    let mut count = |r: &Result<bool, FileError>| match r {
        Ok(true) => counts.0 += 1,
        Ok(false) => counts.1 += 1,
        Err(_) => counts.2 += 1,
    };
    // Folders first: a file's folder is there before it is written.
    for (i, it) in items.iter().enumerate().filter(|(_, it)| it.is_dir) {
        if !ctl.wait() {
            return counts;
        }
        events(Event::Start(i));
        let r = match dir {
            Direction::Upload if it.exists.is_some() => Ok(false),
            Direction::Upload => s.mkdir(&it.dst).map(|()| true),
            Direction::Download => std::fs::create_dir_all(&it.dst)
                .map(|()| it.exists.is_none())
                .map_err(|e| e.to_string()),
        }
        .map_err(|e| FileError::after(ctl.cancel, e));
        count(&r);
        events(Event::Done(i, r));
    }
    let files: Vec<usize> = (0..items.len()).filter(|&i| !items[i].is_dir).collect();
    let (small, large): (Vec<usize>, Vec<usize>) =
        files.into_iter().partition(|&i| items[i].size < SMALL);
    let extra = match open {
        Some(_) if small.len() > 1 => {
            (opts.parallel().min(small.len()) - 1).min(MAX_PARALLEL as usize)
        }
        _ => 0,
    };
    let one = |s: &mut dyn Remote, i: usize, send: &mut dyn FnMut(Event)| {
        let it = &items[i];
        let d = decisions.get(&i).copied();
        let r = if !it.should_copy(d) {
            Ok(false)
        } else {
            copy_file(s, dir, it, d, opts, ctl, send)
                .map(|dst| {
                    if dst != it.dst {
                        send(Event::Wrote(i, dst));
                    }
                    true
                })
                .map_err(|e| FileError::after(ctl.cancel, e))
        };
        send(Event::Done(i, r));
    };
    if extra == 0 {
        for i in large.into_iter().chain(small) {
            if !ctl.wait() {
                break;
            }
            events(Event::Start(i));
            let mut last = None;
            one(s, i, &mut |e| {
                if let Event::Done(_, r) = &e {
                    last = Some(r.clone());
                }
                events(e)
            });
            if let Some(r) = last {
                count(&r);
            }
        }
        return counts;
    }
    // Small files shared out; this connection takes the large ones first.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<Event>();
    std::thread::scope(|sc| {
        let small = &small;
        let next = &next;
        let take = move || small.get(next.fetch_add(1, Ordering::Relaxed)).copied();
        for _ in 0..extra {
            let tx = tx.clone();
            let open = open.expect("extra connections need an opener");
            sc.spawn(move || {
                let Ok(mut c) = open() else {
                    return;
                };
                while let Some(i) = take() {
                    if !ctl.wait() {
                        break;
                    }
                    let _ = tx.send(Event::Start(i));
                    one(c.as_mut(), i, &mut |e| {
                        let _ = tx.send(e);
                    });
                }
            });
        }
        let tx0 = tx.clone();
        let large = &large;
        sc.spawn(move || {
            for &i in large.iter() {
                if !ctl.wait() {
                    return;
                }
                let _ = tx0.send(Event::Start(i));
                one(s, i, &mut |e| {
                    let _ = tx0.send(e);
                });
            }
            while let Some(i) = take() {
                if !ctl.wait() {
                    break;
                }
                let _ = tx0.send(Event::Start(i));
                one(s, i, &mut |e| {
                    let _ = tx0.send(e);
                });
            }
        });
        drop(tx);
        for e in rx {
            if let Event::Done(_, r) = &e {
                count(r);
            }
            events(e);
        }
    });
    counts
}

#[allow(clippy::too_many_arguments)]
fn copy_file(
    s: &mut dyn Remote,
    dir: Direction,
    it: &Item,
    decision: Option<Decision>,
    opts: &Options,
    ctl: &Control<'_>,
    events: &mut dyn FnMut(Event),
) -> Result<String, String> {
    let cancel = ctl.cancel;
    let mut progress = |n: u64| {
        events(Event::Bytes(n));
        ctl.wait();
    };
    let text = opts.text_for(&name_of(&it.src), it.size);
    // Keep both: a free name beside the one there (#256).
    let keep = it.exists.is_some() && decision == Some(Decision::KeepBoth);
    let dst = if keep {
        match dir {
            Direction::Upload => free_name(&it.dst, &mut |p| s.exists(p).is_some()),
            Direction::Download => free_name(&it.dst, &mut |p| Path::new(p).exists()),
        }
    } else {
        it.dst.clone()
    };
    let replace = it.exists.is_some() && !keep;
    // An earlier attempt's part goes on (only binary: text is converted).
    let from = it.part.filter(|_| it.resume && !text && !keep).unwrap_or(0);
    let part = format!("{dst}.telepad-part");
    let result = match dir {
        Direction::Upload => (|| {
            let mut f = std::fs::File::open(&it.src).map_err(|e| format!("{}: {e}", it.src))?;
            // Upload next to the target, then rename: a cancelled or failed
            // upload never leaves half a file in place of a good one.
            if text {
                let mut bytes = Vec::new();
                f.read_to_end(&mut bytes)
                    .map_err(|e| format!("{}: {e}", it.src))?;
                let bytes = convert_eol(&bytes, s.crlf()).unwrap_or(bytes);
                s.put(&mut bytes.as_slice(), &part, it.perm, cancel, &mut progress)?;
            } else if from > 0 {
                use std::io::Seek;
                f.seek(std::io::SeekFrom::Start(from))
                    .map_err(|e| format!("{}: {e}", it.src))?;
                progress(from);
                s.put_at(&mut f, &part, from, cancel, &mut progress)?;
            } else {
                s.put(&mut f, &part, it.perm, cancel, &mut progress)?;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_string());
            }
            if let Some(m) = it.mtime {
                s.set_mtime(&part, m);
            }
            if replace {
                s.remove(&dst)?;
            }
            s.rename(&part, &dst)
        })(),
        Direction::Download => (|| {
            // Write next to the target, then rename: a failed copy never
            // leaves half a file in place of a good one.
            let mut f = if from > 0 {
                use std::io::Seek;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&part)
                    .map_err(|e| format!("{dst}: {e}"))?;
                f.set_len(from).map_err(|e| format!("{dst}: {e}"))?;
                f.seek(std::io::SeekFrom::Start(from))
                    .map_err(|e| format!("{dst}: {e}"))?;
                f
            } else {
                std::fs::File::create(&part).map_err(|e| format!("{dst}: {e}"))?
            };
            if text {
                let mut bytes = Vec::new();
                s.get(&it.src, &mut bytes, cancel, &mut progress)?;
                let bytes = convert_eol(&bytes, cfg!(windows)).unwrap_or(bytes);
                f.write_all(&bytes).map_err(|e| format!("{dst}: {e}"))?;
            } else if from > 0 {
                progress(from);
                s.get_from(&it.src, from, &mut f, cancel, &mut progress)?;
            } else {
                s.get(&it.src, &mut f, cancel, &mut progress)?;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_string());
            }
            if let Some(m) = it.mtime {
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(m.max(0) as u64);
                let _ = f.set_modified(t);
            }
            drop(f);
            if replace && Path::new(&dst).exists() {
                std::fs::remove_file(&dst).map_err(|e| format!("{dst}: {e}"))?;
            }
            std::fs::rename(&part, &dst).map_err(|e| format!("{dst}: {e}"))
        })(),
    };
    // A failed copy keeps its part for Retry (#256); a cancelled one, or a
    // text copy (converted, not continued), does not.
    if result.is_err() && (cancel.load(Ordering::Relaxed) || text) {
        match dir {
            Direction::Upload => {
                let _ = s.remove(&part);
            }
            Direction::Download => {
                let _ = std::fs::remove_file(&part);
            }
        }
    }
    result.map(|()| dst)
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

    #[test]
    fn copies_between_two_folders_of_this_computer() {
        // #129: My Computer's file window has this computer on both sides.
        let root = std::env::temp_dir().join(format!("telepad-xfer-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("site/css")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("site/index.html"), "<h1>hi</h1>").unwrap();
        std::fs::write(a.join("site/css/x.css"), "p{}").unwrap();
        std::fs::write(b.join("old.txt"), "keep").unwrap();
        let src = a.join("site").display().to_string();
        let dest = b.display().to_string();
        let no = AtomicBool::new(false);
        let mut fs = ThisComputer;
        let opts = Options::default();
        let items = plan(
            &mut fs,
            Direction::Upload,
            &[(src, true)],
            &dest,
            &opts,
            &no,
        )
        .unwrap();
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"site/") && labels.contains(&"site/css/x.css"));
        let (copied, skipped, failed) = run(
            &mut fs,
            Direction::Upload,
            &items,
            &HashMap::new(),
            &opts,
            &no,
            &mut |_| {},
        );
        assert_eq!((copied, skipped, failed), (items.len(), 0, 0));
        assert_eq!(
            std::fs::read_to_string(b.join("site/css/x.css")).unwrap(),
            "p{}"
        );
        assert_eq!(std::fs::read_to_string(b.join("old.txt")).unwrap(), "keep");
        // Copying again finds every file and skips them without a decision.
        let again = plan(
            &mut fs,
            Direction::Upload,
            &[(a.join("site").display().to_string(), true)],
            &dest,
            &opts,
            &no,
        )
        .unwrap();
        assert!(
            again
                .iter()
                .filter(|i| !i.is_dir)
                .all(|i| i.exists.is_some())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn names_of_local_and_remote_paths() {
        assert_eq!(name_of("/srv/www/"), "www");
        assert_eq!(name_of("C:\\Users\\me\\site"), "site");
        assert_eq!(name_of("a b.txt"), "a b.txt");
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

    #[test]
    fn text_mode_converts_line_endings_between_folders() {
        let root = std::env::temp_dir().join(format!("telepad-xfer-text-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("out")).unwrap();
        std::fs::write(root.join("a.conf"), b"x=1\r\ny=2\r\n").unwrap();
        let no = AtomicBool::new(false);
        let opts = Options::default();
        let mut fs = ThisComputer;
        let items = plan(
            &mut fs,
            Direction::Upload,
            &[(root.join("a.conf").display().to_string(), false)],
            &root.join("out").display().to_string(),
            &opts,
            &no,
        )
        .unwrap();
        run(
            &mut fs,
            Direction::Upload,
            &items,
            &HashMap::new(),
            &opts,
            &no,
            &mut |_| {},
        );
        let want: &[u8] = if cfg!(windows) {
            b"x=1\r\ny=2\r\n"
        } else {
            b"x=1\ny=2\n"
        };
        assert_eq!(
            std::fs::read(root.join("out").join("a.conf")).unwrap(),
            want
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    fn root(tag: &str) -> std::path::PathBuf {
        let r = std::env::temp_dir().join(format!("telepad-q-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("a")).unwrap();
        std::fs::create_dir_all(r.join("b")).unwrap();
        r
    }

    #[test]
    fn keep_both_names() {
        let mut taken = |p: &str| ["/d/a (2).txt"].contains(&p);
        assert_eq!(free_name("/d/a.txt", &mut taken), "/d/a (3).txt");
        assert_eq!(
            free_name("C:\\d\\Makefile", &mut |_| false),
            "C:\\d\\Makefile (2)"
        );
        assert_eq!(free_name(".bashrc", &mut |_| false), ".bashrc (2)");
        assert_eq!(free_name("x.tar.gz", &mut |_| false), "x.tar (2).gz");
    }

    #[test]
    fn small_files_go_over_several_connections_and_keep_both_copies() {
        let r = root("par");
        std::fs::create_dir_all(r.join("a/site/deep")).unwrap();
        for i in 0..40 {
            std::fs::write(r.join(format!("a/site/f{i}.bin")), vec![i as u8; 100 + i]).unwrap();
        }
        std::fs::write(
            r.join("a/site/deep/big.bin"),
            vec![1u8; SMALL as usize + 10],
        )
        .unwrap();
        std::fs::create_dir_all(r.join("b/site")).unwrap();
        std::fs::write(r.join("b/site/f0.bin"), b"old").unwrap();
        let no = AtomicBool::new(false);
        let opts = Options {
            parallel: 4,
            ..Default::default()
        };
        let src = r.join("a/site").display().to_string();
        let items = plan(
            &mut ThisComputer,
            Direction::Upload,
            &[(src, true)],
            &r.join("b").display().to_string(),
            &opts,
            &no,
        )
        .unwrap();
        let f0 = items
            .iter()
            .position(|it| it.label == "site/f0.bin")
            .unwrap();
        let decisions: HashMap<usize, Decision> = [(f0, Decision::KeepBoth)].into();
        let opened = std::sync::atomic::AtomicUsize::new(0);
        let open = || -> Result<Box<dyn Remote>, String> {
            opened.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(ThisComputer))
        };
        let ctl = Control {
            cancel: &no,
            pause: &no,
        };
        let mut done = vec![];
        let (copied, skipped, failed) = run_many(
            &mut ThisComputer,
            Some(&open),
            Direction::Upload,
            &items,
            &decisions,
            &opts,
            &ctl,
            &mut |e| {
                if let Event::Done(i, _) = e {
                    done.push(i);
                }
            },
        );
        assert_eq!(
            (copied, skipped, failed),
            (42, 1, 0),
            "41 files, deep/; site/ was there"
        );
        assert_eq!(opened.load(Ordering::Relaxed), 3, "three more connections");
        done.sort();
        assert_eq!(
            done,
            (0..items.len()).collect::<Vec<_>>(),
            "every item reported once"
        );
        assert_eq!(
            std::fs::read(r.join("b/site/f0.bin")).unwrap(),
            b"old",
            "kept"
        );
        assert_eq!(
            std::fs::read(r.join("b/site/f0 (2).bin")).unwrap().len(),
            100
        );
        assert_eq!(std::fs::read(r.join("b/site/f39.bin")).unwrap().len(), 139);
        assert_eq!(
            std::fs::metadata(r.join("b/site/deep/big.bin"))
                .unwrap()
                .len(),
            SMALL + 10
        );
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_part_goes_on_where_it_stopped_and_pause_waits() {
        let r = root("resume");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(r.join("a/big.bin"), &data).unwrap();
        // An earlier attempt left the first 100 000 bytes.
        std::fs::write(r.join("b/big.bin.telepad-part"), &data[..100_000]).unwrap();
        let no = AtomicBool::new(false);
        let opts = Options::default();
        let src = r.join("a/big.bin").display().to_string();
        let mut items = plan(
            &mut ThisComputer,
            Direction::Upload,
            &[(src, false)],
            &r.join("b").display().to_string(),
            &opts,
            &no,
        )
        .unwrap();
        assert_eq!(items[0].part, Some(100_000));
        items[0].resume = true;
        let pause = AtomicBool::new(true);
        let ctl = Control {
            cancel: &no,
            pause: &pause,
        };
        let mut bytes = 0;
        let t = std::time::Instant::now();
        std::thread::scope(|sc| {
            sc.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                pause.store(false, Ordering::Relaxed);
            });
            run_many(
                &mut ThisComputer,
                None,
                Direction::Upload,
                &items,
                &HashMap::new(),
                &opts,
                &ctl,
                &mut |e| {
                    if let Event::Bytes(n) = e {
                        bytes += n;
                    }
                },
            );
        });
        assert!(t.elapsed().as_millis() >= 300, "it waited while paused");
        assert_eq!(std::fs::read(r.join("b/big.bin")).unwrap(), data);
        assert_eq!(bytes, 300_000, "the part counts as done");
        // Without resume the part starts again.
        std::fs::write(r.join("b/big.bin.telepad-part"), b"stale bytes").unwrap();
        std::fs::remove_file(r.join("b/big.bin")).unwrap();
        items[0].resume = false;
        items[0].exists = None;
        run(
            &mut ThisComputer,
            Direction::Upload,
            &items,
            &HashMap::new(),
            &opts,
            &no,
            &mut |_| {},
        );
        assert_eq!(std::fs::read(r.join("b/big.bin")).unwrap(), data);
        std::fs::remove_dir_all(&r).unwrap();
    }
}
