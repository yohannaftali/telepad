//! Copy or move items between two computers, or inside one (#254): this
//! computer and hosts over SFTP, in any pair. Data between two hosts runs
//! through this computer. No command runs on a host.
//!
//! Inside one file system a move is a rename. Everything else is a copy and,
//! for a move, the original is deleted only once its copy is complete and
//! has the size that was sent. Whatever is skipped or fails stays where it was.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use super::transfer::{Decision, Event, Item, MAX_ITEMS, Options, Remote, Source, convert_eol};
use super::undo::Change;
use super::{Entry, Kind, ops};

/// What to copy or move, and where to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    /// Paths on the source computer.
    pub sources: Vec<Source>,
    /// Folder on the target computer.
    pub dest: String,
    pub mv: bool,
    /// Source and target are the same computer.
    pub same: bool,
    /// The target is this computer (its rules for names apply).
    pub to_local: bool,
    /// Transfer settings; between two computers only. Inside one computer
    /// every byte and every folder goes along.
    pub opts: Options,
}

impl Job {
    fn excluded(&self, name: &str) -> bool {
        !self.same && self.opts.excluded(name)
    }
}

/// What [`run`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub copied: usize,
    pub skipped: usize,
    pub failed: usize,
    /// Items moved by a rename that replaced nothing: these can be moved
    /// back (#255).
    pub renamed: Vec<Change>,
    /// Source folders of a move that are still there: not everything in them
    /// was moved.
    pub kept: Vec<String>,
}

/// `path` is `dir` or below it. `ci`: names differing in case are the same.
pub fn inside(path: &str, dir: &str, ci: bool) -> bool {
    let norm = |p: &str| {
        let p = if ci {
            p.replace('\\', "/").to_lowercase()
        } else {
            p.to_string()
        };
        format!("{}/", p.trim_end_matches('/'))
    };
    norm(path).starts_with(&norm(dir))
}

/// `name - Copy`, `name - Copy (2)` …, the first that is not `taken`; the
/// extension of a file stays at the end.
pub fn copy_name(
    name: &str,
    is_dir: bool,
    taken: &mut dyn FnMut(&str) -> Result<bool, String>,
) -> Result<String, String> {
    let dot = if is_dir { None } else { name.rfind('.') };
    let (stem, ext) = match dot {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 1..1000 {
        let c = match n {
            1 => format!("{stem} - Copy{ext}"),
            n => format!("{stem} - Copy ({n}){ext}"),
        };
        if !taken(&c)? {
            return Ok(c);
        }
    }
    Err(format!("{name}: too many copies"))
}

struct Planner<'a> {
    a: &'a mut (dyn Remote + 'a),
    /// `None`: the same computer (and connection) as `a`.
    b: Option<&'a mut (dyn Remote + 'a)>,
    job: &'a Job,
    /// Moves are renames.
    rename: bool,
    cancel: &'a AtomicBool,
    out: Vec<Item>,
}

fn refuse(mut it: Item, why: &str) -> Item {
    it.refuse = Some(why.to_string());
    it
}

