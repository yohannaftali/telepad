//! How a folder is shown in the file window (#260): details or icons, sort,
//! groups and columns, remembered per folder; kinds of files for their
//! icons and groups; thumbnails of pictures.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::places::same;
use super::preview;
use super::{Entry, Kind};

/// Folders with a view of their own per computer; the oldest go first.
pub const FOLDERS_MAX: usize = 200;
/// Icon sizes in points.
pub const ICON_MIN: u16 = 64;
pub const ICON_MAX: u16 = 192;
pub const ICON_STEP: u16 = 16;

/// A column of the details view, and what a folder is sorted by.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Column {
    #[default]
    Name,
    Size,
    Modified,
    Permissions,
    Owner,
}

impl Column {
    /// Those that can be hidden.
    pub const HIDEABLE: [Column; 4] = [Self::Size, Self::Modified, Self::Permissions, Self::Owner];
    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Modified => "Modified (UTC)",
            Self::Permissions => "Permissions",
            Self::Owner => "Owner",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Details,
    Icons,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupBy {
    #[default]
    None,
    Type,
    Date,
    Size,
}

impl GroupBy {
    pub const ALL: [GroupBy; 4] = [Self::None, Self::Type, Self::Date, Self::Size];
    pub fn title(self) -> &'static str {
        match self {
            Self::None => "No groups",
            Self::Type => "Type",
            Self::Date => "Date modified",
            Self::Size => "Size",
        }
    }
}

/// The view of one folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub mode: Mode,
    /// Size of the icons, [`ICON_MIN`]..=[`ICON_MAX`].
    pub icon: u16,
    pub sort: Column,
    pub descending: bool,
    pub group: GroupBy,
    pub hidden: BTreeSet<Column>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            mode: Mode::Details,
            icon: 96,
            sort: Column::Name,
            descending: false,
            group: GroupBy::None,
            hidden: BTreeSet::new(),
        }
    }
}

/// The views remembered for one computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Views {
    /// Changed last first.
    pub folders: Vec<(String, Look)>,
    /// Thumbnails of pictures; `None`: on for this computer, off for hosts.
    pub thumbs: Option<bool>,
}

/// `path` is `root` or below it.
fn covers(root: &str, path: &str) -> bool {
    let trim = |p: &str| p.trim_end_matches(['/', '\\']).len();
    let (r, whole) = (&root[..trim(root)], &path[..trim(path)]);
    if same(r, whole) {
        return true;
    }
    whole.is_char_boundary(r.len())
        && whole.len() > r.len()
        && whole[r.len()..].starts_with(['/', '\\'])
        && same(r, &whole[..r.len()])
}

impl Views {
    fn nearest(&self, path: &str, own: bool) -> Look {
        (self.folders.iter())
            .filter(|(p, _)| covers(p, path) && (own || !covers(path, p)))
            .max_by_key(|(p, _)| p.trim_end_matches(['/', '\\']).len())
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
    }

    /// The view of a folder: its own, or that of the nearest folder above.
    pub fn look(&self, path: &str) -> Look {
        self.nearest(path, true)
    }

    /// Remember `look` for `path`, unless it is what the folder above gives
    /// anyway. `false`: nothing changed.
    pub fn set(&mut self, path: &str, look: &Look) -> bool {
        if path.is_empty() {
            return false;
        }
        let before = self.folders.clone();
        self.folders.retain(|(p, _)| !same(p, path));
        if self.nearest(path, false) != *look {
            self.folders.insert(0, (path.to_string(), look.clone()));
            self.folders.truncate(FOLDERS_MAX);
        }
        self.folders != before
    }

    /// The default view for `path` and everything below it.
    pub fn reset(&mut self, path: &str) -> bool {
        let before = self.folders.clone();
        self.folders.retain(|(p, _)| !covers(path, p));
        self.set(path, &Look::default());
        self.folders != before
    }
}

/// Kinds of files told apart by their icon, also the groups of
/// [`GroupBy::Type`], in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileType {
    Folder,
    Document,
    Image,
    Audio,
    Video,
    Archive,
    Code,
    Script,
    Database,
    Key,
    Program,
    Other,
}

