//! Compressed SQL / CSV files (#244): gzip and zip.
//!
//! Writing goes through `<file>.telepad-part`, renamed when complete, and is
//! streamed (nothing is kept in memory). Reading recognises the packing by
//! its first bytes, not by the name, and refuses files that expand beyond a
//! cap or by a ratio only a zip bomb has. Zip entries are only read, never
//! written anywhere, so their names cannot point outside a folder.

use std::cell::Cell;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;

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

/// Sizes of a finished file: what was written into it and what it takes on
/// disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Written {
    pub raw: u64,
    pub stored: u64,
}

enum Inner {
    Plain(BufWriter<File>),
    Gzip(Box<GzEncoder<BufWriter<File>>>),
    Zip(Box<zip::ZipWriter<File>>),
}

/// A file being written, compressed as chosen.
pub struct Sink {
    part: PathBuf,
    target: PathBuf,
    inner: Inner,
    raw: u64,
}

impl Sink {
    /// Start `target` (written as `<target>.telepad-part`). A zip holds one
    /// entry named `entry`.
    pub fn create(target: &Path, compression: Compression, entry: &str) -> Result<Self, String> {
        let part = PathBuf::from(format!("{}.telepad-part", target.display()));
        let err = |e: &dyn std::fmt::Display| format!("{}: {e}", target.display());
        let file = File::create(&part).map_err(|e| err(&e))?;
        let inner = match compression {
            Compression::None => Inner::Plain(BufWriter::with_capacity(1 << 16, file)),
            Compression::Gzip => Inner::Gzip(Box::new(GzEncoder::new(
                BufWriter::with_capacity(1 << 16, file),
                flate2::Compression::default(),
            ))),
            Compression::Zip => {
                let mut z = zip::ZipWriter::new(file);
                let opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .large_file(true);
                if let Err(e) = z.start_file(entry, opts) {
                    let _ = std::fs::remove_file(&part);
                    return Err(err(&e));
                }
                Inner::Zip(Box::new(z))
            }
        };
        Ok(Self {
            part,
            target: target.to_path_buf(),
            inner,
            raw: 0,
        })
    }

    /// Bytes written so far (before compression).
    pub fn raw(&self) -> u64 {
        self.raw
    }

    /// Close the file and move it into place.
    pub fn finish(self) -> Result<Written, String> {
        let err = |e: &dyn std::fmt::Display| format!("{}: {e}", self.target.display());
        let closed = match self.inner {
            Inner::Plain(mut w) => w.flush().map_err(|e| err(&e)),
            Inner::Gzip(w) => w.finish().and_then(|mut b| b.flush()).map_err(|e| err(&e)),
            Inner::Zip(w) => w.finish().map(drop).map_err(|e| err(&e)),
        };
        if let Err(e) = closed {
            let _ = std::fs::remove_file(&self.part);
            return Err(e);
        }
        if self.target.exists() {
            std::fs::remove_file(&self.target).map_err(|e| err(&e))?;
        }
        std::fs::rename(&self.part, &self.target).map_err(|e| err(&e))?;
        let stored = std::fs::metadata(&self.target)
            .map(|m| m.len())
            .unwrap_or_default();
        Ok(Written {
            raw: self.raw,
            stored,
        })
    }

    /// Give up: the part file goes.
    pub fn abort(self) {
        let part = self.part.clone();
        drop(self);
        let _ = std::fs::remove_file(part);
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = match &mut self.inner {
            Inner::Plain(w) => w.write(buf)?,
            Inner::Gzip(w) => w.write(buf)?,
            Inner::Zip(w) => w.write(buf)?,
        };
        self.raw += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.inner {
            Inner::Plain(w) => w.flush(),
            Inner::Gzip(w) => w.flush(),
            Inner::Zip(w) => w.flush(),
        }
    }
}

/// Most bytes a file may expand to when it is read whole.
pub const MAX_EXPANDED: u64 = 4 << 30;
/// From this size on, a compression ratio above [`MAX_RATIO`] is refused.
const RATIO_FROM: u64 = 64 << 20;
const MAX_RATIO: u64 = 1000;