impl Planner<'_> {
    fn b(&mut self) -> &mut dyn Remote {
        match &mut self.b {
            Some(b) => *b,
            None => self.a,
        }
    }

    fn push(&mut self, it: Item) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if self.out.len() >= MAX_ITEMS {
            return Err(format!(
                "More than {MAX_ITEMS} files and folders; take a smaller folder"
            ));
        }
        self.out.push(it);
        Ok(())
    }

    /// One item and, when it is not renamed as a whole, everything in it.
    fn walk(&mut self, src: &str, dst: &str, label: &str, e: &Entry) -> Result<(), String> {
        let is_dir = e.kind == Kind::Dir;
        let mut it = Item {
            src: src.into(),
            dst: dst.into(),
            label: label.into(),
            is_dir,
            size: if is_dir { 0 } else { e.size },
            mtime: e.mtime,
            perm: e.perm.map(|p| p & 0o7777),
            ..Default::default()
        };
        if self.job.to_local
            && !self.job.same
            && let Err(why) = ops::check_name(&e.name, true)
        {
            return self.push(refuse(it, &why));
        }
        let found = self.b().probe(dst)?;
        if let Some(f) = found {
            if f.dir != is_dir {
                let why = if f.dir {
                    "a folder of this name is there"
                } else {
                    "a file of this name is there"
                };
                return self.push(refuse(it, why));
            }
            it.exists = Some((f.size, f.mtime));
        }
        if self.rename && (!is_dir || found.is_none()) {
            it.whole = true;
            return self.push(it);
        }
        if e.kind == Kind::Link {
            if self.job.mv {
                return self.push(refuse(it, "a link is not moved to another place"));
            }
            // A copy of a link is a copy of the file it points to.
            match self.a.stat(src) {
                Ok(m) if !e.link_dir => (it.size, it.mtime, it.perm) = m,
                _ => return self.push(refuse(it, "a link that leads to no file")),
            }
        }
        if e.kind == Kind::Other {
            return self.push(refuse(it, "not a file or a folder"));
        }
        if !is_dir {
            return self.push(it);
        }
        it.label.push('/');
        self.push(it)?;
        for c in self.a.list(src)? {
            // Inside a folder, links to folders are left out of a copy (no
            // loops); a move says that they stay.
            let skip = c.kind == Kind::Link && c.link_dir && !self.job.mv;
            if skip || (c.is_dir() && self.job.excluded(&c.name)) {
                continue;
            }
            let (s, d) = (self.a.join(src, &c.name), self.b().join(dst, &c.name));
            self.walk(&s, &d, &format!("{label}/{}", c.name), &c)?;
        }
        Ok(())
    }
}

/// Expand the sources into items. `b`: the target computer, `None` when it
/// is the source computer. Nothing changes yet.
pub fn plan(
    a: &mut dyn Remote,
    b: Option<&mut dyn Remote>,
    job: &Job,
    cancel: &AtomicBool,
) -> Result<Vec<Item>, String> {
    let ci = job.same && job.to_local && cfg!(windows);
    let mut p = Planner {
        a,
        b: b.map(|b| b as _),
        job,
        rename: false,
        cancel,
        out: Vec::new(),
    };
    // Names given to copies made beside their originals in this run.
    let mut names: Vec<String> = Vec::new();
    for (src, _) in &job.sources {
        let name = p.a.name(src);
        let Some(f) = p.a.probe(src)? else {
            p.push(Item {
                src: src.clone(),
                label: name,
                refuse: Some("it is gone".into()),
                ..Default::default()
            })?;
            continue;
        };
        let mut dst = p.b().join(&job.dest, &name);
        if job.same {
            let here = inside(&dst, src, ci) && inside(src, &dst, ci);
            if here && job.mv {
                continue;
            }
            if f.dir && inside(&job.dest, src, ci) {
                return Err(format!(
                    "{name}: a folder cannot be put into itself ({})",
                    job.dest
                ));
            }
            if here {
                let n = copy_name(&name, f.dir, &mut |c| {
                    let t = p.a.join(&job.dest, c);
                    Ok(names.iter().any(|n| n == c) || p.a.probe(&t)?.is_some())
                })?;
                dst = p.a.join(&job.dest, &n);
                names.push(n);
            }
        }
        // The folder the item is in, for the file system question.
        let dir = src.strip_suffix(name.as_str()).filter(|d| !d.is_empty());
        p.rename = job.same && job.mv && p.a.same_fs(dir.unwrap_or(src), &job.dest);
        let mut e = Entry {
            name: name.clone(),
            kind: match (f.dir, f.link) {
                (true, _) => Kind::Dir,
                (_, true) => Kind::Link,
                _ => Kind::File,
            },
            size: f.size,
            mtime: f.mtime,
            ..Default::default()
        };
        if e.kind == Kind::File {
            (e.size, e.mtime, e.perm) = p.a.stat(src)?;
        } else if f.link && !job.mv && p.a.list(src).is_ok() {
            // A link to a folder picked itself: a copy of that folder.
            e.kind = Kind::Dir;
        }
        p.walk(src, &dst, &name, &e)?;
    }
    Ok(p.out)
}

