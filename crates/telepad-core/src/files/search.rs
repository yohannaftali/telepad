//! Search below a folder (#253): a small query language, a walk of this
//! computer, and one fixed read-only `sh` script for a host. On a host the
//! search text and the folder travel as data in a quoted here-document,
//! never as part of a command; the script stays on one file system, skips
//! `/proc` and `/sys`, runs at low priority and is stopped on Cancel or
//! after [`TIME_LIMIT`].

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::collector::SshSettings;
use crate::config::HostEntry;
use crate::platform;

/// Results kept; the search stops there and says so.
pub const MAX_HITS: usize = 2000;
/// A search ends after this long.
pub const TIME_LIMIT: Duration = Duration::from_secs(120);
/// Files larger than this are not searched for content.
pub const CONTENT_MAX: u64 = 8 * 1024 * 1024;

/// One parsed search.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Lower case; each must be in the name.
    pub words: Vec<String>,
    /// Lower case `*` / `?` patterns over the whole name.
    pub globs: Vec<String>,
    /// Lower case extensions without the dot.
    pub exts: Vec<String>,
    /// Folders only / files only.
    pub folders: Option<bool>,
    pub size: Option<(u64, u64)>,
    /// Modified between (Unix seconds, inclusive start, exclusive end).
    pub modified: Option<(i64, i64)>,
    pub content: Option<String>,
}

const KINDS: &[(&str, &[&str])] = &[
    (
        "document",
        &[
            "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt",
            "pptx", "odp",
        ],
    ),
    (
        "image",
        &[
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff", "heic", "avif",
            "ico", "raw", "cr2", "nef",
        ],
    ),
    (
        "audio",
        &["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus", "wma"],
    ),
    ("video", &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v"]),
    (
        "archive",
        &[
            "zip", "7z", "rar", "tar", "gz", "tgz", "xz", "bz2", "zst", "iso",
        ],
    ),
    (
        "code",
        &[
            "rs", "py", "js", "ts", "php", "go", "java", "c", "h", "cpp", "cs", "rb", "sh", "ps1",
            "sql", "html", "css", "json", "yaml", "yml", "toml", "xml", "ini", "conf",
        ],
    ),
    (
        "app",
        &[
            "exe", "msi", "app", "dmg", "deb", "rpm", "apk", "appimage", "bat", "cmd",
        ],
    ),
];

const FILTERS: &[&str] = &["type", "ext", "size", "dm", "file", "folder", "content"];

/// The tokens of a query: spaces split, double quotes keep spaces.
fn tokens(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if quoted {
        return Err("A quote is not closed".into());
    }
    if any {
        out.push(cur);
    }
    Ok(out)
}

fn bytes(text: &str) -> Option<u64> {
    let t = text.trim().to_lowercase();
    let cut = t
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(t.len());
    let (n, unit) = t.split_at(cut);
    let n: f64 = n.parse().ok()?;
    let k = match unit.trim() {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024f64.powi(4),
        _ => return None,
    };
    Some((n * k) as u64)
}

fn size(v: &str) -> Result<(u64, u64), String> {
    let kb = 1024;
    let mb = 1024 * kb;
    let range = match v {
        "empty" => (0, 1),
        "tiny" => (0, 10 * kb),
        "small" => (10 * kb, 100 * kb),
        "medium" => (100 * kb, mb),
        "large" => (mb, 16 * mb),
        "huge" => (16 * mb, 128 * mb),
        "gigantic" => (128 * mb, u64::MAX),
        _ => {
            let bad =
                || format!("size:{v} is not a size; try size:>10mb, size:1mb..10mb or size:large");
            if let Some((a, b)) = v.split_once("..") {
                (
                    bytes(a).ok_or_else(bad)?,
                    bytes(b).ok_or_else(bad)?.saturating_add(1),
                )
            } else if let Some(x) = v.strip_prefix(">=") {
                (bytes(x).ok_or_else(bad)?, u64::MAX)
            } else if let Some(x) = v.strip_prefix('>') {
                (bytes(x).ok_or_else(bad)?.saturating_add(1), u64::MAX)
            } else if let Some(x) = v.strip_prefix("<=") {
                (0, bytes(x).ok_or_else(bad)?.saturating_add(1))
            } else if let Some(x) = v.strip_prefix('<') {
                (0, bytes(x).ok_or_else(bad)?)
            } else {
                let n = bytes(v.trim_start_matches('=')).ok_or_else(bad)?;
                (n, n + 1)
            }
        }
    };
    Ok(range)
}

/// Days since 1970-01-01 of a date (proleptic Gregorian).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026`, `2026-11`, `2026-11-21` → (start, end) in Unix seconds (UTC).
fn date_span(t: &str) -> Option<(i64, i64)> {
    let p: Vec<&str> = t.split('-').collect();
    let n = |s: &str| s.parse::<i64>().ok();
    let day = 86_400;
    match p[..] {
        [y] if y.len() == 4 => Some((days(n(y)?, 1, 1) * day, days(n(y)? + 1, 1, 1) * day)),
        [y, m] => {
            let (y, m) = (n(y)?, n(m)?);
            if !(1..=12).contains(&m) {
                return None;
            }
            let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            Some((days(y, m, 1) * day, days(ny, nm, 1) * day))
        }
        [y, m, d] => {
            let (y, m, d) = (n(y)?, n(m)?, n(d)?);
            if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
                return None;
            }
            let s = days(y, m, d) * day;
            Some((s, s + day))
        }
        _ => None,
    }
}