/// How a file is packed, by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Plain,
    Gzip,
    Zip,
}

impl Packing {
    pub fn of_bytes(head: &[u8]) -> Packing {
        if head.starts_with(&[0x1f, 0x8b]) {
            Packing::Gzip
        } else if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            Packing::Zip
        } else {
            Packing::Plain
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Packing::Plain => "plain",
            Packing::Gzip => "gzip",
            Packing::Zip => "zip",
        }
    }
}

/// A file read whole: its bytes, the name of what was inside (the zip entry,
/// the gzip file without `.gz`), the packing and its size on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    pub bytes: Vec<u8>,
    pub inner: String,
    pub packing: Option<Packing>,
    pub stored: u64,
}

/// Why a file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// A zip with several matching entries: the user picks one.
    Choose(Vec<String>),
    /// A zip without an entry of the asked kind (#300: a variant, not text).
    NoMatch(String),
    /// Larger than the cap once unpacked.
    TooBig(String),
    /// Expands far more than any real dump: refused.
    ZipBomb(String),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Choose(e) => write!(f, "the zip holds {} files: choose one", e.len()),
            OpenError::NoMatch(e)
            | OpenError::TooBig(e)
            | OpenError::ZipBomb(e)
            | OpenError::Other(e) => f.write_str(e),
        }
    }
}

impl From<String> for OpenError {
    fn from(e: String) -> Self {
        OpenError::Other(e)
    }
}

/// A reader that counts what it reads (the compressed bytes of a gzip).
struct Counting<R> {
    inner: R,
    n: Rc<Cell<u64>>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n.set(self.n.get() + k as u64);
        Ok(k)
    }
}

fn too_big(cap: u64) -> String {
    format!(
        "the file expands to more than {} — split it",
        super::human_size(cap)
    )
}

fn bomb() -> String {
    "the file expands more than 1000 times: refused (it looks like a zip bomb)".into()
}

/// Read `r` whole, at most `cap` bytes; `compressed` = bytes read from disk
/// so far (for the ratio check), when known.
fn read_capped(
    mut r: impl Read,
    cap: u64,
    compressed: Option<&Rc<Cell<u64>>>,
) -> Result<Vec<u8>, OpenError> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let k = r
            .read(&mut buf)
            .map_err(|e| OpenError::Other(e.to_string()))?;
        if k == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..k]);
        let n = out.len() as u64;
        if n > cap {
            return Err(OpenError::TooBig(too_big(cap)));
        }
        if let Some(c) = compressed
            && n > RATIO_FROM
            && n > MAX_RATIO.saturating_mul(c.get().max(1))
        {
            return Err(OpenError::ZipBomb(bomb()));
        }
    }
}

/// The same error with the file's path in front of its text.
fn at_path(path: &Path, e: OpenError) -> OpenError {
    let p = |t: String| format!("{}: {t}", path.display());
    match e {
        OpenError::NoMatch(t) => OpenError::NoMatch(p(t)),
        OpenError::TooBig(t) => OpenError::TooBig(p(t)),
        OpenError::ZipBomb(t) => OpenError::ZipBomb(p(t)),
        OpenError::Other(t) => OpenError::Other(p(t)),
        e @ OpenError::Choose(_) => e,
    }
}

/// Entries of a zip whose names end with one of `exts` (lower case, e.g.
/// `.sql`), folders and macOS resource forks left out.
pub fn zip_entries(path: &Path, exts: &[&str]) -> Result<Vec<String>, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let z = zip::ZipArchive::new(File::open(path).map_err(|e| err(&e))?).map_err(|e| err(&e))?;
    Ok(z.file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            !l.ends_with('/') && !l.starts_with("__macosx/") && exts.iter().any(|e| l.ends_with(e))
        })
        .collect())
}

