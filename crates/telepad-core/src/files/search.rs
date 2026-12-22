//! Search below a folder (#253): a small query language, a walk of this
//! computer, and one fixed read-only `sh` script for a host. On a host the
//! search text and the folder travel as data in a quoted here-document,
//! never as part of a command; the script stays on one file system, skips
//! `/proc` and `/sys`, runs at low priority and is stopped on Cancel or
//! after [`TIME_LIMIT`].

pub use telepad_domain::files::search::*;

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::shell;
use crate::collector::SshSettings;
use crate::config::HostEntry;
/// A search ends after this long.
pub const TIME_LIMIT: Duration = Duration::from_secs(120);
/// Files larger than this are not searched for content.
pub const CONTENT_MAX: u64 = 8 * 1024 * 1024;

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
    let root_dev = device_of(std::path::Path::new(root));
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
pub(crate) fn device_of(p: &std::path::Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
pub(crate) fn device_of(_: &std::path::Path) -> Option<u64> {
    None
}

/// Other file systems, `/proc` and `/sys` are not entered.
pub(crate) fn skip_dir(p: &std::path::Path, root_dev: Option<u64>) -> bool {
    if p == std::path::Path::new("/proc") || p == std::path::Path::new("/sys") {
        return true;
    }
    root_dev.is_some() && device_of(p) != root_dev
}

#[cfg(windows)]
pub(crate) fn reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
pub(crate) fn reparse(_: &std::fs::Metadata) -> bool {
    false
}

/// The script for a host: fixed text, the values as data.
pub fn script(root: &str, q: &Query, end: &str) -> Result<String, String> {
    let mut s = String::from("LC_ALL=C; export LC_ALL\n");
    s += &shell::heredoc("R", root, end)?;
    s += &shell::heredoc("N", &q.hint(), end)?;
    s += &shell::heredoc("C", q.content.as_deref().unwrap_or(""), end)?;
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
    let script = script(root, q, &shell::marker("SEARCH"))?;
    let mut st = Stats::default();
    let batch = std::cell::RefCell::new(Vec::new());
    let mut last = Instant::now();
    let mut fail = None;
    let ran = shell::run(
        settings,
        host,
        &script,
        cancel,
        TIME_LIMIT + Duration::from_secs(5),
        &mut |line| {
            if let Some(e) = line.strip_prefix("E|") {
                fail = Some(e.to_string());
            } else if let Some(h) = parse_line(line, q, &mut st) {
                st.hits += 1;
                batch.borrow_mut().push(h);
            }
            st.hits < MAX_HITS
        },
        &mut || {
            if !batch.borrow().is_empty() && last.elapsed() > Duration::from_millis(200) {
                found(batch.take());
                last = Instant::now();
            }
        },
    )?;
    let rest = batch.take();
    if !rest.is_empty() {
        found(rest);
    }
    st.full = ran.stopped;
    st.denied = ran.denied().count();
    st.cancelled = ran.cancelled;
    st.timed_out = ran.timed_out;
    if let Some(e) = fail {
        return Err(e);
    }
    if !ran.ok() && st.hits == 0 && st.denied == 0 {
        return Err(ran.explain());
    }
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_811_200; // 2026-12-21 00:00 UTC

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