fn modified(v: &str, now: i64) -> Result<(i64, i64), String> {
    let day = 86_400;
    let today = now.div_euclid(day) * day;
    let bad = || format!("dm:{v} is not a date; try dm:today, dm:7d, dm:2026-11 or dm:>2026-01-01");
    Ok(match v {
        "today" => (today, i64::MAX),
        "yesterday" => (today - day, today),
        _ => {
            if let Some(x) = v
                .strip_suffix('h')
                .or(v.strip_suffix('d'))
                .or(v.strip_suffix('w'))
                && let Ok(n) = x.parse::<i64>()
            {
                let unit = match v.chars().last() {
                    Some('h') => 3600,
                    Some('d') => day,
                    _ => 7 * day,
                };
                return Ok((now - n * unit, i64::MAX));
            }
            if let Some((a, b)) = v.split_once("..") {
                (
                    date_span(a).ok_or_else(bad)?.0,
                    date_span(b).ok_or_else(bad)?.1,
                )
            } else if let Some(x) = v.strip_prefix('>') {
                (date_span(x).ok_or_else(bad)?.1, i64::MAX)
            } else if let Some(x) = v.strip_prefix('<') {
                (i64::MIN, date_span(x).ok_or_else(bad)?.0)
            } else {
                date_span(v).ok_or_else(bad)?
            }
        }
    })
}