/// Read `path` whole, unpacked: plain, gzip or a zip entry (the only one
/// ending with one of `exts`, or `entry`), at most `cap` bytes.
pub fn read(
    path: &Path,
    entry: Option<&str>,
    exts: &[&str],
    cap: u64,
) -> Result<Opened, OpenError> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut file = File::open(path).map_err(|e| err(&e))?;
    let stored = file.metadata().map(|m| m.len()).unwrap_or_default();
    let mut head = [0u8; 4];
    let got = file.read(&mut head).map_err(|e| err(&e))?;
    let packing = Packing::of_bytes(&head[..got]);
    drop(file);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (bytes, inner) = match packing {
        Packing::Plain => {
            if stored > cap {
                return Err(OpenError::TooBig(too_big(cap)));
            }
            let f = File::open(path).map_err(|e| err(&e))?;
            (
                read_capped(f, cap, None).map_err(|e| at_path(path, e))?,
                name,
            )
        }
        Packing::Gzip => {
            let n = Rc::new(Cell::new(0));
            let f = Counting {
                inner: File::open(path).map_err(|e| err(&e))?,
                n: n.clone(),
            };
            let bytes =
                read_capped(MultiGzDecoder::new(f), cap, Some(&n)).map_err(|e| at_path(path, e))?;
            let (_, base) = Compression::of_name(&name);
            (bytes, base.to_string())
        }
        Packing::Zip => {
            let names = zip_entries(path, exts)?;
            let pick = match entry {
                Some(e) => names
                    .iter()
                    .find(|n| n.as_str() == e)
                    .cloned()
                    .ok_or_else(|| format!("{}: no entry {e}", path.display()))?,
                None => match names.as_slice() {
                    [one] => one.clone(),
                    [] => {
                        return Err(OpenError::NoMatch(format!(
                            "{}: the zip holds no {} file",
                            path.display(),
                            exts.join(" / ")
                        )));
                    }
                    _ => return Err(OpenError::Choose(names)),
                },
            };
            let mut z = zip::ZipArchive::new(File::open(path).map_err(|e| err(&e))?)
                .map_err(|e| err(&e))?;
            let f = z.by_name(&pick).map_err(|e| err(&e))?;
            if f.size() > cap {
                return Err(OpenError::TooBig(too_big(cap)));
            }
            if f.size() > RATIO_FROM
                && f.size() > MAX_RATIO.saturating_mul(f.compressed_size().max(1))
            {
                return Err(OpenError::ZipBomb(bomb()));
            }
            (
                read_capped(f, cap, None).map_err(|e| at_path(path, e))?,
                pick,
            )
        }
    };
    Ok(Opened {
        bytes,
        inner,
        packing: Some(packing),
        stored,
    })
}

