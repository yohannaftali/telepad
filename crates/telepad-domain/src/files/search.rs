//! Search in subfolders (#253): the query, what it matches, and hits.

/// Results kept; the search stops there and says so.
pub const MAX_HITS: usize = 2000;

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

pub fn bytes(text: &str) -> Option<u64> {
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

pub fn size(v: &str) -> Result<(u64, u64), String> {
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
pub fn days(y: i64, m: i64, d: i64) -> i64 {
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

pub fn modified(v: &str, now: i64) -> Result<(i64, i64), String> {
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
    pub fn hint(&self) -> String {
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
    /// Content not searched: binary, or larger than `CONTENT_MAX`.
    pub binary: usize,
    pub big: usize,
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
}
