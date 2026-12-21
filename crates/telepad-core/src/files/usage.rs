//! Folder sizes and disk use (#259): what is below a folder, largest
//! first. This computer is walked directly; a host runs one fixed
//! read-only `sh` script (`find -xdev` + `stat`, the folder as data, low
//! priority, time limit), and over SFTP when its `stat` is not the GNU /
//! BusyBox one. Links are counted, never followed; folders that cannot be
//! read are counted and marked, so an incomplete size says so.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::shell;
use crate::collector::SshSettings;
use crate::config::HostEntry;

/// A scan ends after this long.
pub const TIME_LIMIT: Duration = Duration::from_secs(300);
/// Items walked at most; past it the result is marked incomplete.
pub const MAX_ITEMS: u64 = 2_000_000;
/// Files kept by name per folder; the rest are summed into one row.
pub const FILES_KEPT: usize = 50;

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
    /// The files of a folder past [`FILES_KEPT`], summed: `name` says how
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
    /// Stopped at [`MAX_ITEMS`].
    pub full: bool,
}

impl Scan {
    /// Not every byte below was counted.
    pub fn partial(&self) -> bool {
        self.cancelled || self.timed_out || self.full || self.root.denied > 0
    }
}

/// Collects items by path below `root` and turns them into a [`Node`].
#[derive(Default)]
struct Builder {
    /// Folder (relative path, `""` = root) → its files and subfolders.
    dirs: BTreeMap<String, Dir>,
    items: u64,
}

#[derive(Default)]
struct Dir {
    files: Vec<(String, u64)>,
    subdirs: Vec<String>,
    denied: bool,
}

fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

impl Builder {
    fn add(&mut self, rel: &str, is_dir: bool, size: u64) {
        self.items += 1;
        let (parent, name) = split(rel);
        let d = self.dirs.entry(parent.to_string()).or_default();
        if is_dir {
            d.subdirs.push(name.to_string());
            self.dirs.entry(rel.to_string()).or_default();
        } else {
            d.files.push((name.to_string(), size));
        }
    }

    fn denied(&mut self, rel: &str) {
        self.dirs.entry(rel.to_string()).or_default().denied = true;
        if !rel.is_empty() {
            let (parent, name) = split(rel);
            let d = self.dirs.entry(parent.to_string()).or_default();
            if !d.subdirs.iter().any(|s| s == name) {
                d.subdirs.push(name.to_string());
            }
        }
    }

    fn build(mut self, name: &str) -> Node {
        let mut n = self.node("", name);
        n.dirs = n.dirs.saturating_sub(1);
        n
    }

    fn node(&mut self, rel: &str, name: &str) -> Node {
        let d = self.dirs.remove(rel).unwrap_or_default();
        let mut n = Node {
            name: name.to_string(),
            is_dir: true,
            dirs: 1,
            denied: u64::from(d.denied),
            ..Default::default()
        };
        for sub in d.subdirs {
            let p = if rel.is_empty() {
                sub.clone()
            } else {
                format!("{rel}/{sub}")
            };
            let c = self.node(&p, &sub);
            n.bytes += c.bytes;
            n.files += c.files;
            n.dirs += c.dirs;
            n.denied += c.denied;
            n.children.push(c);
        }
        let mut files = d.files;
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        n.files += files.len() as u64;
        let rest = files.split_off(files.len().min(FILES_KEPT));
        for (name, size) in files {
            n.bytes += size;
            n.children.push(Node {
                name,
                bytes: size,
                files: 1,
                ..Default::default()
            });
        }
        if !rest.is_empty() {
            let bytes = rest.iter().map(|f| f.1).sum();
            n.bytes += bytes;
            n.children.push(Node {
                name: format!("{} more files", rest.len()),
                bytes,
                files: rest.len() as u64,
                rest: true,
                ..Default::default()
            });
        }
        n.children
            .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        n
    }
}

fn base_name(path: &str) -> String {
    let t = path.trim_end_matches(['/', '\\']);
    let n = t.rsplit(['/', '\\']).next().unwrap_or(t);
    if n.is_empty() {
        path.to_string()
    } else {
        n.to_string()
    }
}

