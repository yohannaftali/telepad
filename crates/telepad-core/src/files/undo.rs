//! Undo and redo of file operations (#255). Every operation reports the
//! [`Change`]s it made; each can be taken back and made again. Before that
//! the item is looked at: when it is no longer as the operation left it, the
//! step is refused. Nothing is ever replaced, and only empty folders go.

use std::sync::atomic::{AtomicBool, Ordering};

use super::ops::{Fs, Report};
use super::transfer::Found;
use super::trash::{self, Binned};

/// One thing an operation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Renamed or moved inside one file system. `as_left`: what it looked
    /// like then.
    Renamed {
        from: String,
        to: String,
        as_left: Option<Found>,
    },
    /// Batch rename (#257): names in one folder, taken back together, as they
    /// may have been swapped. (Old name, new name, what it looked like.)
    RenamedMany {
        dir: String,
        items: Vec<(String, String, Option<Found>)>,
    },
    CreatedFolder(String),
    /// An empty file.
    CreatedFile(String),
    Mode {
        path: String,
        old: u32,
        new: u32,
    },
    /// Put into this computer's Recycle Bin.
    Binned {
        /// As the pane named it.
        path: String,
        bin: Binned,
    },
}

/// Unchanged as far as can be told: a file by size and time, a folder by
/// still being one (what is in it goes along).
fn unchanged(was: &Found, is: &Found) -> bool {
    was.dir == is.dir
        && was.link == is.link
        && (was.dir || (was.size == is.size && was.mtime == is.mtime))
}

fn rename_back(
    fs: &mut dyn Fs,
    from: &str,
    to: &str,
    as_left: Option<&Found>,
) -> Result<(), String> {
    let Some(is) = fs.probe(from)? else {
        return Err("it is gone".into());
    };
    if as_left.is_some_and(|was| !unchanged(was, &is)) {
        return Err("it was changed since".into());
    }
    // A name that differs only in case is the same file here.
    let same = fs.case_insensitive() && from.to_lowercase() == to.to_lowercase();
    if !same && fs.probe(to)?.is_some() {
        return Err(format!("{to} exists now"));
    }
    fs.rename(from, to)
}

fn set_mode(fs: &mut dyn Fs, path: &str, from: u32, to: u32) -> Result<(), String> {
    match fs.probe(path)? {
        None => Err("it is gone".into()),
        Some(f) if f.link => Err("it is a link now".into()),
        Some(f) if f.perm.is_some_and(|p| p & 0o7777 != from) => {
            Err("its permissions were changed since".into())
        }
        Some(_) => fs.chmod(path, to),
    }
}

impl Change {
    /// The item it is about, for messages.
    pub fn path(&self) -> &str {
        match self {
            Change::Renamed { to, .. } => to,
            Change::RenamedMany { dir, .. } => dir,
            Change::CreatedFolder(p) | Change::CreatedFile(p) => p,
            Change::Mode { path, .. } | Change::Binned { path, .. } => path,
        }
    }

    /// Take it back; the change to make again with [`Change::redo`].
    fn undo(&self, fs: &mut dyn Fs) -> Result<Change, String> {
        match self {
            Change::Renamed { from, to, as_left } => {
                rename_back(fs, to, from, as_left.as_ref())?;
            }
            Change::CreatedFolder(p) => match fs.probe(p)? {
                None => return Err("it is gone".into()),
                Some(f) if !f.dir => return Err("it is no folder any more".into()),
                Some(_) if !fs.list(p)?.is_empty() => {
                    return Err("the folder is no longer empty".into());
                }
                Some(_) => fs.rmdir(p)?,
            },
            Change::CreatedFile(p) => match fs.probe(p)? {
                None => return Err("it is gone".into()),
                Some(f) if f.dir || f.link || f.size > 0 => {
                    return Err("the file is no longer empty".into());
                }
                Some(_) => fs.unlink(p, &Default::default())?,
            },
            Change::Mode { path, old, new } => set_mode(fs, path, *new, *old)?,
            Change::RenamedMany { .. } => return Err("renamed together".into()),
            Change::Binned { bin, .. } => trash::restore(bin)?,
        }
        Ok(self.clone())
    }