/// Put `from` in the place of `to`, which exists. If that fails, what was
/// there is still there.
fn replace(fs: &mut dyn Remote, from: &str, to: &str) -> Result<(), String> {
    let old = format!("{to}.telepad-old");
    if fs.probe(&old)?.is_some() {
        return Err(format!("{old} is in the way"));
    }
    fs.rename(to, &old)?;
    if let Err(e) = fs.rename(from, to) {
        return Err(match fs.rename(&old, to) {
            Ok(()) => e,
            Err(back) => format!("{e}; the old file is now {old} ({back})"),
        });
    }
    fs.remove(&old)
        .map_err(|e| format!("done, but {old} could not be deleted: {e}"))
}

/// Stream `src` of `a` into `dst` of `b`; the bytes that arrived.
fn stream(
    a: &mut dyn Remote,
    b: &mut dyn Remote,
    it: &Item,
    dst: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<u64, String> {
    let mut sent = 0u64;
    let (mut r, mut w) = std::io::pipe().map_err(|e| e.to_string())?;
    let (read, written) = std::thread::scope(|s| {
        let reader = s.spawn(move || {
            let mut n = 0u64;
            a.get(&it.src, &mut w, cancel, &mut |x| n += x).map(|()| n)
        });
        let written = b.put(&mut r, dst, it.perm, cancel, &mut |n| {
            sent += n;
            progress(n);
        });
        if written.is_err() {
            // Take the rest, so the reader ends in order and its connection
            // can go on with the next file.
            let mut rest = vec![0u8; 64 * 1024];
            while r.read(&mut rest).is_ok_and(|n| n > 0) {}
        }
        let read = reader
            .join()
            .unwrap_or_else(|_| Err("the copy stopped unexpectedly".into()));
        (read, written)
    });
    written?;
    match read? {
        n if n == sent => Ok(sent),
        n => Err(format!("only {sent} of {n} bytes arrived")),
    }
}

/// Copy one file to `<dst>.telepad-part`, check its size and put it in place.
fn copy_file(
    a: &mut dyn Remote,
    b: &mut dyn Remote,
    it: &Item,
    text: bool,
    verify: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), String> {
    use super::checksum::{DIFFERS, Hasher};
    let part = format!("{}.telepad-part", it.dst);
    let result = (|| {
        // Verify (#256): what should arrive, against what did.
        let mut want = Hasher::default();
        let sent = if text {
            let mut bytes = Vec::new();
            a.get(&it.src, &mut bytes, cancel, &mut |_| {})?;
            let bytes = convert_eol(&bytes, b.crlf()).unwrap_or(bytes);
            b.put(&mut bytes.as_slice(), &part, it.perm, cancel, progress)?;
            if verify {
                std::io::Write::write_all(&mut want, &bytes).map_err(|e| e.to_string())?;
            }
            bytes.len() as u64
        } else {
            stream(a, b, it, &part, cancel, progress)?
        };
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".to_string());
        }
        let size = b.probe(&part)?.map(|f| f.size);
        if size != Some(sent) {
            return Err(format!(
                "the copy has {} bytes instead of {sent}",
                size.unwrap_or(0)
            ));
        }
        // Before it is put in place: a move deletes the original after this.
        if verify {
            if !text {
                a.get(&it.src, &mut want, cancel, &mut |_| {})?;
            }
            let mut got = Hasher::default();
            b.get(&part, &mut got, cancel, &mut |_| {})?;
            if want.finish("").sha256 != got.finish("").sha256 {
                return Err(DIFFERS.to_string());
            }
        }
        if let Some(m) = it.mtime {
            b.set_mtime(&part, m);
        }
        if it.exists.is_some() {
            replace(b, &part, &it.dst)
        } else if b.probe(&it.dst)?.is_some() {
            Err("something of this name appeared meanwhile".to_string())
        } else {
            b.rename(&part, &it.dst)
        }
    })();
    if result.is_err() {
        let _ = b.remove(&part);
    }
    result
}

