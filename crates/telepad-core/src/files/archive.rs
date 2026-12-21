//! Archives (#258): zip, tar and tar.gz, recognised by content. An archive
//! is always read from a file on this computer (one on a host is copied
//! here over SFTP first); extraction and compression go through
//! [`Remote`], so they reach either computer with the transfer rules:
//! `.telepad-part`, never a link followed or created. Extraction refuses
//! absolute paths, `..`, links leading outside, device files, names this
//! side cannot store, and stops zip bombs by size and ratio.

use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use flate2::read::GzDecoder;

use super::transfer::Remote;
use super::{Entry, Kind};

/// The most an archive may unpack to.
pub const MAX_TOTAL: u64 = 64 * 1024 * 1024 * 1024;
/// Unpacked / packed above this (for entries over 1 MiB) is a zip bomb.
pub const MAX_RATIO: u64 = 1000;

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

/// By name, to choose what a double-click does; the content decides.
pub fn looks_like(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".zip", ".tar", ".tgz", ".tar.gz"]
        .iter()
        .any(|e| n.ends_with(e))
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

fn tar_checksum_ok(h: &[u8]) -> bool {
    if h.len() < 512 || h[..512].iter().all(|&b| b == 0) {
        return false;
    }
    let want: u32 = {
        let f = &h[148..156];
        let t: String = f
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect();
        match u32::from_str_radix(t.trim(), 8) {
            Ok(v) => v,
            Err(_) => return false,
        }
    };
    let sum: u32 = h[..512]
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                u32::from(b)
            }
        })
        .sum();
    sum == want
}

/// What `head` (the first bytes, at least 512 when the file has them) is.
fn detect_head(head: &[u8], file: &Path) -> Option<Format> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Some(Format::Zip);
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let mut block = vec![0u8; 512];
        let f = File::open(file).ok()?;
        let mut gz = GzDecoder::new(BufReader::new(f));
        gz.read_exact(&mut block).ok()?;
        return tar_checksum_ok(&block).then_some(Format::TarGz);
    }
    tar_checksum_ok(head).then_some(Format::Tar)
}

/// The format of a file of this computer, by its content.
pub fn detect(file: &Path) -> Result<Format, String> {
    let mut head = Vec::new();
    File::open(file)
        .and_then(|f| f.take(512).read_to_end(&mut head))
        .map_err(|e| e.to_string())?;
    detect_head(&head, file).ok_or_else(|| "Not a zip, tar or tar.gz archive".to_string())
}

fn clean(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_string()
}

/// Civil date of Unix days (proleptic Gregorian).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn unix_days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn zip_time(t: zip::DateTime) -> i64 {
    unix_days(
        i64::from(t.year()),
        u32::from(t.month()),
        u32::from(t.day()),
    ) * 86_400
        + i64::from(t.hour()) * 3600
        + i64::from(t.minute()) * 60
        + i64::from(t.second())
}

fn to_zip_time(secs: i64) -> Option<zip::DateTime> {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    zip::DateTime::from_date_and_time(
        u16::try_from(y).ok()?,
        m as u8,
        d as u8,
        (s / 3600) as u8,
        (s % 3600 / 60) as u8,
        (s % 60) as u8,
    )
    .ok()
}

fn tar_reader(file: &Path, format: Format) -> Result<tar::Archive<Box<dyn Read>>, String> {
    let f = BufReader::new(File::open(file).map_err(|e| e.to_string())?);
    let r: Box<dyn Read> = match format {
        Format::TarGz => Box::new(GzDecoder::new(f)),
        _ => Box::new(f),
    };
    Ok(tar::Archive::new(r))
}

fn tar_item(e: &tar::Entry<'_, Box<dyn Read>>) -> Item {
    use tar::EntryType as T;
    let h = e.header();
    let path = clean(&String::from_utf8_lossy(&e.path_bytes()));
    let link = || {
        e.link_name_bytes()
            .map(|l| String::from_utf8_lossy(&l).into_owned())
            .unwrap_or_default()
    };
    let kind = match h.entry_type() {
        T::Regular | T::Continuous | T::GNUSparse => ItemKind::File,
        T::Directory => ItemKind::Dir,
        T::Symlink | T::Link => ItemKind::Link(link()),
        _ => ItemKind::Other,
    };
    Item {
        path,
        size: if kind == ItemKind::File {
            h.size().unwrap_or(0)
        } else {
            0
        },
        kind,
        packed: None,
        mtime: h.mtime().ok().map(|t| t as i64),
        encrypted: false,
    }
}