    /// Make it again after an undo; the change to undo then.
    fn redo(&self, fs: &mut dyn Fs) -> Result<Change, String> {
        match self {
            Change::Renamed { from, to, as_left } => {
                rename_back(fs, from, to, as_left.as_ref())?;
            }
            Change::CreatedFolder(p) | Change::CreatedFile(p) => {
                if fs.probe(p)?.is_some() {
                    return Err("something of this name is there now".into());
                }
                match self {
                    Change::CreatedFolder(_) => fs.mkdir(p)?,
                    _ => fs.create(p)?,
                }
            }
            Change::Mode { path, old, new } => set_mode(fs, path, *old, *new)?,
            Change::RenamedMany { .. } => return Err("renamed together".into()),
            Change::Binned { path, .. } => {
                return Ok(Change::Binned {
                    path: path.clone(),
                    bin: trash::put(path)?,
                });
            }
        }
        Ok(self.clone())
    }
}

/// Take a batch rename back or make it again; what worked, and the errors.
fn many(
    fs: &mut dyn Fs,
    dir: &str,
    items: &[(String, String, Option<Found>)],
    redo: bool,
    cancel: &AtomicBool,
) -> (Option<Change>, Vec<String>) {
    let mut errors = Vec::new();
    let mut pairs = Vec::new();
    for (old, new, was) in items {
        let (from, to) = if redo { (old, new) } else { (new, old) };
        let path = fs.join(dir, from);
        match (fs.probe(&path), was) {
            (Err(e), _) => errors.push(e),
            (Ok(None), _) => errors.push(format!("{path}: it is gone")),
            (Ok(Some(is)), Some(was)) if !unchanged(was, &is) => {
                errors.push(format!("{path}: it was changed since"));
            }
            _ => pairs.push((from.clone(), to.clone())),
        }
    }
    let done = match super::batch::rename_all(fs, dir, &pairs, cancel) {
        Ok(d) => d,
        Err(e) => {
            errors.push(format!("{dir}: {e}"));
            return (None, errors);
        }
    };
    errors.extend(done.errors);
    let kept: Vec<_> = items
        .iter()
        .filter(|(old, new, _)| {
            let (from, to) = if redo { (old, new) } else { (new, old) };
            done.renamed.iter().any(|(a, b)| a == from && b == to)
        })
        .cloned()
        .collect();
    let change = (!kept.is_empty()).then(|| Change::RenamedMany {
        dir: dir.to_string(),
        items: kept,
    });
    (change, errors)
}