/// The bytes as text (UTF-8, a leading BOM dropped).
pub fn text(bytes: Vec<u8>) -> Result<String, String> {
    let mut s = String::from_utf8(bytes).map_err(|e| {
        format!(
            "the file is not UTF-8 text (byte {}); binary values must be in hex (mysqldump --hex-blob)",
            e.utf8_error().valid_up_to()
        )
    })?;
    if s.starts_with('\u{feff}') {
        s.drain(..3);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-compress-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: &Path, c: Compression, entry: &str, data: &[u8]) -> Written {
        let mut s = Sink::create(path, c, entry).unwrap();
        s.write_all(data).unwrap();
        s.finish().unwrap()
    }

    #[test]
    fn names_say_the_compression() {
        assert_eq!(
            Compression::of_name("a.sql.gz"),
            (Compression::Gzip, "a.sql")
        );
        assert_eq!(
            Compression::of_name("A.SQL.ZIP"),
            (Compression::Zip, "A.SQL")
        );
        assert_eq!(Compression::of_name("a.sql"), (Compression::None, "a.sql"));
        assert_eq!(Packing::of_bytes(b"\x1f\x8b\x08"), Packing::Gzip);
        assert_eq!(Packing::of_bytes(b"PK\x03\x04"), Packing::Zip);
        assert_eq!(Packing::of_bytes(b"-- d"), Packing::Plain);
        assert_eq!(Packing::of_bytes(b""), Packing::Plain);
    }

    #[test]
    fn round_trips_plain_gzip_and_zip() {
        let d = dir("rt");
        let data = "INSERT INTO t VALUES ('é', 'x');\n".repeat(2000);
        for (c, name) in [
            (Compression::None, "a.sql"),
            (Compression::Gzip, "a.sql.gz"),
            (Compression::Zip, "a.sql.zip"),
        ] {
            let p = d.join(name);
            let w = write(&p, c, "items.sql", data.as_bytes());
            assert_eq!(w.raw, data.len() as u64);
            assert!(!d.join(format!("{name}.telepad-part")).exists());
            if c != Compression::None {
                assert!(w.stored < w.raw / 10, "{c:?} {w:?}");
            }
            let o = read(&p, None, &[".sql"], MAX_EXPANDED).unwrap();
            assert_eq!(text(o.bytes).unwrap(), data);
            assert_eq!(o.stored, w.stored);
            let inner = match c {
                Compression::Zip => "items.sql",
                _ => "a.sql",
            };
            assert_eq!(o.inner, inner);
        }
        // Content decides, not the name: a gzip called .sql.
        std::fs::rename(d.join("a.sql.gz"), d.join("b.sql")).unwrap();
        let o = read(&d.join("b.sql"), None, &[".sql"], MAX_EXPANDED).unwrap();
        assert_eq!(o.packing, Some(Packing::Gzip));
        assert_eq!(o.bytes.len(), data.len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn several_zip_entries_ask_and_aborted_files_go() {
        let d = dir("multi");
        let p = d.join("two.zip");
        let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
        for n in [
            "shop.sql",
            "readme.txt",
            "__MACOSX/._shop.sql",
            "dir/",
            "crm.SQL",
        ] {
            if n.ends_with('/') {
                z.add_directory(n, zip::write::SimpleFileOptions::default())
                    .unwrap();
            } else {
                z.start_file(n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(format!("SELECT '{n}';").as_bytes()).unwrap();
            }
        }
        z.finish().unwrap();
        let r = read(&p, None, &[".sql"], MAX_EXPANDED);
        assert_eq!(
            r,
            Err(OpenError::Choose(vec!["shop.sql".into(), "crm.SQL".into()]))
        );
        let o = read(&p, Some("crm.SQL"), &[".sql"], MAX_EXPANDED).unwrap();
        assert_eq!(o.bytes, b"SELECT 'crm.SQL';");
        assert!(matches!(
            read(&p, None, &[".csv"], MAX_EXPANDED),
            Err(OpenError::NoMatch(_))
        ));

        let target = d.join("gone.sql.gz");
        let mut s = Sink::create(&target, Compression::Gzip, "x").unwrap();
        s.write_all(b"abc").unwrap();
        s.abort();
        assert!(!target.exists());
        assert!(!d.join("gone.sql.gz.telepad-part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn caps_and_bombs_are_refused() {
        let d = dir("cap");
        let p = d.join("big.sql.gz");
        write(&p, Compression::Gzip, "", &vec![b'a'; 4096]);
        assert!(matches!(
            read(&p, None, &[".sql"], 1000),
            Err(OpenError::TooBig(_))
        ));
        // 70 MiB of zeros compress far beyond 1000:1.
        let p = d.join("bomb.sql.gz");
        let mut s = Sink::create(&p, Compression::Gzip, "").unwrap();
        let zeros = vec![0u8; 1 << 20];
        for _ in 0..70 {
            s.write_all(&zeros).unwrap();
        }
        s.finish().unwrap();
        assert!(matches!(
            read(&p, None, &[".sql"], MAX_EXPANDED),
            Err(OpenError::ZipBomb(_))
        ));
        let p = d.join("bomb.zip");
        let mut s = Sink::create(&p, Compression::Zip, "z.sql").unwrap();
        for _ in 0..70 {
            s.write_all(&zeros).unwrap();
        }
        s.finish().unwrap();
        assert!(matches!(
            read(&p, None, &[".sql"], MAX_EXPANDED),
            Err(OpenError::ZipBomb(_))
        ));
        assert!(
            text(vec![0xff, 0xfe, b'a'])
                .unwrap_err()
                .contains("not UTF-8")
        );
        assert_eq!(text(b"\xef\xbb\xbfSELECT 1".to_vec()).unwrap(), "SELECT 1");
        let _ = std::fs::remove_dir_all(&d);
    }
}