impl Query {
    /// `now`: Unix seconds, for `dm:` (UTC days, as the file lists show).
    pub fn parse(text: &str, now: i64) -> Result<Query, String> {
        let mut q = Query::default();
        for t in tokens(text)? {
            let (key, val) = match t.split_once(':') {
                Some((k, v)) if k.len() >= 2 && k.chars().all(|c| c.is_ascii_alphabetic()) => {
                    (k.to_lowercase(), v.to_string())
                }
                _ => (String::new(), t.clone()),
            };
            if !key.is_empty() && !FILTERS.contains(&key.as_str()) {
                return Err(format!(
                    "{key}: is not a filter; the filters are type:, ext:, size:, dm:, file:, folder: and content:"
                ));
            }
            let val_l = val.to_lowercase();
            match key.as_str() {
                "" => {
                    if val.contains(['*', '?']) {
                        q.globs.push(val_l);
                    } else {
                        q.words.push(val_l);
                    }
                }
                "file" | "folder" if val.is_empty() => q.folders = Some(key == "folder"),
                "file" | "folder" => {
                    q.folders = Some(key == "folder");
                    q.words.push(val_l);
                }
                "type" => {
                    for k in val_l.split(';').filter(|k| !k.is_empty()) {
                        if k == "folder" {
                            q.folders = Some(true);
                            continue;
                        }
                        let Some((_, exts)) = KINDS.iter().find(|(n, _)| *n == k) else {
                            let names: Vec<&str> = KINDS.iter().map(|(n, _)| *n).collect();
                            return Err(format!(
                                "type:{k} is not a type; the types are folder, {}",
                                names.join(", ")
                            ));
                        };
                        q.exts.extend(exts.iter().map(|e| e.to_string()));
                        q.folders = Some(false);
                    }
                }
                "ext" => {
                    let v: Vec<String> = val_l
                        .split(';')
                        .map(|e| {
                            e.trim_start_matches("*.")
                                .trim_start_matches('.')
                                .to_string()
                        })
                        .filter(|e| !e.is_empty())
                        .collect();
                    if v.is_empty() {
                        return Err("ext: needs an extension, for example ext:pdf;docx".into());
                    }
                    q.exts.extend(v);
                    q.folders = Some(false);
                }
                "size" => {
                    q.size = Some(size(&val_l)?);
                    q.folders = Some(false);
                }
                "dm" => q.modified = Some(modified(&val_l, now)?),
                _ => {
                    if val.is_empty() {
                        return Err("content: needs text, for example content:\"due date\"".into());
                    }
                    q.content = Some(val_l);
                    q.folders = Some(false);
                }
            }
        }
        if q == Query::default() {
            return Err("Type a name or a filter".into());
        }
        Ok(q)
    }

    /// Whether an item matches everything but its content.
    pub fn matches(&self, name: &str, is_dir: bool, size: u64, mtime: Option<i64>) -> bool {
        let n = name.to_lowercase();
        if self.folders.is_some_and(|f| f != is_dir) {
            return false;
        }
        if !self.words.iter().all(|w| n.contains(w.as_str())) {
            return false;
        }
        if !self
            .globs
            .iter()
            .all(|g| crate::files::transfer::glob(g, &n))
        {
            return false;
        }
        if !self.exts.is_empty() {
            let ext = n.rsplit_once('.').map_or("", |(_, e)| e);
            if !self.exts.iter().any(|e| e == ext) {
                return false;
            }
        }
        if let Some((a, b)) = self.size
            && (is_dir || size < a || size >= b)
        {
            return false;
        }
        if let Some((a, b)) = self.modified {
            match mtime {
                Some(t) if t >= a && t < b => {}
                _ => return false,
            }
        }
        true
    }

    /// The longest plain piece of the name words, to narrow a host's list.
    fn hint(&self) -> String {
        let pieces = self
            .words
            .iter()
            .map(String::as_str)
            .chain(self.globs.iter().flat_map(|g| g.split(['*', '?'])));
        pieces.max_by_key(|p| p.len()).unwrap_or("").to_string()
    }
}

/// A found item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    /// The first matching line of a content search: (number, text).
    pub line: Option<(u64, String)>,
}

/// What a search counted besides its results.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub hits: usize,
    /// Stopped at [`MAX_HITS`].
    pub full: bool,
    /// Ran out of time.
    pub timed_out: bool,
    pub cancelled: bool,
    /// Folders that could not be read.
    pub denied: usize,
    /// Content not searched: binary, or larger than [`CONTENT_MAX`].
    pub binary: usize,
    pub big: usize,
}

/// The first line holding `needle` (lower case); `None` for a binary file
/// that holds it (skipped and counted).
fn find_line(bytes: &[u8], needle: &str) -> Option<Option<(u64, String)>> {
    let text = String::from_utf8_lossy(bytes);
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return if text.to_lowercase().contains(needle) {
            None
        } else {
            Some(None)
        };
    }
    Some(text.lines().enumerate().find_map(|(i, l)| {
        l.to_lowercase()
            .contains(needle)
            .then(|| (i as u64 + 1, l.chars().take(300).collect()))
    }))
}