/// Every entry of an archive of this computer, `progress(items)` on the way.
pub fn index(
    file: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Index, String> {
    let format = detect(file)?;
    let file_size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    let mut items = Vec::new();
    match format {
        Format::Zip => {
            let f = File::open(file).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| e.to_string())?;
            for i in 0..z.len() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
                let path = clean(&f.name().map_err(|e| e.to_string())?);
                let kind = if f.is_dir() {
                    ItemKind::Dir
                } else if f.is_symlink() {
                    ItemKind::Link(String::new())
                } else {
                    ItemKind::File
                };
                items.push(Item {
                    path,
                    size: if kind == ItemKind::File { f.size() } else { 0 },
                    packed: Some(f.compressed_size()),
                    mtime: f.last_modified().map(zip_time),
                    encrypted: f.encrypted(),
                    kind,
                });
            }
        }
        Format::Tar | Format::TarGz => {
            let mut a = tar_reader(file, format)?;
            for e in a.entries().map_err(|e| e.to_string())? {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let e = e.map_err(|e| format!("damaged archive: {e}"))?;
                items.push(tar_item(&e));
                if items.len() % 500 == 0 {
                    progress(items.len() as u64);
                }
            }
        }
    }
    Ok(Index {
        format,
        items,
        file_size,
    })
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

/// The parts of a stored path, or why it may not be written: absolute,
/// `..`, a drive.
pub fn safe_parts(path: &str) -> Result<Vec<String>, String> {
    let p = path.replace('\\', "/");
    if p.starts_with('/') {
        return Err("absolute path".into());
    }
    let parts: Vec<String> = p
        .split('/')
        .filter(|x| !x.is_empty() && *x != ".")
        .map(str::to_string)
        .collect();
    if parts.iter().any(|x| x == "..") {
        return Err("path with ..".into());
    }
    if parts
        .first()
        .is_some_and(|x| x.len() >= 2 && x.as_bytes()[1] == b':')
    {
        return Err("path with a drive".into());
    }
    if parts.is_empty() {
        return Err("empty name".into());
    }
    Ok(parts)
}