/// Scan a folder of this computer.
pub fn local(root: &str, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Scan {
    use std::path::{Path, PathBuf};
    let start = Instant::now();
    let mut b = Builder::default();
    let mut scan = Scan::default();
    let root_dev = super::search::device_of(Path::new(root));
    let mut stack: Vec<(PathBuf, String)> = vec![(PathBuf::from(root), String::new())];
    let mut last = Instant::now();
    'walk: while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            b.denied(&rel);
            continue;
        };
        for e in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                scan.cancelled = true;
                break 'walk;
            }
            if start.elapsed() > TIME_LIMIT {
                scan.timed_out = true;
                break 'walk;
            }
            if b.items >= MAX_ITEMS {
                scan.full = true;
                break 'walk;
            }
            let Ok(m) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let link = m.file_type().is_symlink() || super::search::reparse(&m);
            if m.is_dir() && !link {
                b.add(&r, true, 0);
                if !super::search::skip_dir(&e.path(), root_dev) {
                    stack.push((e.path(), r));
                }
            } else {
                b.add(&r, false, m.len());
            }
            if last.elapsed() > Duration::from_millis(250) {
                progress(b.items);
                last = Instant::now();
            }
        }
    }
    scan.root = b.build(&base_name(root));
    scan
}

/// The script for a host: `find` + `stat`, the folder as data.
pub fn script(root: &str, end: &str) -> Result<String, String> {
    let mut s = String::from("LC_ALL=C; export LC_ALL\nTL=300\n");
    s += &shell::heredoc("R", root, end)?;
    s += r#"cd -- "$R" 2>/dev/null || { echo "E|cannot open $R"; exit 3; }
stat -c %s . >/dev/null 2>&1 || { echo "X|stat"; exit 0; }
"#;
    s += shell::SLOW;
    s += r#"$T $P find "$R" -mindepth 1 -xdev \( -path /proc -o -path /sys \) -prune -o -exec stat -c '%F|%s|%n' -- {} +
exit 0
"#;
    Ok(s)
}

/// The path below `root` of a line's path (`None`: not below it).
fn relative<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    let r = root.trim_end_matches('/');
    let rest = path.strip_prefix(r)?;
    rest.strip_prefix('/').filter(|x| !x.is_empty())
}

/// The folder of a `find` "Permission denied" line, GNU or BusyBox.
fn denied_path(line: &str) -> Option<&str> {
    let s = line.strip_prefix("find: ")?;
    let s = s.strip_suffix(": Permission denied")?;
    Some(s.trim_matches(['\'', '‘', '’', '`']))
}

