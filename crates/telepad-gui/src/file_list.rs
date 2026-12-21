//! How a pane of a file window shows its folder (#260): the list prepared
//! once and kept until something changes (a folder can hold 100 000 files),
//! its groups, and the icon of each kind of file. No drawing here.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use telepad_app::files::{FileDraft, FileSession, FolderSize, PARENT, Side, SortCol};
use telepad_app::grid;
use telepad_core::db::human_size;
use telepad_core::files::view::{self, FileType, GroupBy, Look};
use telepad_core::files::{Entry, Kind, perm_text, time_text};

use crate::icons;

/// The parent folder ("..") row.
pub const UP: usize = usize::MAX;
/// Group titles: `HEAD + n` is the title of group `n`.
const HEAD: usize = usize::MAX / 2;

/// The group of a title row.
pub fn head(r: usize) -> Option<usize> {
    (HEAD..UP).contains(&r).then(|| r - HEAD)
}

/// What the rows and their texts depend on.
#[derive(Clone, PartialEq)]
pub struct BaseKey {
    pub path: String,
    /// [`telepad_app::files::Pane::rev`], and where its entries are: hidden
    /// tabs count for themselves.
    pub rev: u64,
    pub at: (usize, usize),
    pub hidden: bool,
    pub filter: String,
    pub look: Look,
    pub cols: Vec<SortCol>,
    /// Which comparison hides rows (0: none does).
    pub marks: u64,
}

pub struct Base {
    key: BaseKey,
    pub rows: Vec<Entry>,
    /// Per row the text of each column shown.
    pub cells: Vec<Vec<String>>,
}

pub struct Group {
    pub title: &'static str,
    pub count: usize,
    pub folded: bool,
}

/// The rows as drawn.
pub struct List {
    pub base: Rc<Base>,
    filters: Vec<String>,
    folded: BTreeSet<String>,
    day: i64,
    has_up: bool,
    pub groups: Vec<Group>,
    /// Row numbers, [`UP`] and group titles, in order.
    pub src: Rc<Vec<usize>>,
    /// Rows that pass the filters, folded groups too.
    pub shown: Rc<Vec<usize>>,
    /// Names the keys go through: `..` and the rows not folded.
    pub drawn: Rc<Vec<String>>,
    /// Where in `src` each of `drawn` is.
    pub at: Vec<usize>,
}

fn build_base(key: BaseKey, sizes: &BTreeMap<String, FolderSize>, rows: Vec<Entry>) -> Base {
    let cell = |e: &Entry, c: SortCol| match c {
        SortCol::Name => e.name.clone(),
        SortCol::Size if e.is_dir() => match sizes.get(&e.name) {
            None => String::new(),
            Some(FolderSize::Counting) => "…".into(),
            Some(FolderSize::Done { bytes, partial }) => {
                format!("{}{}", if *partial { "≥ " } else { "" }, human_size(*bytes))
            }
            Some(FolderSize::Failed(_)) => "?".into(),
        },
        SortCol::Size => human_size(e.size),
        SortCol::Modified => time_text(e.mtime),
        SortCol::Permissions => perm_text(e.perm),
        SortCol::Owner => e.owner.clone(),
    };
    let cells = (rows.iter())
        .map(|e| key.cols.iter().map(|&c| cell(e, c)).collect())
        .collect();
    Base { key, rows, cells }
}