/// Search this computer from `root`; `found` gets results in batches.
pub fn local(root: &str, q: &Query, cancel: &AtomicBool, found: &mut dyn FnMut(Vec<Hit>)) -> Stats {
    let start = Instant::now();
    let mut st = Stats::default();
    let mut batch = Vec::new();
    let mut last = Instant::now();
    let root_dev = device(std::path::Path::new(root));
    let mut stack = vec![std::path::PathBuf::from(root)];
    'walk: while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            st.denied += 1;
            continue;
        };
        for e in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                st.cancelled = true;
                break 'walk;
            }
            if start.elapsed() > TIME_LIMIT {
                st.timed_out = true;
                break 'walk;
            }
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            // Links (and Windows junctions) are not followed.
            let link = m.file_type().is_symlink() || reparse(&m);
            let is_dir = m.is_dir() && !link;
            if is_dir && !skip_dir(&p, root_dev) {
                stack.push(p.clone());
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            let size = if is_dir { 0 } else { m.len() };
            if !q.matches(&name, is_dir, size, mtime) {
                continue;
            }
            let mut line = None;
            if let Some(needle) = &q.content {
                if link || !m.is_file() {
                    continue;
                }
                if size > CONTENT_MAX {
                    st.big += 1;
                    continue;
                }
                let mut b = Vec::new();
                if std::fs::File::open(&p)
                    .and_then(|f| f.take(CONTENT_MAX).read_to_end(&mut b))
                    .is_err()
                {
                    st.denied += 1;
                    continue;
                }
                match find_line(&b, needle) {
                    None => {
                        st.binary += 1;
                        continue;
                    }
                    Some(None) => continue,
                    Some(l) => line = l,
                }
            }
            batch.push(Hit {
                path: p.display().to_string(),
                name,
                is_dir,
                size,
                mtime,
                line,
            });
            st.hits += 1;
            if st.hits >= MAX_HITS {
                st.full = true;
                break 'walk;
            }
            if last.elapsed() > Duration::from_millis(200) {
                found(std::mem::take(&mut batch));
                last = Instant::now();
            }
        }
    }
    if !batch.is_empty() {
        found(batch);
    }
    st
}

#[cfg(unix)]
fn device(p: &std::path::Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn device(_: &std::path::Path) -> Option<u64> {
    None
}

/// Other file systems, `/proc` and `/sys` are not entered.
fn skip_dir(p: &std::path::Path, root_dev: Option<u64>) -> bool {
    if p == std::path::Path::new("/proc") || p == std::path::Path::new("/sys") {
        return true;
    }
    root_dev.is_some() && device(p) != root_dev
}

#[cfg(windows)]
fn reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn reparse(_: &std::fs::Metadata) -> bool {
    false
}

/// A value for the script: one line, in a here-document whose quoted end
/// marker turns off every expansion, so it is never run.
fn heredoc(var: &str, value: &str, end: &str) -> Result<String, String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err("A search cannot hold a line break".into());
    }
    Ok(format!("{var}=$(cat <<'{end}'\n{value}\n{end}\n)\n"))
}