impl FileType {
    pub const ALL: [FileType; 12] = [
        Self::Folder,
        Self::Document,
        Self::Image,
        Self::Audio,
        Self::Video,
        Self::Archive,
        Self::Code,
        Self::Script,
        Self::Database,
        Self::Key,
        Self::Program,
        Self::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Folder => "Folders",
            Self::Document => "Documents",
            Self::Image => "Pictures",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Archive => "Archives",
            Self::Code => "Code and settings",
            Self::Script => "Scripts",
            Self::Database => "Databases",
            Self::Key => "Keys and certificates",
            Self::Program => "Programs",
            Self::Other => "Other files",
        }
    }

    pub fn of(e: &Entry) -> FileType {
        if e.is_dir() {
            return Self::Folder;
        }
        Self::of_name(&e.name)
    }

    pub fn of_name(name: &str) -> FileType {
        let n = name.to_ascii_lowercase();
        match n.as_str() {
            "authorized_keys" | "known_hosts" => return Self::Key,
            "dockerfile" | "makefile" | "cmakelists.txt" => return Self::Code,
            ".bashrc" | ".profile" | ".bash_profile" | ".zshrc" => return Self::Script,
            _ if n.starts_with("id_") && !n.contains('.') => return Self::Key,
            _ => {}
        }
        let Some((stem, ext)) = n.rsplit_once('.') else {
            return Self::Other;
        };
        if stem.is_empty() {
            return Self::Other;
        }
        match ext {
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods"
            | "csv" | "ppt" | "pptx" | "odp" | "log" | "tex" | "epub" => Self::Document,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff" | "heic"
            | "avif" | "ico" => Self::Image,
            "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" | "wma" => Self::Audio,
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => Self::Video,
            "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "iso" => {
                Self::Archive
            }
            "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" | "awk" => Self::Script,
            "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "vue" | "php" | "go" | "java" | "kt"
            | "c" | "h" | "cpp" | "hpp" | "cs" | "rb" | "pl" | "lua" | "html" | "css" | "scss"
            | "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "cfg" | "service" => {
                Self::Code
            }
            "sql" | "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "dbf" => Self::Database,
            "pem" | "key" | "crt" | "cer" | "csr" | "pub" | "ppk" | "p12" | "pfx" | "der"
            | "jks" | "asc" | "gpg" => Self::Key,
            "exe" | "msi" | "dll" | "app" | "dmg" | "deb" | "rpm" | "apk" | "appimage" | "so" => {
                Self::Program
            }
            _ => Self::Other,
        }
    }
}

/// The group of an entry: its place among the groups, and its title. `now`:
/// Unix seconds; days are UTC as in the list.
pub fn group_of(e: &Entry, by: GroupBy, now: i64) -> (u8, &'static str) {
    match by {
        GroupBy::None => (0, ""),
        GroupBy::Type => {
            let t = FileType::of(e);
            (t as u8, t.title())
        }
        GroupBy::Date => {
            let Some(t) = e.mtime else {
                return (6, "No date");
            };
            match now.div_euclid(86_400) - t.div_euclid(86_400) {
                ..=0 => (0, "Today"),
                1 => (1, "Yesterday"),
                2..=6 => (2, "Last 7 days"),
                7..=29 => (3, "Last 30 days"),
                30..=364 => (4, "Last 365 days"),
                _ => (5, "Older"),
            }
        }
        GroupBy::Size if e.is_dir() => (0, "Folders"),
        GroupBy::Size => match e.size {
            0 => (1, "Empty"),
            1..=16_383 => (2, "Up to 16 KiB"),
            16_384..=1_048_575 => (3, "16 KiB to 1 MiB"),
            1_048_576..=134_217_727 => (4, "1 to 128 MiB"),
            134_217_728..=1_073_741_823 => (5, "128 MiB to 1 GiB"),
            _ => (6, "1 GiB and more"),
        },
    }
}

/// The longest side of a thumbnail, in pixels.
pub const THUMB: u32 = 160;

/// A small picture, straight RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The largest file read for a thumbnail.
pub fn thumb_limit(local: bool) -> u64 {
    if local { 32 << 20 } else { 4 << 20 }
}

/// A file that can have a thumbnail.
pub fn has_thumb(e: &Entry) -> bool {
    let kind = preview::kind_of(&e.name);
    e.kind == Kind::File && e.size > 0 && matches!(kind, preview::Kind::Image | preview::Kind::Svg)
}

