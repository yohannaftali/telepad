//! Batch rename (#257): the rules, and the new names checked before anything
//! is renamed.

use std::collections::{BTreeMap, BTreeSet};

use regex::{NoExpand, RegexBuilder};

use super::ops::check_name;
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

pub fn key(name: &str, ci: bool) -> String {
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

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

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
}