fn rename_whole(a: &mut dyn Remote, it: &Item) -> Result<(), String> {
    if it.exists.is_some() {
        return replace(a, &it.src, &it.dst);
    }
    match a.probe(&it.dst)? {
        None => a.rename(&it.src, &it.dst),
        Some(_) => Err("something of this name appeared meanwhile".into()),
    }
}

/// Do what was planned; a failed item does not stop the rest. `a` and `b`
/// are two connections, also when they lead to the same computer.
pub fn run(
    a: &mut dyn Remote,
    b: &mut dyn Remote,
    job: &Job,
    items: &[Item],
    decisions: &HashMap<usize, Decision>,
    cancel: &AtomicBool,
    events: &mut dyn FnMut(Event),
) -> Outcome {
    let mut o = Outcome::default();
    for (i, it) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        events(Event::Start(i));
        let r = if let Some(why) = &it.refuse {
            Err(why.clone())
        } else if it.is_dir && !it.whole {
            match it.exists {
                Some(_) => Ok(false),
                None => b.mkdir(&it.dst).map(|()| true),
            }
        } else if !it.should_copy(decisions.get(&i).copied()) {
            Ok(false)
        } else if it.whole {
            rename_whole(a, it).map(|()| {
                events(Event::Bytes(it.size));
                if it.exists.is_none() {
                    o.renamed.push(Change::Renamed {
                        from: it.src.clone(),
                        to: it.dst.clone(),
                        as_left: a.probe(&it.dst).ok().flatten(),
                    });
                }
                true
            })
        } else {
            let text = !job.same && job.opts.text_for(&a.name(&it.src), it.size);
            // Keep both (#256): a free name beside the one there.
            let keep;
            let it = if it.exists.is_some() && decisions.get(&i) == Some(&Decision::KeepBoth) {
                let dst = super::transfer::free_name(&it.dst, &mut |p| {
                    b.probe(p).ok().flatten().is_some()
                });
                keep = Item {
                    dst,
                    exists: None,
                    ..it.clone()
                };
                &keep
            } else {
                it
            };
            let copied = copy_file(a, b, it, text, job.opts.verify, cancel, &mut |n| {
                events(Event::Bytes(n))
            });
            copied.and_then(|()| match job.mv {
                true => a
                    .remove(&it.src)
                    .map(|()| true)
                    .map_err(|e| format!("copied, but the original stays: {e}")),
                false => Ok(true),
            })
        };
        let r = r.map_err(|e| super::error::FileError::after(cancel, e));
        match &r {
            Ok(true) => o.copied += 1,
            Ok(false) => o.skipped += 1,
            Err(_) => o.failed += 1,
        }
        events(Event::Done(i, r));
    }
    if job.mv && !cancel.load(Ordering::Relaxed) {
        // Folders whose contents went one by one, the deepest first. Only
        // empty ones go: `rmdir` refuses the others.
        for it in items.iter().rev() {
            let folder = it.is_dir && !it.whole && it.refuse.is_none();
            if folder && a.rmdir(&it.src).is_err() {
                o.kept.push(it.src.clone());
            }
        }
        o.kept.reverse();
    }
    o
}

#[cfg(test)]
mod tests {
    use super::super::transfer::ThisComputer;
    use super::*;
    use std::path::{Path, PathBuf};

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-between-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn text(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_else(|_| "(none)".into())
    }

    fn job(sources: &[&Path], dest: &Path, mv: bool, same: bool) -> Job {
        Job {
            sources: sources
                .iter()
                .map(|p| (p.display().to_string(), p.is_dir()))
                .collect(),
            dest: dest.display().to_string(),
            mv,
            same,
            to_local: true,
            ..Default::default()
        }
    }