/// Decode a picture small; checked as a preview is (pixels first, nothing
/// loaded from outside).
pub fn thumb(name: &str, bytes: &[u8]) -> Result<Thumb, String> {
    match preview::picture(name, bytes, THUMB)? {
        preview::Shown::Image {
            width,
            height,
            rgba,
            ..
        } => Ok(Thumb {
            width,
            height,
            rgba,
        }),
        _ => Err("not a picture".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(sort: Column) -> Look {
        Look {
            sort,
            ..Default::default()
        }
    }

    #[test]
    fn a_folder_takes_the_view_of_the_nearest_one_above() {
        let mut v = Views::default();
        assert!(v.set("/srv", &look(Column::Size)));
        assert!(v.set("/srv/www/img", &look(Column::Modified)));
        assert_eq!(v.look("/srv/www").sort, Column::Size);
        assert_eq!(v.look("/srv/www/img/2026/").sort, Column::Modified);
        assert_eq!(v.look("/srvx").sort, Column::Name, "only whole names");
        assert_eq!(v.look("/").sort, Column::Name);
        // The same as above: nothing of its own is kept.
        assert!(!v.set("/srv/a", &look(Column::Size)));
        assert!(v.set("/srv/www/img", &look(Column::Size)));
        assert_eq!(v.folders.len(), 1);
        // The root covers everything; a default below it is remembered.
        assert!(v.set("/", &look(Column::Owner)));
        assert!(v.set("/etc", &Look::default()));
        assert_eq!(v.look("/etc/ssh").sort, Column::Name);
        assert_eq!(v.look("/var").sort, Column::Owner);
        assert!(!v.set("", &look(Column::Size)));
    }

    #[test]
    fn reset_clears_the_folder_and_what_is_below() {
        let mut v = Views::default();
        v.set("/", &look(Column::Owner));
        v.set("/srv", &look(Column::Size));
        v.set("/srv/a", &look(Column::Modified));
        assert!(v.reset("/srv"));
        assert_eq!(v.look("/srv/a"), Look::default());
        assert_eq!(v.look("/var").sort, Column::Owner, "others stay");
        assert!(v.reset("/"));
        assert!(v.folders.is_empty());
        assert!(!v.reset("/"));
    }

    #[test]
    fn remembered_folders_are_limited_and_saved() {
        let mut v = Views::default();
        for i in 0..FOLDERS_MAX + 5 {
            v.set(&format!("/d{i}"), &look(Column::Size));
        }
        assert_eq!(v.folders.len(), FOLDERS_MAX);
        assert_eq!(v.look("/d0"), Look::default(), "the oldest went");
        let t = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<Views>(&t).unwrap(), v);
        if cfg!(windows) {
            v.set("C:\\Users\\Me", &look(Column::Owner));
            assert_eq!(v.look("c:\\users\\me\\docs").sort, Column::Owner);
        }
    }

    #[test]
    fn kinds_and_groups() {
        use FileType::*;
        for (n, t) in [
            ("a.RS", Code),
            ("b.tar.gz", Archive),
            ("c.jpeg", Image),
            ("d.docx", Document),
            ("e.sqlite", Database),
            ("id_ed25519", Key),
            ("id_ed25519.pub", Key),
            ("server.crt", Key),
            ("run.sh", Script),
            ("Dockerfile", Code),
            (".gitignore", Other),
            ("README", Other),
        ] {
            assert_eq!(FileType::of_name(n), t, "{n}");
        }
        let day = 86_400;
        let now = 20_000 * day + 5;
        let e = |ago: i64, size| Entry {
            mtime: Some(now - ago * day),
            size,
            kind: Kind::File,
            ..Default::default()
        };
        let date = |ago| group_of(&e(ago, 1), GroupBy::Date, now).1;
        assert_eq!(
            (date(-1), date(0), date(1)),
            ("Today", "Today", "Yesterday")
        );
        assert_eq!(
            (date(6), date(7), date(400)),
            ("Last 7 days", "Last 30 days", "Older")
        );
        let size = |n| group_of(&e(0, n), GroupBy::Size, now).0;
        assert_eq!(
            (size(0), size(1), size(1 << 20), size(1 << 30)),
            (1, 2, 4, 6)
        );
        let dir = Entry {
            kind: Kind::Dir,
            ..Default::default()
        };
        assert_eq!(group_of(&dir, GroupBy::Type, now), (0, "Folders"));
    }

    #[test]
    fn thumbnails_are_small_and_checked() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100"><rect width="400" height="100" fill="#ff0000"/></svg>"##;
        let t = thumb("a.svg", svg).unwrap();
        assert_eq!((t.width, t.height), (160, 40));
        assert_eq!(&t.rgba[..4], &[255, 0, 0, 255]);
        assert!(thumb("a.png", b"not one").is_err());
        assert!(thumb("a.txt", b"text").is_err());
        let e = |name: &str| Entry {
            name: name.into(),
            kind: Kind::File,
            size: 9,
            ..Default::default()
        };
        assert!(has_thumb(&e("a.PNG")) && !has_thumb(&e("a.tiff")));
    }
}