/// Whether link `target` of item `parts` stays inside the folder extracted to.
fn link_inside(parts: &[String], target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains(':') {
        return false;
    }
    let mut depth = parts.len() as i64 - 1;
    for x in target.replace('\\', "/").split('/') {
        match x {
            "" | "." => {}
            ".." => depth -= 1,
            _ => depth += 1,
        }
        if depth < 0 {
            return false;
        }
    }
    true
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

/// Plan extracting `picked` (paths of the folder `inside`: files, or
/// folders with everything in them; empty = everything there) into a
/// folder; the paths below `inside` are kept. `local`: written on this
/// computer (its name rules).
pub fn plan(ix: &Index, inside: &str, picked: &[String], local: bool) -> Result<Plan, String> {
    let base = inside.trim_matches('/');
    let under = |p: &str| -> Option<String> {
        let p = p.trim_start_matches("./");
        let rest = if base.is_empty() {
            p
        } else {
            p.strip_prefix(base)?.strip_prefix('/')?
        };
        let first = rest.split('/').next().unwrap_or("");
        (picked.is_empty() || picked.iter().any(|x| x == first)).then(|| rest.to_string())
    };
    let mut plan = Plan::default();
    let mut dirs = std::collections::BTreeSet::new();
    for (i, it) in ix.items.iter().enumerate() {
        let Some(rest) = under(&it.path) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        let parts = match safe_parts(&rest).and_then(|p| {
            for x in &p {
                super::ops::check_name(x, local)
                    .map_err(|e| format!("name not allowed here: {e}"))?;
            }
            Ok(p)
        }) {
            Ok(p) => p,
            Err(why) => {
                plan.refused.push((it.path.clone(), why));
                continue;
            }
        };
        for k in 1..parts.len() {
            dirs.insert(parts[..k].join("/"));
        }
        match &it.kind {
            ItemKind::Dir => {
                dirs.insert(parts.join("/"));
            }
            ItemKind::Other => plan
                .refused
                .push((it.path.clone(), "device file, pipe or socket".into())),
            ItemKind::Link(t) => {
                let why = if link_inside(&parts, t) {
                    "link: Telepad does not create links"
                } else {
                    "link that leads outside the folder"
                };
                plan.refused.push((it.path.clone(), why.into()));
            }
            ItemKind::File => {
                if let Some(packed) = it.packed
                    && it.size > 1024 * 1024
                    && it.size / packed.max(1) > MAX_RATIO
                {
                    plan.refused.push((
                        it.path.clone(),
                        format!("compressed more than {MAX_RATIO}:1 (zip bomb?)"),
                    ));
                    continue;
                }
                plan.encrypted |= it.encrypted;
                plan.bytes += it.size;
                plan.files.push(Planned {
                    index: i,
                    rel: parts.join("/"),
                    size: it.size,
                    mtime: it.mtime,
                });
            }
        }
    }
    if plan.bytes > MAX_TOTAL {
        return Err(format!(
            "It would unpack to {} GiB, more than the {} GiB allowed",
            plan.bytes >> 30,
            MAX_TOTAL >> 30
        ));
    }
    if ix.format != Format::Zip
        && plan.bytes > 100 * 1024 * 1024
        && plan.bytes / ix.file_size.max(1) > MAX_RATIO
    {
        return Err(format!(
            "It would unpack to more than {MAX_RATIO} times its size (zip bomb?)"
        ));
    }
    plan.dirs = dirs.into_iter().collect();
    Ok(plan)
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

/// How existing files are treated.
pub use super::transfer::Decision;

/// Stops a read past what the entry said it holds.
struct Capped<R> {
    inner: R,
    left: u64,
    total: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n as u64 > self.left {
            return Err(std::io::Error::other(
                "more data than the archive said (zip bomb?)",
            ));
        }
        self.left -= n as u64;
        self.total += n as u64;
        Ok(n)
    }
}

/// Wrong or missing password, as the app asks again for these.
pub const NEED_PASSWORD: &str = "This archive needs a password";
pub const WRONG_PASSWORD: &str = "Wrong password";

/// Write one file through `<name>.telepad-part`.
#[allow(clippy::too_many_arguments)]
fn write_one(
    dest: &mut dyn Remote,
    target: &str,
    src: &mut dyn Read,
    size: u64,
    mtime: Option<i64>,
    exists: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<u64, String> {
    let part = format!("{target}.telepad-part");
    let mut c = Capped {
        inner: src,
        left: size,
        total: 0,
    };
    let r = dest.put(&mut c, &part, None, cancel, progress);
    if let Err(e) = r {
        let _ = dest.remove(&part);
        return Err(e);
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = dest.remove(&part);
        return Err("Cancelled".into());
    }
    if c.total != size {
        let _ = dest.remove(&part);
        return Err(format!("{} of {size} bytes in the archive", c.total));
    }
    if exists {
        dest.remove(target)?;
    }
    dest.rename(&part, target)?;
    if let Some(t) = mtime {
        dest.set_mtime(target, t);
    }
    Ok(c.total)
}

/// Extract `plan` from the archive `file` into `dir` of `dest`.
/// `decision`: what to do with the files in [`Plan::existing`].
#[allow(clippy::too_many_arguments)]
pub fn extract(
    file: &Path,
    ix: &Index,
    plan: &Plan,
    password: Option<&str>,
    dest: &mut dyn Remote,
    dir: &str,
    decision: Decision,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Report, String> {
    let mut rep = Report {
        skipped: plan
            .refused
            .iter()
            .map(|(p, w)| (p.clone(), w.clone()))
            .collect(),
        ..Default::default()
    };
    let target_of = |dest: &dyn Remote, rel: &str| {
        rel.split('/')
            .fold(dir.to_string(), |acc, x| dest.join(&acc, x))
    };
    for d in &plan.dirs {
        let p = target_of(dest, d);
        if dest.exists(&p).is_none()
            && let Err(e) = dest.mkdir(&p)
        {
            rep.errors.push((d.clone(), e));
        }
    }
    let existing: std::collections::BTreeMap<&str, Option<i64>> = plan
        .existing
        .iter()
        .map(|(r, _, t)| (r.as_str(), *t))
        .collect();
    let mut done = 0u64;
    let mut wanted: std::collections::BTreeMap<usize, &Planned> = Default::default();
    for f in &plan.files {
        if let Some(there) = existing.get(f.rel.as_str()) {
            let newer = match (f.mtime, there) {
                (Some(a), Some(b)) => a > *b,
                _ => false,
            };
            let go = match decision {
                Decision::Overwrite | Decision::KeepBoth => true,
                Decision::Skip => false,
                Decision::NewerOnly => newer,
            };
            if !go {
                rep.skipped.push((f.rel.clone(), "exists".into()));
                continue;
            }
        }
        wanted.insert(f.index, f);
    }
    let mut one = |dest: &mut dyn Remote, f: &Planned, r: &mut dyn Read, rep: &mut Report| {
        let mut target = target_of(dest, &f.rel);
        let mut exists = existing.contains_key(f.rel.as_str());
        if exists && decision == Decision::KeepBoth {
            target = super::transfer::free_name(&target, &mut |p| dest.exists(p).is_some());
            exists = false;
        }
        let base = done;
        let mut p = |n: u64| progress(base + n);
        match write_one(dest, &target, r, f.size, f.mtime, exists, cancel, &mut p) {
            Ok(n) => {
                rep.files += 1;
                rep.bytes += n;
            }
            Err(e) => rep.errors.push((f.rel.clone(), e)),
        }
        done += f.size;
    };
    match ix.format {
        Format::Zip => {
            let f = File::open(file).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| e.to_string())?;
            for (i, f) in wanted {
                if cancel.load(Ordering::Relaxed) {
                    rep.cancelled = true;
                    break;
                }
                let r = match (ix.items[i].encrypted, password) {
                    (true, None) => return Err(NEED_PASSWORD.into()),
                    (true, Some(pw)) => z.by_index_decrypt(i, pw.as_bytes()),
                    (false, _) => z.by_index(i),
                };
                match r {
                    Ok(mut r) => one(dest, f, &mut r, &mut rep),
                    Err(zip::result::ZipError::InvalidPassword) => {
                        return Err(WRONG_PASSWORD.into());
                    }
                    Err(e) => rep.errors.push((f.rel.clone(), e.to_string())),
                }
            }
        }
        Format::Tar | Format::TarGz => {
            let mut a = tar_reader(file, ix.format)?;
            for (i, e) in a.entries().map_err(|e| e.to_string())?.enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    rep.cancelled = true;
                    break;
                }
                if wanted.is_empty() {
                    break;
                }
                let mut e = e.map_err(|e| format!("damaged archive: {e}"))?;
                if let Some(f) = wanted.remove(&i) {
                    one(dest, f, &mut e, &mut rep);
                }
            }
        }
    }
    rep.cancelled |= cancel.load(Ordering::Relaxed);
    Ok(rep)
}