/// Scan a folder of a host. `Ok(None)`: its `stat` cannot be used, scan
/// over SFTP with [`over_sftp`].
pub fn remote(
    settings: &SshSettings,
    host: &HostEntry,
    root: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Option<Scan>, String> {
    let script = script(root, &shell::marker("USAGE"))?;
    let mut b = Builder::default();
    let mut fail = None;
    let mut no_stat = false;
    let mut last = Instant::now();
    let items = std::cell::Cell::new(0u64);
    let ran = shell::run(
        settings,
        host,
        &script,
        cancel,
        TIME_LIMIT + Duration::from_secs(5),
        &mut |line| {
            if let Some(e) = line.strip_prefix("E|") {
                fail = Some(e.to_string());
            } else if line == "X|stat" {
                no_stat = true;
            } else {
                let mut f = line.splitn(3, '|');
                if let (Some(kind), Some(size), Some(path)) = (f.next(), f.next(), f.next())
                    && let Some(rel) = relative(root, path)
                {
                    let is_dir = kind == "directory";
                    b.add(
                        rel,
                        is_dir,
                        if is_dir { 0 } else { size.parse().unwrap_or(0) },
                    );
                    items.set(b.items);
                }
            }
            b.items < MAX_ITEMS
        },
        &mut || {
            if last.elapsed() > Duration::from_millis(250) {
                progress(items.get());
                last = Instant::now();
            }
        },
    )?;
    if let Some(e) = fail {
        return Err(e);
    }
    if no_stat {
        return Ok(None);
    }
    let denied: Vec<String> = ran
        .denied()
        .filter_map(denied_path)
        .filter_map(|p| {
            relative(root, p)
                .map(str::to_string)
                .or((p == root).then(String::new))
        })
        .collect();
    if !ran.ok() && b.items == 0 && denied.is_empty() {
        return Err(ran.explain());
    }
    for d in &denied {
        b.denied(d);
    }
    Ok(Some(Scan {
        root: b.build(&base_name(root)),
        cancelled: ran.cancelled,
        timed_out: ran.timed_out,
        full: ran.stopped,
    }))
}

/// Scan through any [`super::ops::Fs`] (SFTP on a host whose `stat` is not
/// usable). Links are not followed.
pub fn over_sftp(
    fs: &mut dyn super::ops::Fs,
    root: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Scan {
    let start = Instant::now();
    let mut b = Builder::default();
    let mut scan = Scan::default();
    let mut stack = vec![(root.to_string(), String::new())];
    let mut last = Instant::now();
    'walk: while let Some((dir, rel)) = stack.pop() {
        let Ok(list) = fs.list(&dir) else {
            b.denied(&rel);
            continue;
        };
        for e in list {
            if cancel.load(Ordering::Relaxed) {
                scan.cancelled = true;
                break 'walk;
            }
            if start.elapsed() > TIME_LIMIT {
                scan.timed_out = true;
                break 'walk;
            }
            if b.items >= MAX_ITEMS {
                scan.full = true;
                break 'walk;
            }
            let r = if rel.is_empty() {
                e.name.clone()
            } else {
                format!("{rel}/{}", e.name)
            };
            let is_dir = e.kind == super::Kind::Dir;
            b.add(&r, is_dir, if is_dir { 0 } else { e.size });
            if is_dir {
                stack.push((fs.join(&dir, &e.name), r));
            }
            if last.elapsed() > Duration::from_millis(250) {
                progress(b.items);
                last = Instant::now();
            }
        }
    }
    scan.root = b.build(&base_name(root));
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Node {
        let mut b = Builder::default();
        b.add("a", true, 0);
        b.add("a/x.bin", false, 100);
        b.add("a/b", true, 0);
        b.add("a/b/y", false, 7);
        b.add("small.txt", false, 3);
        b.add("big.iso", false, 500);
        b.denied("locked");
        b.build("root")
    }

    #[test]
    fn a_tree_sums_and_orders_largest_first() {
        let t = tree();
        assert_eq!((t.bytes, t.files, t.dirs, t.denied), (610, 4, 3, 1));
        let names: Vec<&str> = t.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["big.iso", "a", "small.txt", "locked"]);
        let a = t.at(&["a".into()]).unwrap();
        assert_eq!((a.bytes, a.files, a.dirs), (107, 2, 2));
        assert_eq!(t.at(&["a".into(), "b".into()]).unwrap().bytes, 7);
        assert!(t.at(&["big.iso".into()]).is_none(), "files are not folders");
        assert_eq!(t.at(&["locked".into()]).unwrap().denied, 1);
        assert!(t.total().children.is_empty());
    }

    #[test]
    fn many_files_are_summed_past_the_kept_ones() {
        let mut b = Builder::default();
        for i in 0..(FILES_KEPT as u64 + 10) {
            b.add(&format!("f{i}"), false, i + 1);
        }
        let t = b.build("r");
        assert_eq!(t.children.len(), FILES_KEPT + 1);
        let rest = t.children.iter().find(|c| c.rest).unwrap();
        assert_eq!((rest.files, rest.bytes), (10, (1..=10).sum()));
        assert_eq!(rest.name, "10 more files");
        assert_eq!(t.files, FILES_KEPT as u64 + 10);
    }

    #[test]
    fn host_lines_and_denied_folders() {
        assert_eq!(relative("/srv/", "/srv/a/b"), Some("a/b"));
        assert_eq!(relative("/srv", "/srvx/a"), None);
        assert_eq!(relative("/", "/etc"), Some("etc"));
        assert_eq!(
            denied_path("find: '/srv/locked': Permission denied"),
            Some("/srv/locked")
        );
        assert_eq!(
            denied_path("find: /srv/locked: Permission denied"),
            Some("/srv/locked")
        );
        assert_eq!(denied_path("ssh: refused"), None);
        let s = script("/a $(touch x)", "TPU").unwrap();
        assert!(s.contains("\n/a $(touch x)\nTPU\n") && s.contains("-xdev"));
        assert!(!s.contains("sudo"));
    }

    #[test]
    fn this_computer_is_scanned_without_following_links() {
        let r = std::env::temp_dir().join(format!("telepad-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("a/b")).unwrap();
        std::fs::write(r.join("a/one"), [0u8; 1000]).unwrap();
        std::fs::write(r.join("a/b/two"), [0u8; 24]).unwrap();
        std::fs::write(r.join("top"), [0u8; 5]).unwrap();
        let no = AtomicBool::new(false);
        let s = local(&r.display().to_string(), &no, &mut |_| {});
        assert!(!s.partial(), "{s:?}");
        assert_eq!((s.root.bytes, s.root.files, s.root.dirs), (1029, 3, 2));
        assert_eq!(s.root.children[0].name, "a");
        let yes = AtomicBool::new(true);
        assert!(local(&r.display().to_string(), &yes, &mut |_| {}).cancelled);
        std::fs::remove_dir_all(&r).unwrap();
    }
}
