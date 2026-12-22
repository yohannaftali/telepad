//! Batch rename (#257): new names for many items by rule, a preview that
//! finds every conflict, and the renaming itself, which copes with swaps and
//! chains (`a → b, b → a`) and never replaces anything.

pub use telepad_domain::files::batch::*;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use super::ops::Fs;

/// What [`rename_all`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    pub renamed: Vec<(String, String)>,
    /// `name: reason`
    pub errors: Vec<String>,
}

/// Rename items of `dir`. The folder is read first: a name that is taken by
/// something else is refused, whatever the preview said. A failed item does
/// not stop the others, except those that wait for its name.
pub fn rename_all(
    fs: &mut dyn Fs,
    dir: &str,
    pairs: &[(String, String)],
    cancel: &AtomicBool,
) -> Result<Done, String> {
    let ci = fs.case_insensitive();
    let k = |n: &str| key(n, ci);
    let mut taken: BTreeSet<String> = fs.list(dir)?.iter().map(|e| k(&e.name)).collect();
    let mut done = Done::default();
    let mut todo: Vec<(String, String)> = Vec::new();
    let mut wanted = BTreeSet::new();
    for (from, to) in pairs {
        if !taken.contains(&k(from)) {
            done.errors.push(format!("{from}: it is gone"));
        } else if !wanted.insert(k(to)) {
            done.errors
                .push(format!("{from}: another item is renamed to {to} too"));
        } else if from != to {
            todo.push((from.clone(), to.clone()));
        }
    }
    while !todo.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            done.errors.push("Cancelled".into());
            break;
        }
        // One whose new name is free (or its own in another case).
        let free = todo
            .iter()
            .position(|(from, to)| k(from) == k(to) || !taken.contains(&k(to)));
        if let Some(i) = free {
            let (from, to) = todo.remove(i);
            match fs.rename(&fs.join(dir, &from), &fs.join(dir, &to)) {
                Ok(()) => {
                    taken.remove(&k(&from));
                    taken.insert(k(&to));
                    done.renamed.push((from, to));
                }
                Err(e) => done.errors.push(format!("{from}: {e}")),
            }
            continue;
        }
        // Names held by items that stay where they are.
        let sources: BTreeSet<String> = todo.iter().map(|(f, _)| k(f)).collect();
        let blocked = todo.iter().position(|(_, to)| !sources.contains(&k(to)));
        if let Some(i) = blocked {
            let (from, to) = todo.remove(i);
            done.errors.push(format!("{from}: {to} exists"));
            continue;
        }
        // Only rings are left: each new name is the old name of another.
        ring(fs, dir, &mut todo, &taken, &k, &mut done);
    }
    Ok(done)
}

/// Rename one ring (`a → b → c → a`): the first item steps aside to a
/// temporary name. If a step fails, all steps of the ring are taken back.
fn ring(
    fs: &mut dyn Fs,
    dir: &str,
    todo: &mut Vec<(String, String)>,
    taken: &BTreeSet<String>,
    k: &dyn Fn(&str) -> String,
    done: &mut Done,
) {
    let first = todo.remove(0);
    let temp = (0..)
        .map(|n| format!(".telepad-rename-{n}"))
        .find(|t| !taken.contains(&k(t)))
        .unwrap_or_default();
    // In the order the names become free.
    let mut members = vec![first.clone()];
    let mut steps = vec![(first.0.clone(), temp.clone())];
    let mut free = k(&first.0);
    while let Some(i) = todo.iter().position(|(_, to)| k(to) == free) {
        let m = todo.remove(i);
        free = k(&m.0);
        steps.push(m.clone());
        members.push(m);
    }
    steps.push((temp, first.1));
    for (i, (from, to)) in steps.iter().enumerate() {
        let Err(e) = fs.rename(&fs.join(dir, from), &fs.join(dir, to)) else {
            continue;
        };
        let mut why = format!("{e}; the items waiting for each other's names stay as they were");
        for (a, b) in steps[..i].iter().rev() {
            if let Err(e) = fs.rename(&fs.join(dir, b), &fs.join(dir, a)) {
                why = format!("{why}, but {b} could not be named {a} again: {e}");
                break;
            }
        }
        done.errors
            .extend(members.iter().map(|(from, _)| format!("{from}: {why}")));
        return;
    }
    done.renamed.append(&mut members);
}

#[cfg(test)]
mod tests {
    use super::super::ops::LocalFs;
    use super::super::transfer::Found;
    use super::*;
    use crate::files::Entry;
    use std::path::PathBuf;