    fn go(job: &Job, d: Option<Decision>) -> (Vec<Item>, Outcome, Vec<String>) {
        let no = AtomicBool::new(false);
        let (mut a, mut b) = (ThisComputer, ThisComputer);
        let other: Option<&mut dyn Remote> = if job.same { None } else { Some(&mut b) };
        let items = plan(&mut a, other, job, &no).unwrap();
        let decisions = d
            .map(|d| (0..items.len()).map(|i| (i, d)).collect())
            .unwrap_or_default();
        let mut errors = Vec::new();
        let mut b = ThisComputer;
        let o = run(&mut a, &mut b, job, &items, &decisions, &no, &mut |e| {
            if let Event::Done(i, Err(e)) = e {
                errors.push(format!("{}: {e}", items[i].label));
            }
        });
        (items, o, errors)
    }

    #[test]
    fn copies_get_free_names() {
        let taken = ["a - Copy.txt", "a - Copy (2).txt"];
        let name = |n: &str, dir| copy_name(n, dir, &mut |c| Ok(taken.contains(&c))).unwrap();
        assert_eq!(name("a.txt", false), "a - Copy (3).txt");
        assert_eq!(name("b.tar.gz", false), "b.tar - Copy.gz");
        assert_eq!(name("v1.2", true), "v1.2 - Copy");
        assert_eq!(name(".env", false), ".env - Copy");
        assert!(copy_name("x", false, &mut |_| Err("gone".into())).is_err());
    }

    #[test]
    fn inside_compares_whole_folder_names() {
        assert!(inside("/srv/www/a", "/srv/www", false));
        assert!(inside("/srv/www", "/srv/www/", false));
        assert!(!inside("/srv/www2", "/srv/www", false));
        assert!(!inside("/srv/WWW/a", "/srv/www", false));
        assert!(inside(r"C:\Users\Me\x", r"c:\users\me", true));
    }