/// The script for a host: fixed text, the values as data.
pub fn script(root: &str, q: &Query, end: &str) -> Result<String, String> {
    let mut s = String::from("LC_ALL=C; export LC_ALL\n");
    s += &heredoc("R", root, end)?;
    s += &heredoc("N", &q.hint(), end)?;
    s += &heredoc("C", q.content.as_deref().unwrap_or(""), end)?;
    s += r#"cd -- "$R" 2>/dev/null || { echo "E|cannot open $R"; exit 3; }
P=""; command -v nice >/dev/null 2>&1 && P="nice -n 10"
T=""; command -v timeout >/dev/null 2>&1 && T="timeout 120"
if [ -z "$C" ]; then
  $T $P find "$R" -mindepth 1 -xdev \( -path /proc -o -path /sys \) -prune -o -exec stat -c 'F|%F|%s|%Y|%n' -- {} + | {
    if [ -n "$N" ]; then grep -i -F -- "$N"; else cat; fi
  }
else
  $T $P find "$R" -mindepth 1 -xdev \( -path /proc -o -path /sys \) -prune -o -type f -size +8191k -exec sh -c 'for f; do echo "B|$f"; done' x {} +
  $T $P find "$R" -mindepth 1 -xdev \( -path /proc -o -path /sys \) -prune -o -type f -size -8192k -exec sh -c '
    for f; do
      l=$(grep -n -m 1 -i -F -e "$0" -- "$f" 2>/dev/null) || continue
      a=$(head -c 8192 < "$f" | wc -c); b=$(head -c 8192 < "$f" | tr -d "\000" | wc -c)
      if [ "$a" != "$b" ]; then printf "M|%s|binary\n" "$f"; continue; fi
      printf "M|%s|%s\n" "$f" "$l"
    done' "$C" {} + | {
    if [ -n "$N" ]; then grep -i -F -- "$N"; else cat; fi
  }
fi
exit 0
"#;
    Ok(s)
}

/// One line of the script's output into a hit (`None`: not a result).
/// Sizes and times of content results are not known: 0 / `None`.
pub fn parse_line(line: &str, q: &Query, st: &mut Stats) -> Option<Hit> {
    let name_of = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    if let Some(rest) = line.strip_prefix("F|") {
        let mut f = rest.splitn(4, '|');
        let (kind, size, mtime, path) = (f.next()?, f.next()?, f.next()?, f.next()?);
        let is_dir = kind == "directory";
        let size = if is_dir { 0 } else { size.parse().ok()? };
        let mtime = mtime.parse().ok();
        let name = name_of(path);
        return q.matches(&name, is_dir, size, mtime).then(|| Hit {
            path: path.to_string(),
            name,
            is_dir,
            size,
            mtime,
            line: None,
        });
    }
    if let Some(path) = line.strip_prefix("B|") {
        q.matches(&name_of(path), false, 0, None)
            .then(|| st.big += 1);
        return None;
    }
    let rest = line.strip_prefix("M|")?;
    let (path, l) = rest.split_once('|')?;
    let name = name_of(path);
    // Size and time are not known here: only the name rules count.
    let names = Query {
        size: None,
        modified: None,
        ..q.clone()
    };
    if !names.matches(&name, false, 0, None) {
        return None;
    }
    let Some((n, text)) = l
        .split_once(':')
        .and_then(|(n, t)| Some((n.parse().ok()?, t)))
    else {
        st.binary += 1;
        return None;
    };
    // BusyBox grep prints a binary file's line as it is, NUL and all.
    if text.contains('\0') {
        st.binary += 1;
        return None;
    }
    Some(Hit {
        path: path.to_string(),
        name,
        is_dir: false,
        size: 0,
        mtime: None,
        line: Some((n, text.chars().take(300).collect())),
    })
}