    /// This computer, but renaming to or from some names fails.
    struct Stubborn(Vec<&'static str>);

    impl Fs for Stubborn {
        fn list(&mut self, dir: &str) -> Result<Vec<Entry>, String> {
            LocalFs.list(dir)
        }
        fn join(&self, dir: &str, name: &str) -> String {
            LocalFs.join(dir, name)
        }
        fn exists(&mut self, path: &str) -> bool {
            LocalFs.exists(path)
        }
        fn probe(&mut self, path: &str) -> Result<Option<Found>, String> {
            LocalFs.probe(path)
        }
        fn mkdir(&mut self, path: &str) -> Result<(), String> {
            LocalFs.mkdir(path)
        }
        fn create(&mut self, path: &str) -> Result<(), String> {
            LocalFs.create(path)
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
            let name = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string();
            let step = format!("{}>{}", name(from), name(to));
            if self.0.iter().any(|s| *s == step) {
                return Err("denied".into());
            }
            LocalFs.rename(from, to)
        }
        fn unlink(&mut self, path: &str, e: &Entry) -> Result<(), String> {
            LocalFs.unlink(path, e)
        }
        fn rmdir(&mut self, path: &str) -> Result<(), String> {
            LocalFs.rmdir(path)
        }
        fn chmod(&mut self, path: &str, mode: u32) -> Result<(), String> {
            LocalFs.chmod(path, mode)
        }
    }

    /// Files holding their own names, renamed; then "name=content" of each.
    fn run(name: &str, files: &[&str], pairs: &[&str], fail: Vec<&'static str>) -> (Done, String) {
        let d: PathBuf =
            std::env::temp_dir().join(format!("telepad-batch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::write(d.join(f), f).unwrap();
        }
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|p| p.split_once('>').unwrap())
            .map(|(a, b)| (a.into(), b.into()))
            .collect();
        let no = AtomicBool::new(false);
        let dir = d.display().to_string();
        let done = rename_all(&mut Stubborn(fail), &dir, &pairs, &no).unwrap();
        let mut v: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| {
                let text = std::fs::read_to_string(e.path()).unwrap();
                format!("{}={text}", e.file_name().to_string_lossy())
            })
            .collect();
        v.sort();
        std::fs::remove_dir_all(&d).unwrap();
        (done, v.join(" "))
    }

    #[test]
    fn chains_and_swaps_lose_nothing() {
        let (d, now) = run("chain", &["1", "2", "3"], &["1>2", "2>3", "3>4"], vec![]);
        assert_eq!((d.renamed.len(), d.errors.len()), (3, 0));
        assert_eq!(now, "2=1 3=2 4=3");
        let (d, now) = run("swap", &["a", "b", "x"], &["a>b", "b>a"], vec![]);
        assert_eq!((d.renamed.len(), d.errors.len()), (2, 0));
        assert_eq!(now, "a=b b=a x=x");
        let ring = ["a>b", "b>c", "c>a", "d>e"];
        let (d, now) = run("ring", &["a", "b", "c", "d"], &ring, vec![]);
        assert_eq!(d.renamed.len(), 4);
        assert_eq!(now, "a=c b=a c=b e=d");
    }

    #[test]
    fn a_failed_item_stops_only_those_that_need_its_name() {
        // Never replaces, also what the preview could not know.
        let (d, now) = run("taken", &["a", "b", "c"], &["a>b", "c>d"], vec![]);
        assert_eq!(d.errors, ["a: b exists"]);
        assert_eq!(now, "a=a b=b d=c");
        let (d, now) = run(
            "wait",
            &["1", "2", "9"],
            &["1>2", "2>3", "9>8"],
            vec!["2>3"],
        );
        assert_eq!(d.errors, ["2: denied", "1: 2 exists"]);
        assert_eq!(now, "1=1 2=2 8=9");
        let (d, _) = run("gone", &["a"], &["z>y", "a>b"], vec![]);
        assert_eq!(
            (d.renamed.len(), d.errors[0].as_str()),
            (1, "z: it is gone")
        );
        // A ring that fails anywhere goes back, without its temporary name.
        for step in ["b>a", ".telepad-rename-0>b", "a>.telepad-rename-0"] {
            let (d, now) = run("back", &["a", "b", "x"], &["a>b", "b>a", "x>y"], vec![step]);
            assert_eq!(now, "a=a b=b y=x", "{step}");
            assert_eq!((d.renamed.len(), d.errors.len()), (1, 2));
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_change_of_case_is_a_rename() {
        let (d, now) = run("case", &["Read.me"], &["Read.me>README"], vec![]);
        assert_eq!((d.errors.len(), now.as_str()), (0, "README=Read.me"));
        let (d, now) = run("case2", &["a"], &["a>A"], vec![]);
        assert_eq!((d.errors.len(), now.as_str()), (0, "A=a"));
    }
}
