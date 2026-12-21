//! Batch rename (#257): new names for many items by rule, a preview that
//! finds every conflict, and the renaming itself, which copes with swaps and
//! chains (`a → b, b → a`) and never replaces anything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use regex::{NoExpand, RegexBuilder};

use super::ops::{Fs, check_name};
use super::{Entry, time_text};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
}

/// Where a number or date goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Place {
    Before,
    #[default]
    After,
}

/// Applied in this order: find / replace, case, before / after, date, number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub find: String,
    pub replace: String,
    /// `find` is a regular expression; `$1` or `${1}` in `replace` is a group.
    pub regex: bool,
    pub match_case: bool,
    pub case: Case,
    pub prefix: String,
    pub suffix: String,
    /// The day it was modified (UTC, as in the list): `2026-12-21`.
    pub date: bool,
    pub date_place: Place,
    pub number: bool,
    pub start: u64,
    /// Digits, filled with zeros.
    pub width: usize,
    pub number_place: Place,
    /// Between the name and a date or number.
    pub separator: String,
    /// The rules also change the extension of files.
    pub extension: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            regex: false,
            match_case: false,
            case: Case::Keep,
            prefix: String::new(),
            suffix: String::new(),
            date: false,
            date_place: Place::Before,
            number: false,
            start: 1,
            width: 3,
            number_place: Place::After,
            separator: "_".into(),
            extension: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Renamed,
    Unchanged,
    /// Not a possible name, and why.
    Invalid(String),
    /// Another item of the selection gets this name too.
    Duplicate,
    /// An item that is not selected has this name.
    Taken,
}

impl State {
    pub fn conflict(&self) -> bool {
        !matches!(self, State::Renamed | State::Unchanged)
    }
    pub fn text(&self) -> String {
        match self {
            State::Renamed => String::new(),
            State::Unchanged => "unchanged".into(),
            State::Invalid(why) => why.clone(),
            State::Duplicate => "several items get this name".into(),
            State::Taken => "an item of this name exists".into(),
        }
    }
}

/// One line of the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub from: String,
    pub to: String,
    pub state: State,
}

/// Whether Rename may run: something changes and nothing is in conflict.
pub fn ready(lines: &[Line]) -> bool {
    lines.iter().any(|l| l.state == State::Renamed) && !lines.iter().any(|l| l.state.conflict())
}

/// The renames of a preview.
pub fn pairs(lines: &[Line]) -> Vec<(String, String)> {
    lines
        .iter()
        .filter(|l| l.state == State::Renamed)
        .map(|l| (l.from.clone(), l.to.clone()))
        .collect()
}