/// Search a host from `root` with [`script`] over ssh; stopped by `cancel`
/// or after [`TIME_LIMIT`]. No `sudo`.
pub fn remote(
    settings: &SshSettings,
    host: &HostEntry,
    root: &str,
    q: &Query,
    cancel: &AtomicBool,
    found: &mut dyn FnMut(Vec<Hit>),
) -> Result<Stats, String> {
    let end = format!("TPSEARCH_{:x}", std::process::id() ^ 0x5eed);
    let script = script(root, q, &end)?;
    let mut cmd = Command::new(&settings.ssh_program);
    cmd.args(settings.args(host, true))
        .args(["sh", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", settings.ssh_program.display()))?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(script.as_bytes());
    }
    let err = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = err {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let mut st = Stats::default();
    let mut batch = Vec::new();
    let mut last = Instant::now();
    let mut fail = None;
    loop {
        let stop = cancel.load(Ordering::Relaxed)
            || st.hits >= MAX_HITS
            || start.elapsed() > TIME_LIMIT + Duration::from_secs(5);
        if stop {
            st.full = st.hits >= MAX_HITS;
            let _ = child.kill();
            break;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(e) = line.strip_prefix("E|") {
                    fail = Some(e.to_string());
                } else if let Some(h) = parse_line(&line, q, &mut st) {
                    st.hits += 1;
                    batch.push(h);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !batch.is_empty() && last.elapsed() > Duration::from_millis(200) {
            found(std::mem::take(&mut batch));
            last = Instant::now();
        }
    }
    let status = child.wait().ok();
    if !batch.is_empty() {
        found(batch);
    }
    let errs = errors.join().unwrap_or_default();
    st.denied = errs
        .lines()
        .filter(|l| l.contains("Permission denied"))
        .count();
    st.cancelled = cancel.load(Ordering::Relaxed);
    st.timed_out = !st.cancelled && !st.full && start.elapsed() > TIME_LIMIT;
    if let Some(e) = fail {
        return Err(e);
    }
    let ok = status.is_some_and(|s| s.success()) || st.cancelled || st.full || st.timed_out;
    if !ok && st.hits == 0 && !errs.contains("Permission denied") {
        let code = status.and_then(|s| s.code());
        return Err(crate::collector::explain_ssh_error(&errs, code));
    }
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_811_200; // 2026-12-21 00:00 UTC

    #[test]
    fn queries_and_their_mistakes() {
        let q = Query::parse("Report *.PDF dm:7d size:>10mb", NOW).unwrap();
        assert_eq!(
            (q.words.clone(), q.globs.clone()),
            (vec!["report".to_string()], vec!["*.pdf".to_string()])
        );
        assert_eq!(q.size, Some((10 * 1024 * 1024 + 1, u64::MAX)));
        assert_eq!(q.modified, Some((NOW - 7 * 86_400, i64::MAX)));
        let q = Query::parse(r#"content:"due date" ext:md;.TXT"#, NOW).unwrap();
        assert_eq!(q.content.as_deref(), Some("due date"));
        assert_eq!(q.exts, ["md", "txt"]);
        assert_eq!(
            Query::parse("type:folder", NOW).unwrap().folders,
            Some(true)
        );
        assert!(
            Query::parse("type:image", NOW)
                .unwrap()
                .exts
                .contains(&"png".to_string())
        );
        let q = Query::parse("dm:2026-11", NOW).unwrap();
        assert_eq!(
            q.modified,
            Some((days(2026, 11, 1) * 86_400, days(2026, 12, 1) * 86_400))
        );
        assert_eq!(
            Query::parse("size:large", NOW).unwrap().size,
            Some((1 << 20, 16 << 20))
        );
        assert_eq!(
            Query::parse("size:1kb..2kb", NOW).unwrap().size,
            Some((1024, 2049))
        );
        for (bad, says) in [
            ("sise:>1mb", "not a filter"),
            ("size:huuuge", "not a size"),
            ("dm:last-week", "not a date"),
            ("type:movies", "not a type"),
            ("\"open", "quote"),
            ("", "Type a name"),
            ("content:", "needs text"),
        ] {
            let e = Query::parse(bad, NOW).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
        }
        // A colon in a name is a word, not a filter.
        assert_eq!(Query::parse("a:b", NOW).unwrap().words, ["a:b"]);
    }

    #[test]
    fn matching_names_sizes_and_dates() {
        let q = Query::parse("rep*.pdf size:<1mb dm:today", NOW).unwrap();
        assert!(q.matches("Report-2026.PDF", false, 10, Some(NOW + 60)));
        assert!(
            !q.matches("Report.pdf", true, 0, Some(NOW + 60)),
            "a folder"
        );
        assert!(!q.matches("Report.pdf", false, 2 << 20, Some(NOW + 60)));
        assert!(!q.matches("Report.pdf", false, 10, Some(NOW - 60)));
        assert!(!q.matches("Report.pdf", false, 10, None));
        assert!(
            !q.matches("myreport.pdf", false, 10, Some(NOW)),
            "the pattern is the whole name"
        );
        let q = Query::parse("type:document log", NOW).unwrap();
        assert!(q.matches("syslog.txt", false, 1, None) && !q.matches("log.png", false, 1, None));
    }

    #[test]
    fn this_computer_is_searched_by_name_and_content() {
        let r = std::env::temp_dir().join(format!("telepad-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("a/deep/er")).unwrap();
        std::fs::write(r.join("a/notes.txt"), "first\nthe Due Date is today\n").unwrap();
        std::fs::write(r.join("a/deep/er/notes.md"), "nothing here").unwrap();
        std::fs::write(r.join("a/bin.txt"), b"due date\x00\x01").unwrap();
        std::fs::write(r.join("a/other.bin"), b"\x00\x01 nothing").unwrap();
        std::fs::create_dir(r.join("notes")).unwrap();
        let no = AtomicBool::new(false);
        let root = r.display().to_string();
        let run = |text: &str| {
            let q = Query::parse(text, NOW).unwrap();
            let mut hits = Vec::new();
            let st = local(&root, &q, &no, &mut |v| hits.extend(v));
            hits.sort_by(|a: &Hit, b: &Hit| a.name.cmp(&b.name));
            (hits, st)
        };
        let (h, _) = run("notes");
        let names: Vec<&str> = h.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["notes", "notes.md", "notes.txt"]);
        assert!(h[0].is_dir);
        assert_eq!(run("notes file:").0.len(), 2);
        let (h, st) = run("content:\"due date\"");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].line, Some((2, "the Due Date is today".into())));
        assert_eq!(st.binary, 1);
        let stop = AtomicBool::new(true);
        let q = Query::parse("notes", NOW).unwrap();
        assert!(local(&root, &q, &stop, &mut |_| {}).cancelled);
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn the_host_script_carries_the_search_as_data() {
        let q = Query::parse(r#"x content:"$(rm -rf /); `id` ' end""#, NOW).unwrap();
        let s = script("/srv/$(touch x)/a b", &q, "TPSEARCH_1").unwrap();
        // Values only between the here-document markers, never in the code.
        let code: String = s
            .split("<<'TPSEARCH_1'")
            .enumerate()
            .map(|(i, part)| {
                if i == 0 {
                    part
                } else {
                    part.split_once("\nTPSEARCH_1\n").map_or("", |p| p.1)
                }
            })
            .collect();
        assert!(
            !code.contains("rm -rf") && !code.contains("touch") && !code.contains("`id`"),
            "{code}"
        );
        assert!(s.contains("\n/srv/$(touch x)/a b\nTPSEARCH_1\n"));
        assert!(script("/a\nb", &q, "X").is_err());
        assert!(s.contains("-xdev") && s.contains("-path /proc"));
        assert!(!s.contains("sudo"));
    }

    #[test]
    fn host_lines_become_results() {
        let q = Query::parse("conf size:<1kb", NOW).unwrap();
        let mut st = Stats::default();
        let h = parse_line(
            "F|regular file|200|1797800000|/etc/my app.conf",
            &q,
            &mut st,
        )
        .unwrap();
        assert_eq!(
            (h.name.as_str(), h.size, h.mtime),
            ("my app.conf", 200, Some(1_797_800_000))
        );
        assert!(parse_line("F|regular file|2000|1|/etc/big.conf", &q, &mut st).is_none());
        assert!(
            parse_line("F|directory|4096|1|/etc/conf.d", &q, &mut st).is_none(),
            "size: files only"
        );
        let q = Query::parse("content:x", NOW).unwrap();
        let h = parse_line("M|/a/b.txt|12:has x | pipe", &q, &mut st).unwrap();
        assert_eq!(h.line, Some((12, "has x | pipe".into())));
        assert!(parse_line("M|/a/c.bin|Binary file /a/c.bin matches", &q, &mut st).is_none());
        parse_line("B|/a/huge.log", &q, &mut st);
        assert_eq!((st.binary, st.big), (1, 1));
        assert!(parse_line("garbage", &q, &mut st).is_none());
    }
}