/// Whether `password` opens the encrypted files of a zip (checked on the
/// first one).
pub fn password_ok(file: &Path, ix: &Index, password: &str) -> Result<bool, String> {
    let Some(i) = ix.items.iter().position(|it| it.encrypted) else {
        return Ok(true);
    };
    let f = File::open(file).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| e.to_string())?;
    match z.by_index_decrypt(i, password.as_bytes()) {
        Ok(mut r) => {
            // AES checks the password only by reading.
            Ok(std::io::copy(&mut (&mut r).take(1), &mut std::io::sink()).is_ok())
        }
        Err(zip::result::ZipError::InvalidPassword) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// One file or folder put into an archive, found by walking the sources.
struct Source {
    path: String,
    rel: String,
    is_dir: bool,
    size: u64,
    mtime: Option<i64>,
    perm: Option<u32>,
}

/// Everything below `names` of `dir`; links are skipped and reported.
fn walk(
    src: &mut dyn Remote,
    dir: &str,
    names: &[String],
    cancel: &AtomicBool,
    rep: &mut Report,
) -> Result<Vec<Source>, String> {
    let top = src.list(dir)?;
    let mut out = Vec::new();
    let mut stack: Vec<(Entry, String, String)> = top
        .into_iter()
        .filter(|e| names.contains(&e.name))
        .map(|e| {
            let p = src.join(dir, &e.name);
            let r = e.name.clone();
            (e, p, r)
        })
        .collect();
    while let Some((e, path, rel)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            rep.cancelled = true;
            break;
        }
        match e.kind {
            Kind::Dir => {
                match src.list(&path) {
                    Ok(list) => {
                        for c in list {
                            let p = src.join(&path, &c.name);
                            let r = format!("{rel}/{}", c.name);
                            stack.push((c, p, r));
                        }
                    }
                    Err(err) => rep.errors.push((rel.clone(), err)),
                }
                out.push(Source {
                    path,
                    rel,
                    is_dir: true,
                    size: 0,
                    mtime: e.mtime,
                    perm: e.perm,
                });
            }
            Kind::File => out.push(Source {
                path,
                rel,
                is_dir: false,
                size: e.size,
                mtime: e.mtime,
                perm: e.perm,
            }),
            Kind::Link => rep.skipped.push((rel, "link (not followed)".into())),
            Kind::Other => rep
                .skipped
                .push((rel, "device file, pipe or socket".into())),
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// Pack `names` of folder `dir` of `src` into `out` (a file of this
/// computer); `spool`: a folder here for one file at a time (tar.gz).
#[allow(clippy::too_many_arguments)]
pub fn compress(
    src: &mut dyn Remote,
    dir: &str,
    names: &[String],
    format: Format,
    out: File,
    spool: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Report, String> {
    let mut rep = Report::default();
    let items = walk(src, dir, names, cancel, &mut rep)?;
    let mut done = 0u64;
    match format {
        Format::Zip => {
            let mut z = zip::ZipWriter::new(out);
            for s in &items {
                if cancel.load(Ordering::Relaxed) {
                    rep.cancelled = true;
                    break;
                }
                let mut o = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .large_file(s.size >= 0xFFFF_FFFF);
                if let Some(t) = s.mtime.and_then(to_zip_time) {
                    o = o.last_modified_time(t);
                }
                if let Some(p) = s.perm {
                    o = o.unix_permissions(p & 0o777);
                }
                if s.is_dir {
                    z.add_directory(format!("{}/", s.rel), o)
                        .map_err(|e| e.to_string())?;
                    continue;
                }
                z.start_file(s.rel.as_str(), o).map_err(|e| e.to_string())?;
                let base = done;
                let r = src.get(&s.path, &mut z, cancel, &mut |n| progress(base + n));
                match r {
                    Ok(()) => {
                        rep.files += 1;
                        rep.bytes += s.size;
                    }
                    Err(e) => return Err(format!("{}: {e}", s.rel)),
                }
                done += s.size;
            }
            z.finish().map_err(|e| e.to_string())?;
        }
        Format::Tar | Format::TarGz => {
            let w: Box<dyn Write> = if format == Format::TarGz {
                Box::new(flate2::write::GzEncoder::new(
                    out,
                    flate2::Compression::default(),
                ))
            } else {
                Box::new(out)
            };
            let mut b = tar::Builder::new(w);
            b.follow_symlinks(false);
            let tmp = spool.join("telepad-pack.tmp");
            for s in &items {
                if cancel.load(Ordering::Relaxed) {
                    rep.cancelled = true;
                    break;
                }
                let mut h = tar::Header::new_gnu();
                h.set_mtime(s.mtime.unwrap_or(0).max(0) as u64);
                if s.is_dir {
                    h.set_entry_type(tar::EntryType::Directory);
                    h.set_mode(s.perm.unwrap_or(0o755) & 0o777);
                    h.set_size(0);
                    b.append_data(&mut h, format!("{}/", s.rel), std::io::empty())
                        .map_err(|e| e.to_string())?;
                    continue;
                }
                h.set_entry_type(tar::EntryType::Regular);
                h.set_mode(s.perm.unwrap_or(0o644) & 0o777);
                let mut f = File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&tmp)
                    .map_err(|e| e.to_string())?;
                let base = done;
                src.get(&s.path, &mut f, cancel, &mut |n| progress(base + n))
                    .map_err(|e| format!("{}: {e}", s.rel))?;
                let size = f.stream_position().map_err(|e| e.to_string())?;
                f.rewind().map_err(|e| e.to_string())?;
                h.set_size(size);
                b.append_data(&mut h, &s.rel, &mut f)
                    .map_err(|e| e.to_string())?;
                rep.files += 1;
                rep.bytes += size;
                done += s.size;
            }
            let _ = std::fs::remove_file(&tmp);
            let w = b.into_inner().map_err(|e| e.to_string())?;
            drop(w);
        }
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::transfer::ThisComputer;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-arch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample(d: &Path) {
        std::fs::create_dir_all(d.join("src/sub")).unwrap();
        std::fs::write(d.join("src/a.txt"), b"hello").unwrap();
        std::fs::write(d.join("src/sub/b.bin"), vec![7u8; 70_000]).unwrap();
    }

    fn pack(d: &Path, format: Format, name: &str) -> std::path::PathBuf {
        let out = d.join(name);
        let no = AtomicBool::new(false);
        let rep = compress(
            &mut ThisComputer,
            &d.display().to_string(),
            &["src".to_string()],
            format,
            File::create(&out).unwrap(),
            d,
            &no,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((rep.files, rep.bytes), (2, 70_005));
        out
    }

    #[test]
    fn zip_and_tar_gz_round_trip_and_are_known_by_content() {
        for (format, name) in [
            (Format::Zip, "a.bin"),
            (Format::TarGz, "b.data"),
            (Format::Tar, "c"),
        ] {
            let d = tmp(format.label());
            sample(&d);
            let file = pack(&d, format, name);
            assert_eq!(detect(&file).unwrap(), format, "{name}");
            let no = AtomicBool::new(false);
            let ix = index(&file, &no, &mut |_| {}).unwrap();
            let top = entries_at(&ix, "");
            assert_eq!(top.len(), 1);
            assert_eq!((top[0].name.as_str(), top[0].kind), ("src", Kind::Dir));
            let names: Vec<String> = entries_at(&ix, "src").into_iter().map(|e| e.name).collect();
            assert_eq!(names, ["a.txt", "sub"]);
            // Everything below src/sub, into a new folder.
            let out = d.join("out");
            std::fs::create_dir(&out).unwrap();
            let p = plan(&ix, "src", &["sub".into()], true).unwrap();
            assert_eq!(
                (p.files.len(), p.dirs.clone()),
                (1, vec!["sub".to_string()])
            );
            let rep = extract(
                &file,
                &ix,
                &p,
                None,
                &mut ThisComputer,
                &out.display().to_string(),
                Decision::Skip,
                &no,
                &mut |_| {},
            )
            .unwrap();
            assert_eq!((rep.files, rep.errors.len()), (1, 0), "{rep:?}");
            assert_eq!(std::fs::read(out.join("sub/b.bin")).unwrap().len(), 70_000);
            assert!(!out.join("sub/b.bin.telepad-part").exists());
            std::fs::remove_dir_all(&d).unwrap();
        }
        let d = tmp("none");
        std::fs::write(d.join("x.zip"), b"not an archive at all").unwrap();
        assert!(detect(&d.join("x.zip")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unsafe_paths_links_and_devices_are_refused() {
        assert!(safe_parts("/etc/passwd").is_err());
        assert!(safe_parts("a/../../x").is_err());
        assert!(safe_parts("C:/Windows/x").is_err());
        assert!(safe_parts("..\\x").is_err());
        assert_eq!(safe_parts("./a//b/").unwrap(), ["a", "b"]);
        assert!(link_inside(&["a".into(), "l".into()], "../b"));
        assert!(!link_inside(&["a".into(), "l".into()], "../../etc"));
        assert!(!link_inside(&["l".into()], "/etc/passwd"));
        let it = |path: &str, kind| Item {
            path: path.into(),
            kind,
            size: 1,
            packed: None,
            mtime: None,
            encrypted: false,
        };
        let ix = Index {
            format: Format::Tar,
            file_size: 10,
            items: vec![
                it("../evil", ItemKind::File),
                it("/abs", ItemKind::File),
                it("ok/l", ItemKind::Link("../../x".into())),
                it("ok/in", ItemKind::Link("f".into())),
                it("ok/dev", ItemKind::Other),
                it("ok/f", ItemKind::File),
                it("ok/con:x", ItemKind::File),
            ],
        };
        let p = plan(&ix, "", &[], false).unwrap();
        assert_eq!(p.files.len(), 2, "f and, on a host, con:x");
        let why: Vec<&str> = p.refused.iter().map(|r| r.1.as_str()).collect();
        assert_eq!(why.len(), 5);
        assert!(why.contains(&"link that leads outside the folder"));
        assert!(why.contains(&"device file, pipe or socket"));
        if cfg!(windows) {
            let p = plan(&ix, "", &[], true).unwrap();
            assert_eq!(p.files.len(), 1, "con:x cannot be stored here");
        }
    }

    #[test]
    fn bombs_are_stopped_by_ratio_and_total() {
        let ix = Index {
            format: Format::Zip,
            file_size: 1000,
            items: vec![Item {
                path: "big".into(),
                kind: ItemKind::File,
                size: 2 << 30,
                packed: Some(1 << 20),
                mtime: None,
                encrypted: false,
            }],
        };
        let p = plan(&ix, "", &[], false).unwrap();
        assert!(p.files.is_empty() && p.refused[0].1.contains("zip bomb"));
        let mut ix2 = ix.clone();
        ix2.items[0].packed = Some(1 << 30);
        ix2.items[0].size = MAX_TOTAL + 1;
        assert!(plan(&ix2, "", &[], false).unwrap_err().contains("allowed"));
        let tgz = Index {
            format: Format::TarGz,
            file_size: 100_000,
            items: vec![Item {
                path: "x".into(),
                kind: ItemKind::File,
                size: 1 << 30,
                packed: None,
                mtime: None,
                encrypted: false,
            }],
        };
        assert!(plan(&tgz, "", &[], false).unwrap_err().contains("zip bomb"));
        // More bytes than an entry said is an error, not a bigger file.
        let mut c = Capped {
            inner: &[1u8; 10][..],
            left: 5,
            total: 0,
        };
        let mut v = Vec::new();
        assert!(c.read_to_end(&mut v).is_err());
    }

    #[test]
    fn existing_files_follow_the_decision_and_encrypted_zips_need_the_password() {
        let d = tmp("enc");
        let file = d.join("e.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&file).unwrap());
            let o = zip::write::SimpleFileOptions::default()
                .with_aes_encryption(zip::AesMode::Aes256, "s3cret");
            z.start_file("secret.txt", o).unwrap();
            z.write_all(b"top secret").unwrap();
            z.finish().unwrap();
        }
        let no = AtomicBool::new(false);
        let ix = index(&file, &no, &mut |_| {}).unwrap();
        assert!(ix.encrypted());
        assert!(!password_ok(&file, &ix, "nope").unwrap());
        assert!(password_ok(&file, &ix, "s3cret").unwrap());
        let out = d.join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("secret.txt"), b"old").unwrap();
        let dir = out.display().to_string();
        let mut p = plan(&ix, "", &[], true).unwrap();
        assert!(p.encrypted);
        p.existing = vec![("secret.txt".into(), 3, Some(i64::MAX))];
        let run = |p: &Plan, pw, dec| {
            extract(
                &file,
                &ix,
                p,
                pw,
                &mut ThisComputer,
                &dir,
                dec,
                &no,
                &mut |_| {},
            )
        };
        assert_eq!(
            run(&p, None, Decision::Overwrite).unwrap_err(),
            NEED_PASSWORD
        );
        let r = run(&p, Some("s3cret"), Decision::Skip).unwrap();
        assert_eq!(r.skipped.len(), 1);
        let r = run(&p, Some("s3cret"), Decision::NewerOnly).unwrap();
        assert_eq!((r.files, r.skipped.len()), (0, 1), "the one there is newer");
        run(&p, Some("s3cret"), Decision::KeepBoth).unwrap();
        assert_eq!(std::fs::read(out.join("secret.txt")).unwrap(), b"old");
        assert_eq!(
            std::fs::read(out.join("secret (2).txt")).unwrap(),
            b"top secret"
        );
        run(&p, Some("s3cret"), Decision::Overwrite).unwrap();
        assert_eq!(
            std::fs::read(out.join("secret.txt")).unwrap(),
            b"top secret"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn dates_convert_both_ways() {
        let t = 1_797_811_200 + 3 * 3600 + 25 * 60 + 8; // 2026-12-21 03:25:08
        let z = to_zip_time(t).unwrap();
        assert_eq!((z.year(), z.month(), z.day(), z.hour()), (2026, 12, 21, 3));
        assert_eq!(zip_time(z), t);
        assert!(looks_like("Backup.TAR.GZ") && !looks_like("notes.txt"));
    }
}