fn key(name: &str, ci: bool) -> String {
    if ci {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

/// Stem and extension (with its dot); folders and `.env` have none.
fn split(e: &Entry) -> (&str, &str) {
    match e.name.rfind('.') {
        Some(i) if i > 0 && !e.is_dir() => e.name.split_at(i),
        _ => (&e.name, ""),
    }
}

/// New names for `items`, in their order (numbers follow it). `folder`: every
/// name in the folder. `local`: the names have to suit this computer. `ci`:
/// names differing in case are the same. `Err`: the expression is wrong.
pub fn preview(
    rules: &Rules,
    items: &[Entry],
    folder: &[&str],
    local: bool,
    ci: bool,
) -> Result<Vec<Line>, String> {
    let find = if rules.find.is_empty() {
        None
    } else {
        let pattern = if rules.regex {
            rules.find.clone()
        } else {
            regex::escape(&rules.find)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!rules.match_case)
            .build()
            .map_err(|e| {
                let text = e.to_string();
                let last = text.lines().last().unwrap_or(&text);
                last.trim_start_matches("error: ").to_string()
            })?;
        Some(re)
    };
    let mut lines = Vec::with_capacity(items.len());
    for (i, e) in items.iter().enumerate() {
        let (stem, ext) = if rules.extension {
            (e.name.as_str(), "")
        } else {
            split(e)
        };
        let mut n = match &find {
            Some(re) if rules.regex => re.replace_all(stem, &*rules.replace).into_owned(),
            Some(re) => re.replace_all(stem, NoExpand(&rules.replace)).into_owned(),
            None => stem.to_string(),
        };
        n = match rules.case {
            Case::Keep => n,
            Case::Lower => n.to_lowercase(),
            Case::Upper => n.to_uppercase(),
        };
        n = format!("{}{n}{}", rules.prefix, rules.suffix);
        let mut put = |part: String, place| {
            let sep = if n.is_empty() { "" } else { &rules.separator };
            n = match place {
                Place::Before => format!("{part}{sep}{n}"),
                Place::After => format!("{n}{sep}{part}"),
            };
        };
        let mut missing = false;
        if rules.date {
            match time_text(e.mtime).get(..10) {
                Some(day) if e.mtime.is_some() => put(day.to_string(), rules.date_place),
                _ => missing = true,
            }
        }
        if rules.number {
            let k = rules.start.saturating_add(i as u64);
            let w = rules.width.min(20);
            put(format!("{k:0w$}"), rules.number_place);
        }
        let to = format!("{n}{ext}");
        let state = if missing {
            State::Invalid("its modified time is not known".into())
        } else if to == e.name {
            State::Unchanged
        } else {
            match check_name(&to, local) {
                Ok(()) => State::Renamed,
                Err(why) => State::Invalid(why),
            }
        };
        lines.push(Line {
            from: e.name.clone(),
            to,
            state,
        });
    }
    let selected: BTreeSet<String> = items.iter().map(|e| key(&e.name, ci)).collect();
    let others: BTreeSet<String> = folder
        .iter()
        .map(|n| key(n, ci))
        .filter(|k| !selected.contains(k))
        .collect();
    let mut wanted: BTreeMap<String, usize> = BTreeMap::new();
    for l in &lines {
        *wanted.entry(key(&l.to, ci)).or_default() += 1;
    }
    for l in lines.iter_mut().filter(|l| l.state == State::Renamed) {
        let k = key(&l.to, ci);
        if others.contains(&k) {
            l.state = State::Taken;
        } else if wanted[&k] > 1 {
            l.state = State::Duplicate;
        }
    }
    Ok(lines)
}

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
    use super::super::Kind;
    use super::super::ops::LocalFs;
    use super::super::transfer::Found;
    use super::*;
    use std::path::PathBuf;

    fn item(name: &str) -> Entry {
        Entry {
            name: name.into(),
            kind: if name.ends_with("dir") {
                Kind::Dir
            } else {
                Kind::File
            },
            mtime: Some(1_797_811_200), // 2026-12-21
            ..Default::default()
        }
    }

    fn names(rules: &Rules, items: &[&str]) -> Vec<String> {
        let v: Vec<Entry> = items.iter().map(|n| item(n)).collect();
        let l = preview(rules, &v, items, true, false).unwrap();
        l.into_iter().map(|l| l.to).collect()
    }

    #[test]
    fn rules_make_names_and_keep_extensions() {
        let base = Rules::default();
        let find = Rules {
            find: "img".into(),
            replace: "photo $1".into(),
            ..base.clone()
        };
        assert_eq!(
            names(&find, &["IMG 1.img", "x.jpg"]),
            ["photo $1 1.img", "x.jpg"]
        );
        let case = Rules {
            match_case: true,
            ..find.clone()
        };
        assert_eq!(names(&case, &["IMG 1.img"]), ["IMG 1.img"]);
        let re = Rules {
            find: r"(\w+) (\d+)".into(),
            replace: "${2}_$1".into(),
            regex: true,
            ..base.clone()
        };
        assert_eq!(names(&re, &["scan 12.pdf"]), ["12_scan.pdf"]);
        let all = Rules {
            case: Case::Upper,
            prefix: "a-".into(),
            suffix: "-z".into(),
            date: true,
            number: true,
            start: 9,
            width: 2,
            ..base.clone()
        };
        assert_eq!(
            names(&all, &["x.txt", "y.tar.gz", ".env", "v1.dir"]),
            [
                "2026-12-21_a-X-z_09.txt",
                "2026-12-21_a-Y.TAR-z_10.gz",
                "2026-12-21_a-.ENV-z_11",
                "2026-12-21_a-V1.DIR-z_12"
            ]
        );
        let ext = Rules {
            find: ".jpeg".into(),
            replace: ".jpg".into(),
            extension: true,
            ..base.clone()
        };
        assert_eq!(names(&ext, &["a.jpeg"]), ["a.jpg"]);
        // The whole name replaced by a number: no separator before it.
        let only = Rules {
            find: ".*".into(),
            regex: true,
            number: true,
            ..base.clone()
        };
        assert_eq!(names(&only, &["a.txt", "b.txt"]), ["001.txt", "002.txt"]);
        let bad = Rules {
            find: "(".into(),
            regex: true,
            ..base
        };
        assert!(preview(&bad, &[item("a")], &[], true, false).is_err());
    }

    #[test]
    fn the_preview_marks_every_conflict() {
        let state = |rules: &Rules, items: &[&str], folder: &[&str], ci| {
            let v: Vec<Entry> = items.iter().map(|n| item(n)).collect();
            preview(rules, &v, folder, true, ci).unwrap()
        };
        let to = |find: &str, replace: &str| Rules {
            find: find.into(),
            replace: replace.into(),
            regex: true,
            match_case: true,
            ..Default::default()
        };
        let l = state(&to("^a$", "b"), &["a", "b"], &["a", "b"], false);
        assert_eq!(l[0].state, State::Duplicate, "b keeps its name");
        assert_eq!(l[1].state, State::Unchanged);
        assert!(!ready(&l));
        let l = state(&to("a", "c"), &["a"], &["a", "C"], false);
        assert!(ready(&l) && pairs(&l) == [("a".into(), "c".into())]);
        let l = state(&to("a", "c"), &["a"], &["a", "C"], true);
        assert_eq!(l[0].state, State::Taken);
        let l = state(&to("a", "x/y"), &["a"], &["a"], false);
        assert!(matches!(&l[0].state, State::Invalid(w) if w.contains('/')));
        let l = state(&to("a", ""), &["a"], &["a"], false);
        assert!(l[0].state.conflict(), "an empty name");
        let l = state(&to("a", "A"), &["a"], &["a"], true);
        assert!(ready(&l), "only the case changes");
        assert!(!ready(&state(&to("z", "y"), &["a"], &["a"], false)));
        let mut e = item("a");
        e.mtime = None;
        let date = Rules {
            date: true,
            ..Default::default()
        };
        let l = preview(&date, &[e], &["a"], true, false).unwrap();
        assert!(l[0].state.conflict());
    }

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