/// Undo an operation's changes, the last one first, or make them again in
/// order. The report's `changes` are those that worked, in the order the
/// operation made them; the others are named in `errors`.
pub fn apply(fs: &mut dyn Fs, changes: &[Change], redo: bool, cancel: &AtomicBool) -> Report {
    let mut r = Report::default();
    let mut one = |c: &Change| {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if let Change::RenamedMany { dir, items } = c {
            let (change, errors) = many(fs, dir, items, redo, cancel);
            r.done += usize::from(change.is_some());
            r.changes.extend(change);
            r.errors.extend(errors);
            return;
        }
        let done = if redo { c.redo(fs) } else { c.undo(fs) };
        match done {
            Ok(c) => {
                r.done += 1;
                r.changes.push(c);
            }
            Err(e) => r.errors.push(format!("{}: {e}", c.path())),
        }
    };
    if redo {
        changes.iter().for_each(&mut one);
    } else {
        changes.iter().rev().for_each(&mut one);
        r.changes.reverse();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::super::ops::{self, LocalFs};
    use super::*;
    use std::path::PathBuf;

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-undo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn go(changes: &[Change], redo: bool) -> Report {
        apply(&mut LocalFs, changes, redo, &AtomicBool::new(false))
    }

    #[test]
    fn rename_and_new_are_undone_and_made_again() {
        let r = root("rename");
        let dir = r.display().to_string();
        std::fs::write(r.join("a.txt"), "x").unwrap();
        let mut fs = LocalFs;
        let c = ops::rename(&mut fs, &dir, "a.txt", "b.txt", true).unwrap();
        let u = go(&c, false);
        assert_eq!((u.done, u.errors.len()), (1, 0), "{:?}", u.errors);
        assert!(r.join("a.txt").exists() && !r.join("b.txt").exists());
        let again = go(&u.changes, true);
        assert!(again.errors.is_empty() && r.join("b.txt").exists());
        // The old name was taken meanwhile: refused, nothing replaced.
        std::fs::write(r.join("a.txt"), "other").unwrap();
        let u = go(&c, false);
        assert!(u.errors[0].contains("exists now"), "{:?}", u.errors);
        assert_eq!(std::fs::read_to_string(r.join("a.txt")).unwrap(), "other");
        // The file was edited meanwhile: refused.
        std::fs::remove_file(r.join("a.txt")).unwrap();
        std::fs::write(r.join("b.txt"), "edited").unwrap();
        assert!(go(&c, false).errors[0].contains("changed since"));

        let c = ops::new_folder(&mut fs, &dir, "new", true).unwrap();
        std::fs::write(r.join("new/x"), "").unwrap();
        assert!(go(&c, false).errors[0].contains("no longer empty"));
        std::fs::remove_file(r.join("new/x")).unwrap();
        assert!(go(&c, false).errors.is_empty() && !r.join("new").exists());
        assert!(go(&c, false).errors[0].contains("it is gone"));
        let c = ops::new_file(&mut fs, &dir, "f.txt", true).unwrap();
        std::fs::write(r.join("f.txt"), "text").unwrap();
        assert!(go(&c, false).errors[0].contains("no longer empty"));
        std::fs::write(r.join("f.txt"), "").unwrap();
        assert!(go(&c, false).errors.is_empty() && !r.join("f.txt").exists());
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_batch_rename_with_a_swap_is_undone_together() {
        let r = root("batch");
        let dir = r.display().to_string();
        for n in ["a", "b", "c"] {
            std::fs::write(r.join(n), n).unwrap();
        }
        let p = |a: &str, b: &str| (a.to_string(), b.to_string());
        let pairs = [p("a", "b"), p("b", "a"), p("c", "d")];
        let no = AtomicBool::new(false);
        let c = ops::rename_many(&mut LocalFs, &dir, &pairs, true, &no).unwrap();
        let text = |n: &str| std::fs::read_to_string(r.join(n)).unwrap_or_default();
        assert_eq!((c.done, text("a"), text("d")), (3, "b".into(), "c".into()));
        // One was edited since: only that one stays.
        std::fs::write(r.join("d"), "edited").unwrap();
        let u = go(&c.changes, false);
        assert_eq!(u.errors.len(), 1, "{:?}", u.errors);
        assert_eq!((text("a"), text("b")), ("a".into(), "b".into()));
        assert!(r.join("d").exists());
        let again = go(&u.changes, true);
        assert!(again.errors.is_empty() && text("a") == "b" && text("b") == "a");
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_move_into_a_new_folder_is_undone_as_one() {
        let r = root("into");
        let dir = r.display().to_string();
        for n in ["a", "b"] {
            std::fs::write(r.join(n), n).unwrap();
        }
        let names = ["a".to_string(), "b".to_string()];
        let c = ops::move_into_new(&mut LocalFs, &dir, "box", &names, true).unwrap();
        assert!(r.join("box/a").exists() && c.changes.len() == 3);
        let u = go(&c.changes, false);
        assert!(u.errors.is_empty(), "{:?}", u.errors);
        assert!(r.join("a").exists() && r.join("b").exists() && !r.join("box").exists());
        let again = go(&u.changes, true);
        assert!(again.errors.is_empty(), "{:?}", again.errors);
        assert!(r.join("box/a").exists() && r.join("box/b").exists());
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn permissions_go_back_to_what_each_item_had() {
        use std::os::unix::fs::PermissionsExt;
        let r = root("mode");
        let dir = r.display().to_string();
        std::fs::create_dir(r.join("d")).unwrap();
        let mode = |n: &str| std::fs::metadata(r.join(n)).unwrap().permissions().mode() & 0o777;
        let set = |n: &str, m| {
            std::fs::set_permissions(r.join(n), std::fs::Permissions::from_mode(m)).unwrap();
        };
        for (n, m) in [("d/x.sh", 0o750), ("d/y.txt", 0o604)] {
            std::fs::write(r.join(n), "").unwrap();
            set(n, m);
        }
        set("d", 0o711);
        let mut fs = LocalFs;
        let items = fs.list(&dir).unwrap();
        let no = AtomicBool::new(false);
        let c = ops::chmod(&mut fs, &dir, &items, 0o755, true, &no);
        assert_eq!(c.changes.len(), 3);
        assert_eq!((mode("d"), mode("d/x.sh")), (0o755, 0o755));
        let u = go(&c.changes, false);
        assert!(u.errors.is_empty(), "{:?}", u.errors);
        assert_eq!(
            (mode("d"), mode("d/x.sh"), mode("d/y.txt")),
            (0o711, 0o750, 0o604)
        );
        let again = go(&u.changes, true);
        assert_eq!(mode("d"), 0o755);
        set("d/x.sh", 0o700);
        let u = go(&again.changes, false);
        assert_eq!(u.errors.len(), 1, "changed since: left alone");
        assert_eq!(mode("d/x.sh"), 0o700);
        std::fs::remove_dir_all(&r).unwrap();
    }

    /// Uses this computer's real Recycle Bin / Trash, so only on request:
    /// `TELEPAD_TEST_TRASH=1`. It takes its own items out again.
    #[test]
    fn deleted_items_come_back_from_the_bin() {
        if std::env::var_os("TELEPAD_TEST_TRASH").is_none() {
            eprintln!("TELEPAD_TEST_TRASH not set: skipped");
            return;
        }
        let r = root("bin");
        let dir = r.display().to_string();
        std::fs::create_dir(r.join("site")).unwrap();
        std::fs::write(r.join("site/a.txt"), "one").unwrap();
        std::fs::write(r.join("b ünï.txt"), "two").unwrap();
        let mut fs = LocalFs;
        let no = AtomicBool::new(false);
        let items = fs.list(&dir).unwrap();
        let c = ops::recycle(&mut fs, &dir, &items, &no);
        assert_eq!((c.done, c.refused.len()), (2, 0), "{:?}", c.refused);
        assert!(!r.join("site").exists() && !r.join("b ünï.txt").exists());
        if !trash::CAN_RESTORE {
            assert!(c.changes.is_empty());
            return;
        }
        // Something took a name meanwhile: that one stays in the bin.
        std::fs::write(r.join("b ünï.txt"), "new").unwrap();
        let u = go(&c.changes, false);
        assert_eq!((u.done, u.errors.len()), (1, 1), "{:?}", u.errors);
        assert_eq!(
            std::fs::read_to_string(r.join("site/a.txt")).unwrap(),
            "one"
        );
        assert_eq!(std::fs::read_to_string(r.join("b ünï.txt")).unwrap(), "new");
        std::fs::remove_file(r.join("b ünï.txt")).unwrap();
        assert_eq!(go(&c.changes, false).done, 1, "the other one now");
        assert_eq!(std::fs::read_to_string(r.join("b ünï.txt")).unwrap(), "two");
        // Again, and back: nothing of the test stays in the bin.
        let again = go(&u.changes, true);
        assert!(!r.join("site").exists(), "{:?}", again.errors);
        assert_eq!(go(&again.changes, false).done, 1);
        // A link goes itself; what it leads to stays.
        #[cfg(unix)]
        std::os::unix::fs::symlink(r.join("site"), r.join("link")).unwrap();
        #[cfg(windows)]
        {
            let s = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([r.join("link"), r.join("site")])
                .output()
                .unwrap();
            assert!(s.status.success());
        }
        let link: Vec<_> = fs.list(&dir).unwrap();
        let link: Vec<_> = link.into_iter().filter(|e| e.name == "link").collect();
        let c = ops::recycle(&mut fs, &dir, &link, &no);
        assert_eq!(c.done, 1, "{:?}", c.refused);
        assert!(r.join("site/a.txt").exists() && !r.join("link").exists());
        assert!(go(&c.changes, false).errors.is_empty());
        let _ = fs.unlink(&fs.join(&dir, "link"), &link[0]);
        assert!(r.join("site/a.txt").exists());
        std::fs::remove_dir_all(&r).unwrap();
    }
}