fn build_list(
    base: Rc<Base>,
    filters: &[String],
    folded: BTreeSet<String>,
    now: i64,
    has_up: bool,
) -> List {
    let shown: Vec<usize> = (0..base.rows.len())
        .filter(|&i| grid::row_matches(&base.cells[i], filters))
        .collect();
    let by = base.key.look.group;
    let mut groups = Vec::new();
    let mut src: Vec<usize> = has_up.then_some(UP).into_iter().collect();
    if by == GroupBy::None {
        src.extend(&shown);
    } else {
        // Groups in their order, the rows of each in the order sorted.
        let mut parts: BTreeMap<u8, (&'static str, Vec<usize>)> = BTreeMap::new();
        for &i in &shown {
            let (at, title) = view::group_of(&base.rows[i], by, now);
            parts.entry(at).or_insert((title, Vec::new())).1.push(i);
        }
        for (title, rows) in parts.into_values() {
            let shut = folded.contains(title);
            src.push(HEAD + groups.len());
            groups.push(Group {
                title,
                count: rows.len(),
                folded: shut,
            });
            if !shut {
                src.extend(rows);
            }
        }
    }
    let at: Vec<usize> = (0..src.len()).filter(|&k| head(src[k]).is_none()).collect();
    let name = |k: &usize| match src[*k] {
        UP => PARENT.to_string(),
        r => base.rows[r].name.clone(),
    };
    List {
        drawn: Rc::new(at.iter().map(name).collect()),
        filters: filters.to_vec(),
        folded,
        day: now.div_euclid(86_400),
        has_up,
        groups,
        src: Rc::new(src),
        shown: Rc::new(shown),
        at,
        base,
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The list of a pane; `old` again when nothing it depends on changed.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    old: Option<&Rc<List>>,
    s: &FileSession,
    d: &FileDraft,
    side: Side,
    key: BaseKey,
    filters: &[String],
    has_up: bool,
    keep: &dyn Fn(&Entry) -> bool,
) -> Rc<List> {
    let folded: BTreeSet<String> = (d.folded.iter())
        .filter(|(x, _)| *x == side)
        .map(|(_, t)| t.clone())
        .collect();
    let now = unix_now();
    let same_base = old.filter(|l| l.base.key == key);
    if let Some(l) = same_base
        && l.filters == filters
        && l.folded == folded
        && l.has_up == has_up
        && (l.day == now.div_euclid(86_400) || key.look.group != GroupBy::Date)
    {
        return l.clone();
    }
    let base = match same_base {
        Some(l) => l.base.clone(),
        None => {
            let p = s.pane(side);
            let rows = (p.sorted(key.hidden, &key.filter).into_iter())
                .filter(|e| keep(e))
                .cloned()
                .collect();
            Rc::new(build_base(key, &p.sizes, rows))
        }
    };
    Rc::new(build_list(base, filters, folded, now, has_up))
}

impl List {
    pub fn look(&self) -> &Look {
        &self.base.key.look
    }

    /// The columns shown.
    pub fn cols(&self) -> &[SortCol] {
        &self.base.key.cols
    }

    pub fn entry(&self, r: usize) -> Option<&Entry> {
        self.base.rows.get(r)
    }

    /// The names the keys go through, without `..`.
    pub fn names(&self) -> Vec<&str> {
        let from = usize::from(self.has_up).min(self.drawn.len());
        self.drawn[from..].iter().map(String::as_str).collect()
    }

    /// Text of a cell: `..` and the group titles have only the first one.
    pub fn text(&self, r: usize, col: usize) -> String {
        match (r, head(r)) {
            (UP, _) if col == 0 => PARENT.into(),
            (_, Some(g)) if col == 0 => self
                .groups
                .get(g)
                .map_or_else(String::new, |g| format!("{} ({})", g.title, g.count)),
            _ => (self.base.cells.get(r).and_then(|c| c.get(col)))
                .cloned()
                .unwrap_or_default(),
        }
    }
}

/// The icon of a file or folder.
pub fn icon(e: &Entry) -> &'static str {
    if e.is_dir() {
        return icons::FOLDER;
    }
    match e.kind {
        Kind::Link => return icons::LINK,
        Kind::Other => return icons::FILE_DASHED,
        _ => {}
    }
    match FileType::of(e) {
        FileType::Folder => icons::FOLDER,
        FileType::Document => icons::FILE_TEXT,
        FileType::Image => icons::FILE_IMAGE,
        FileType::Audio => icons::FILE_AUDIO,
        FileType::Video => icons::FILE_VIDEO,
        FileType::Archive => icons::FILE_ARCHIVE,
        FileType::Code => icons::FILE_CODE,
        FileType::Script => icons::SCROLL,
        FileType::Database => icons::DATABASE,
        FileType::Key => icons::KEY,
        FileType::Program => icons::GEAR,
        FileType::Other => icons::FILE,
    }
}

/// A click on a group's title folds it in or out.
pub fn fold(d: &mut FileDraft, side: Side, title: &str) {
    let key = (side, title.to_string());
    if !d.folded.remove(&key) {
        d.folded.insert(key);
    }
}

/// The lines of the icons view, `cols` in a line: first of `src`, how many,
/// and whether it is a group's title.
pub fn lines(src: &[usize], cols: usize) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        if head(src[i]).is_some() {
            out.push((i, 1, true));
            i += 1;
            continue;
        }
        let end = (i + cols.max(1)).min(src.len());
        let n = (i..end).take_while(|&k| head(src[k]).is_none()).count();
        out.push((i, n, false));
        i += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{HEAD, UP, head, icon, lines};
    use telepad_core::files::{Entry, Kind};

    #[test]
    fn a_group_title_starts_a_new_line() {
        let src = [UP, HEAD, 0, 1, 2, HEAD + 1, 3];
        assert_eq!(
            lines(&src, 2),
            [
                (0, 1, false),
                (1, 1, true),
                (2, 2, false),
                (4, 1, false),
                (5, 1, true),
                (6, 1, false)
            ]
        );
        assert_eq!((head(UP), head(HEAD + 1), head(3)), (None, Some(1), None));
    }

    #[test]
    fn each_kind_of_file_has_its_icon() {
        let kinds = [
            "a.rs", "a.zip", "a.png", "a.pdf", "a.sqlite", "a.pem", "a.sh", "a.xyz",
        ];
        let of = |n: &str| {
            icon(&Entry {
                name: n.into(),
                kind: Kind::File,
                ..Default::default()
            })
        };
        let all: std::collections::HashSet<_> = kinds.iter().map(|n| of(n)).collect();
        assert_eq!(all.len(), kinds.len());
    }
}