    #[test]
    fn a_move_on_one_file_system_is_a_rename() {
        let r = root("rename");
        put(&r.join("a/site/css/x.css"), "p{}");
        put(&r.join("a/one.txt"), "1");
        std::fs::create_dir(r.join("b")).unwrap();
        let from = [&*r.join("a/site"), &*r.join("a/one.txt")];
        let (items, o, errors) = go(&job(&from, &r.join("b"), true, true), None);
        assert!(items.iter().all(|i| i.whole) && items.len() == 2);
        assert_eq!((o.copied, o.renamed.len(), errors.len()), (2, 2, 0));
        assert_eq!(text(&r.join("b/site/css/x.css")), "p{}");
        assert!(!r.join("a/site").exists() && !r.join("a/one.txt").exists());
        // To where it is already: nothing to do.
        let j = job(&[&r.join("b/one.txt")], &r.join("b"), true, true);
        assert!(go(&j, None).0.is_empty());
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_move_never_replaces_unasked_and_merges_folders() {
        let r = root("merge");
        put(&r.join("a/site/new.txt"), "new");
        put(&r.join("a/site/both.txt"), "mine");
        put(&r.join("b/site/both.txt"), "theirs");
        put(&r.join("b/site/old.txt"), "old");
        let j = job(&[&r.join("a/site")], &r.join("b"), true, true);
        let (items, o, _) = go(&j, None);
        let both = items.iter().find(|i| i.label.ends_with("both.txt"));
        assert!(both.unwrap().exists.is_some());
        assert_eq!((o.copied, o.skipped), (1, 2));
        assert_eq!(text(&r.join("b/site/both.txt")), "theirs");
        assert_eq!(text(&r.join("a/site/both.txt")), "mine", "skipped: kept");
        assert_eq!(o.kept.len(), 1);
        // Overwrite: the rest goes, and with it the folder.
        let (_, o, errors) = go(&j, Some(Decision::Overwrite));
        assert_eq!(
            (o.copied, o.renamed.len(), o.kept.len()),
            (1, 0, 0),
            "{errors:?}"
        );
        assert_eq!(text(&r.join("b/site/both.txt")), "mine");
        assert_eq!(text(&r.join("b/site/old.txt")), "old");
        assert!(!r.join("a/site").exists());
        assert_eq!(std::fs::read_dir(r.join("b/site")).unwrap().count(), 3);
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_move_to_another_computer_copies_checks_and_deletes() {
        let r = root("cross");
        let big = "0123456789".repeat(100_000);
        put(&r.join("a/site/big.bin"), &big);
        put(&r.join("a/site/sub/x.bin"), "x");
        put(&r.join("a/site/bad.bin"), "bad");
        // A folder where the file should go: that one is refused.
        std::fs::create_dir_all(r.join("b/site/bad.bin")).unwrap();
        let j = job(&[&r.join("a/site")], &r.join("b"), true, false);
        let (items, o, errors) = go(&j, None);
        assert!(items.iter().all(|i| !i.whole));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("a folder of this name"));
        assert_eq!((o.failed, o.renamed.len()), (1, 0));
        assert_eq!(text(&r.join("b/site/big.bin")), big);
        assert_eq!(text(&r.join("b/site/sub/x.bin")), "x");
        assert!(!r.join("a/site/big.bin").exists() && !r.join("a/site/sub").exists());
        assert_eq!(text(&r.join("a/site/bad.bin")), "bad", "failed: kept");
        assert_eq!(o.kept.len(), 1);
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn duplicates_and_folders_into_themselves() {
        let r = root("dup");
        put(&r.join("site/run.sh"), "a\nb\n");
        put(&r.join("notes.txt"), "a\nb\n");
        let j = job(&[&r.join("site"), &r.join("notes.txt")], &r, false, true);
        let (_, o, errors) = go(&j, None);
        assert_eq!((o.failed, errors.len()), (0, 0));
        // Byte for byte: no line endings changed inside one computer.
        assert_eq!(text(&r.join("site - Copy/run.sh")), "a\nb\n");
        assert_eq!(text(&r.join("notes - Copy.txt")), "a\nb\n");
        go(&j, None);
        assert!(r.join("notes - Copy (2).txt").exists());
        std::fs::create_dir(r.join("site/in")).unwrap();
        for (mv, dest) in [(false, "site/in"), (true, "site/in"), (true, "site")] {
            let j = job(&[&r.join("site")], &r.join(dest), mv, true);
            let e = plan(&mut ThisComputer, None, &j, &AtomicBool::new(false)).unwrap_err();
            assert!(e.contains("into itself"), "{e}");
        }
        // Gone meanwhile: reported, the rest goes on.
        let from = [&*r.join("no.txt"), &*r.join("notes.txt")];
        let (_, o, errors) = go(&job(&from, &r.join("site"), true, true), None);
        assert_eq!((o.copied, o.failed), (1, 1));
        assert!(errors[0].contains("it is gone"));
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn a_cancelled_copy_leaves_nothing_behind() {
        let r = root("cancel");
        put(&r.join("a.bin"), &"x".repeat(3_000_000));
        std::fs::create_dir(r.join("b")).unwrap();
        let j = job(&[&r.join("a.bin")], &r.join("b"), true, false);
        let stop = AtomicBool::new(false);
        let (mut a, mut b) = (ThisComputer, ThisComputer);
        let items = plan(&mut a, Some(&mut b), &j, &stop).unwrap();
        let none = HashMap::new();
        let o = run(&mut a, &mut b, &j, &items, &none, &stop, &mut |e| {
            if matches!(e, Event::Bytes(_)) {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!((o.copied, o.failed), (0, 1));
        assert!(r.join("a.bin").exists());
        assert_eq!(std::fs::read_dir(r.join("b")).unwrap().count(), 0);
        std::fs::remove_dir_all(&r).unwrap();
    }
}

#[cfg(test)]
mod verify_tests {
    use super::super::transfer::{Found, ThisComputer};
    use super::super::{Entry, Kind};
    use super::*;
    use std::io::{Read, Write};

    /// This computer, but every file written gets one wrong byte.
    struct Bad(ThisComputer);

    impl Remote for Bad {
        fn join(&self, dir: &str, name: &str) -> String {
            self.0.join(dir, name)
        }
        fn exists(&mut self, path: &str) -> Option<(u64, Option<i64>)> {
            self.0.exists(path)
        }
        fn list(&mut self, dir: &str) -> Result<Vec<Entry>, String> {
            self.0.list(dir)
        }
        fn stat(&mut self, path: &str) -> Result<(u64, Option<i64>, Option<u32>), String> {
            self.0.stat(path)
        }
        fn mkdir(&mut self, path: &str) -> Result<(), String> {
            self.0.mkdir(path)
        }
        fn put(
            &mut self,
            src: &mut dyn Read,
            path: &str,
            _: Option<u32>,
            _: &AtomicBool,
            progress: &mut dyn FnMut(u64),
        ) -> Result<(), String> {
            let mut b = Vec::new();
            src.read_to_end(&mut b).map_err(|e| e.to_string())?;
            b[0] ^= 1;
            progress(b.len() as u64);
            std::fs::write(path, b).map_err(|e| e.to_string())
        }
        fn get(
            &mut self,
            path: &str,
            dest: &mut dyn Write,
            cancel: &AtomicBool,
            progress: &mut dyn FnMut(u64),
        ) -> Result<(), String> {
            self.0.get(path, dest, cancel, progress)
        }
        fn set_mtime(&mut self, path: &str, mtime: i64) {
            self.0.set_mtime(path, mtime)
        }
        fn remove(&mut self, path: &str) -> Result<(), String> {
            self.0.remove(path)
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
            self.0.rename(from, to)
        }
        fn rmdir(&mut self, path: &str) -> Result<(), String> {
            self.0.rmdir(path)
        }
        fn probe(&mut self, path: &str) -> Result<Option<Found>, String> {
            self.0.probe(path)
        }
        fn same_fs(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn a_move_keeps_the_original_when_verify_finds_a_difference() {
        let d = std::env::temp_dir().join(format!("telepad-bv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("to")).unwrap();
        std::fs::write(d.join("a.bin"), b"precious").unwrap();
        let path = |p: &str| d.join(p).display().to_string();
        let job = Job {
            sources: vec![(path("a.bin"), false)],
            dest: path("to"),
            mv: true,
            same: false,
            to_local: true,
            opts: Options {
                verify: true,
                ..Default::default()
            },
        };
        let items = vec![Item {
            src: path("a.bin"),
            dst: path("to/a.bin"),
            label: "a.bin".into(),
            size: 8,
            ..Default::default()
        }];
        let no = AtomicBool::new(false);
        let none = HashMap::new();
        let mut why = String::new();
        let mut a = ThisComputer;
        let mut b = Bad(ThisComputer);
        let o = run(&mut a, &mut b, &job, &items, &none, &no, &mut |e| {
            if let Event::Done(_, Err(e)) = e {
                why = e.to_string();
            }
        });
        assert_eq!((o.copied, o.failed), (0, 1));
        assert_eq!(why, super::super::checksum::DIFFERS);
        assert_eq!(std::fs::read(d.join("a.bin")).unwrap(), b"precious");
        assert_eq!(std::fs::read_dir(d.join("to")).unwrap().count(), 0);
        // A good copy moves.
        let o = run(
            &mut a,
            &mut ThisComputer,
            &job,
            &items,
            &none,
            &no,
            &mut |_| {},
        );
        assert_eq!(o.copied, 1);
        assert!(!d.join("a.bin").exists());
        assert_eq!(std::fs::read(d.join("to/a.bin")).unwrap(), b"precious");
        let list = ThisComputer.list(&path("to")).unwrap();
        assert_eq!((list.len(), list[0].kind), (1, Kind::File));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
