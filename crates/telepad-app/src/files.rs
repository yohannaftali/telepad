//! File windows (#62–#64): one per host, the local computer on the left and
//! the host on the right, with a transfer queue, file operations (new,
//! rename, delete, permissions, properties) and an editor window
//! ([`crate::editor`]). Pure state and update logic; the runtime does the
//! listing, copying, changing, loading and saving.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use telepad_domain::config::{HostEntry, LOCAL_ALIAS};
use telepad_domain::db::human_size;
use telepad_domain::files::batch;
use telepad_domain::files::between::{Job, Outcome};
use telepad_domain::files::compare::{Gone, SyncPlan, SyncRequest};
use telepad_domain::files::edit::Stamp;
use telepad_domain::files::error::FileError;
use telepad_domain::files::ops::{Measure, Report, check_name};
use telepad_domain::files::places::{Favorite, Places};
use telepad_domain::files::preview::{self, Shown};
use telepad_domain::files::search::{self, Hit, Stats};
use telepad_domain::files::transfer::{
    Decision, Direction, Event, Item, Options, Source, TransferMode,
};
use telepad_domain::files::undo::Change;
use telepad_domain::files::view::{self, Look, Thumb};
use telepad_domain::files::{Entry, Kind, Space, local_join, local_parent, sftp, trash};
use telepad_domain::files::{archive, checksum, usage};
use telepad_domain::secret::Secret;

use telepad_domain::history::{Entry as LogEntry, Kind as LogKind, Outcome as LogOutcome};

use crate::editor::{EdDraft, EdMsg, FileEditor, Load, TabId, Unsaved, has_unsaved};

pub type FmId = u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    #[default]
    Local,
    Remote,
}

/// How the host is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Sftp,
    /// No SFTP server: `sh` listing and `scp -O` copies.
    Fallback,
    /// My Computer (#129): this computer on both sides, no SSH.
    Local,
}

/// What a pane is sorted by: one of its columns.
pub use telepad_domain::files::view::Column as SortCol;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Nav {
    #[default]
    New,
    Back,
    Forward,
}

/// Folders kept for Back.
const HISTORY_MAX: usize = 100;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pane {
    /// Absolute folder shown.
    pub path: String,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub error: Option<String>,
    /// View, sort, groups and columns (#260), those of its folder.
    pub look: Look,
    /// Counts the changes of `entries` and `sizes`: a list prepared for
    /// drawing is good until it changes.
    pub rev: u64,
    /// Folders shown before and, after Back, those to go forward to (#249).
    pub back: Vec<String>,
    pub forward: Vec<String>,
    /// How the folder being listed was asked for.
    nav: Nav,
    /// The favorite being opened, and the last one that could not be.
    favorite: Option<String>,
    pub gone: Option<String>,
    /// Room on the drive / file system shown (#250), when it can be read.
    pub space: Option<Space>,
    /// Folder sizes asked for with Calculate size (#259), until the next
    /// listing.
    pub sizes: BTreeMap<String, FolderSize>,
    /// An archive shown as a read-only folder (#258); `path` stays the
    /// folder it is in.
    pub archive: Option<InArchive>,
    /// Archive work on this pane: the loading screen (#258).
    pub busy: Option<Busy>,
}

/// An archive open in a pane (#258).
#[derive(Debug, Clone, PartialEq)]
pub struct InArchive {
    pub name: String,
    /// The archive on its side.
    pub path: String,
    /// Its copy on this computer (the archive itself there).
    pub local: String,
    pub index: Arc<archive::Index>,
    /// The folder shown inside it.
    pub inside: String,
    /// The pane's folder, shown again on close.
    pub folder: String,
}

/// What a pane's loading screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    pub what: String,
    /// Bytes so far.
    pub done: u64,
    pub total: Option<u64>,
}

/// Where an extraction goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractTo {
    /// The folder the archive is in.
    Here,
    /// Ask for a folder of this computer.
    Pick,
    Folder(Side, String),
}

/// An extraction for the runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractJob {
    pub name: String,
    pub local: String,
    pub index: Arc<archive::Index>,
    pub inside: String,
    /// Names in `inside`; empty = all.
    pub picked: Vec<String>,
    pub to: Side,
    pub dest: String,
}

/// The extraction under way in a window.
#[derive(Debug, Clone, PartialEq)]
pub struct Extraction {
    pub job: ExtractJob,
    pub plan: Option<archive::Plan>,
    /// Only for this extraction, never stored.
    pub password: Option<Secret>,
    pub running: bool,
}

/// A folder's size in the Size column (#259).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderSize {
    Counting,
    /// `partial`: some folders below could not be read, or it stopped.
    Done {
        bytes: u64,
        partial: bool,
    },
    Failed(String),
}

impl Pane {
    /// The listing of another folder than before arrived.
    fn went_to(&mut self, nav: Nav, path: &str) {
        let from = std::mem::replace(&mut self.path, path.to_string());
        match nav {
            Nav::Back => drop(self.back.pop()),
            Nav::Forward => drop(self.forward.pop()),
            Nav::New => {}
        }
        if from.is_empty() || from == path {
            return;
        }
        match nav {
            Nav::Back => self.forward.push(from),
            Nav::Forward => self.back.push(from),
            Nav::New => {
                self.forward.clear();
                self.back.push(from);
                if self.back.len() > HISTORY_MAX {
                    self.back.remove(0);
                }
            }
        }
    }
    /// Status row (#250): how many items, and what is selected.
    pub fn status_text(&self, shown: usize, selected: &BTreeSet<String>) -> String {
        let items = |n: usize| format!("{n} item{}", if n == 1 { "" } else { "s" });
        let mut t = if shown == self.entries.len() {
            items(shown)
        } else {
            format!("{shown} of {}", items(self.entries.len()))
        };
        if selected.is_empty() {
            return t;
        }
        let sel: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| selected.contains(&e.name))
            .collect();
        if sel.is_empty() {
            return t;
        }
        t.push_str(&format!(" · {} selected", sel.len()));
        let folders = sel.iter().filter(|e| e.is_dir()).count();
        if folders < sel.len() {
            let bytes = sel.iter().filter(|e| !e.is_dir()).map(|e| e.size).sum();
            t.push_str(&format!(", {}", human_size(bytes)));
        }
        if folders > 0 {
            let s = if folders == 1 { "" } else { "s" };
            t.push_str(&format!(" ({folders} folder{s} not counted)"));
        }
        t
    }
    /// Entries in display order: folders first, then the chosen sort.
    pub fn sorted(&self, show_hidden: bool, filter: &str) -> Vec<&Entry> {
        let f = filter.trim().to_lowercase();
        let mut v: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| show_hidden || !e.hidden)
            .filter(|e| f.is_empty() || e.name.to_lowercase().contains(&f))
            .collect();
        let down = self.look.descending;
        let turn = |by: std::cmp::Ordering| if down { by.reverse() } else { by };
        let dirs = |a: &Entry, b: &Entry| b.is_dir().cmp(&a.is_dir());
        if self.look.sort == SortCol::Name {
            // Lower case once per name: a folder can hold 100 000 (#260).
            let mut named: Vec<(String, &Entry)> =
                v.into_iter().map(|e| (e.name.to_lowercase(), e)).collect();
            named.sort_by(|(a, x), (b, y)| dirs(x, y).then_with(|| turn(a.cmp(b))));
            return named.into_iter().map(|(_, e)| e).collect();
        }
        v.sort_by(|a, b| {
            let by = match self.look.sort {
                SortCol::Name => a.name.cmp(&b.name),
                SortCol::Size => a.size.cmp(&b.size),
                SortCol::Modified => a.mtime.cmp(&b.mtime),
                SortCol::Permissions => a.perm.cmp(&b.perm),
                SortCol::Owner => a.owner.cmp(&b.owner),
            };
            dirs(a, b).then(turn(by))
        });
        v
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TState {
    /// Folders being expanded, existing files looked up.
    Planning,
    /// Waiting for the user's answers about existing files.
    Asking,
    /// rsync dry run done, waiting for Run.
    Previewed(Vec<String>),
    /// A large copy waiting for another large one of this window (#256).
    Queued,
    Running,
    Done {
        copied: usize,
        skipped: usize,
        failed: usize,
    },
    Failed(String),
    Cancelled,
}

impl TState {
    pub fn finished(&self) -> bool {
        matches!(
            self,
            TState::Done { .. } | TState::Failed(_) | TState::Cancelled
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transfer {
    pub id: u64,
    pub direction: Direction,
    /// "3 items → /srv/www".
    pub title: String,
    pub sources: Vec<Source>,
    pub dest: String,
    pub rsync: bool,
    pub state: TState,
    pub items: Vec<Item>,
    pub decisions: HashMap<usize, Decision>,
    pub current: String,
    pub done_items: usize,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub started: Option<Instant>,
    pub errors: Vec<String>,
    /// Transfer settings when it was started (#131).
    pub opts: Options,
    /// Between any two computers, also a move (#254); `None`: from one pane
    /// to the other.
    pub between: Option<Between>,
    /// Waits between chunks (#256).
    pub paused: bool,
    /// Since when, so the speed leaves the pause out.
    pub paused_at: Option<Instant>,
    /// The attempt before a Retry: its answers hold, and a part goes on
    /// only when its source is unchanged since then.
    pub previous: Option<Attempt>,
    /// Items copied / found different by Verify.
    pub done: BTreeSet<usize>,
    pub bad: BTreeSet<usize>,
    /// Files whose copies were compared (Verify).
    pub verified: Option<usize>,
}

/// From this size a transfer waits for another large one of its window.
pub const LARGE: u64 = 64 * 1024 * 1024;

impl Transfer {
    /// Retry can go on: it ended without copying everything.
    pub fn can_retry(&self) -> bool {
        matches!(&self.state, TState::Failed(_) | TState::Cancelled)
            || matches!(self.state, TState::Done { failed, .. } if failed > 0)
    }
    /// Hold or go on; `false`: nothing to change.
    fn set_paused(&mut self, on: bool, now: Instant) -> bool {
        if self.state != TState::Running || self.paused == on {
            return false;
        }
        self.paused = on;
        if on {
            self.paused_at = Some(now);
        } else if let Some(at) = self.paused_at.take() {
            self.started = self.started.map(|t| t + now.duration_since(at));
        }
        true
    }
    /// Time left at the speed so far.
    pub fn left(&self, now: Instant) -> Option<std::time::Duration> {
        let speed = self.speed(now).filter(|v| *v > 0.0)?;
        let rest = self.bytes_total.saturating_sub(self.bytes_done) as f64;
        Some(std::time::Duration::from_secs_f64(rest / speed))
    }
    /// Bytes per second since the copy started.
    pub fn speed(&self, now: Instant) -> Option<f64> {
        let now = self.paused_at.unwrap_or(now);
        let t = now.duration_since(self.started?).as_secs_f64();
        (t > 0.5).then(|| self.bytes_done as f64 / t)
    }
}

/// The overwrite question of a transfer: every file that exists (#256). The
/// answers are the transfer's `decisions`, Skip until chosen otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub transfer: u64,
    /// Item indexes of existing files, in order.
    pub conflicts: Vec<usize>,
}

/// What a transfer did before a Retry (#256).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attempt {
    pub items: Vec<Item>,
    pub decisions: HashMap<usize, Decision>,
    /// Items copied.
    pub done: BTreeSet<usize>,
    /// Items copied, but Verify found a difference.
    pub bad: BTreeSet<usize>,
}

impl Attempt {
    /// Everything of source `src` was copied (and so moved away).
    fn moved(&self, src: &str) -> bool {
        let below = |p: &str| {
            p.strip_prefix(src)
                .is_some_and(|r| r.is_empty() || r.starts_with(['/', '\\']))
        };
        let mut of = (0..self.items.len())
            .filter(|&i| below(&self.items[i].src))
            .peekable();
        // A folder that existed counts as skipped, not copied.
        of.peek().is_some()
            && of.all(|i| self.done.contains(&i) || (self.items[i].is_dir && !self.items[i].whole))
    }
}

/// A file operation the user asked for (toolbar, right-click menu, keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    /// F7
    NewFolder,
    NewFile,
    /// F2 (one selected item)
    Rename,
    /// Del (selected items)
    Delete,
    /// One selected item: size, dates, permissions, owner.
    Properties,
    /// Host side only: mode of the selected items.
    Permissions,
    /// F4 (one selected file): open it in the editor.
    Edit,
    /// The selected items into a folder created for them (#254).
    MoveToNew,
    /// Shift+Del: not into this computer's Recycle Bin.
    DeleteForever,
}

/// An operation that can be undone, or made again (#255).
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub side: Side,
    /// As in the history: "Rename a.txt → b.txt".
    pub label: String,
    pub changes: Vec<Change>,
}

/// Steps kept for undo.
const UNDO_MAX: usize = 50;

/// Copied or cut items (#254), shared by all file windows.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// The computer they are on ([`place_key`]).
    pub alias: String,
    pub sources: Vec<Source>,
    pub cut: bool,
    /// Their paths, as put on the system clipboard: when something else is
    /// there at Paste, that is what the user copied last.
    pub text: String,
}

/// Copy or move paths of one computer into a folder of a pane (#254).
#[derive(Debug, Clone, PartialEq)]
pub struct Relocate {
    /// Computer of the sources ([`place_key`]).
    pub from: String,
    pub sources: Vec<Source>,
    pub to: Side,
    pub dest: String,
    pub mv: bool,
}

/// The two ends of a [`Relocate`] transfer.
#[derive(Debug, Clone, PartialEq)]
pub struct Between {
    pub from: String,
    pub to: String,
    pub job: Job,
}

/// The dialog open in a file window.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogKind {
    NewFolder,
    NewFile,
    Rename {
        from: String,
    },
    /// Asks once for all items; `measure`: files / bytes inside each (while
    /// `None` the sizes are being counted).
    Delete {
        items: Vec<Entry>,
        measure: Option<Result<Vec<Measure>, String>>,
        /// Not into the Recycle Bin (always on a host).
        forever: bool,
        /// Why the Recycle Bin did not take them, one line per item.
        refused: Vec<String>,
    },
    Properties {
        item: Entry,
        path: String,
        measure: Option<Result<Measure, String>>,
        /// SHA-256 / MD5, made only on a click (#259).
        sums: Option<Result<checksum::Sums, String>>,
        summing: bool,
    },
    Permissions {
        items: Vec<Entry>,
    },
    MoveToNew {
        items: Vec<String>,
    },
    /// Several items by rule (#257); the rules are in the draft.
    BatchRename {
        items: Vec<Entry>,
    },
    /// Name and format of a new archive of `items` (#258).
    Compress {
        items: Vec<String>,
    },
    /// The password of an encrypted zip.
    ArchivePassword {
        name: String,
    },
    /// Files an extraction would replace: Overwrite / Skip / Newer only.
    ArchiveExisting {
        existing: Vec<String>,
        files: usize,
        bytes: u64,
    },
    /// Folders are about to be moved to or from a host.
    MoveFolders(Relocate),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub side: Side,
    /// Folder the items are in.
    pub dir: String,
    pub kind: DialogKind,
    /// Why the last attempt failed (the dialog stays open).
    pub error: Option<String>,
    /// Waiting for the runtime.
    pub busy: bool,
}

/// Work for the runtime (both sides; the host side over SFTP).
#[derive(Debug, Clone, PartialEq)]
pub enum FileOp {
    NewFolder {
        dir: String,
        name: String,
    },
    NewFile {
        dir: String,
        name: String,
    },
    Rename {
        dir: String,
        from: String,
        to: String,
    },
    Delete {
        dir: String,
        items: Vec<Entry>,
    },
    /// Batch rename (#257): old and new names.
    RenameMany {
        dir: String,
        pairs: Vec<(String, String)>,
    },
    /// Into this computer's Recycle Bin (#255).
    Recycle {
        dir: String,
        items: Vec<Entry>,
    },
    /// Take the changes back, or make them again → [`FmMsg::Undone`].
    Undo {
        changes: Vec<Change>,
        redo: bool,
    },
    Chmod {
        dir: String,
        items: Vec<Entry>,
        mode: u32,
        recursive: bool,
    },
    MoveToNew {
        dir: String,
        name: String,
        items: Vec<String>,
    },
    /// Files / bytes inside → [`FmMsg::Measured`].
    Measure {
        dir: String,
        items: Vec<Entry>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Connecting,
    Ready,
}

/// A tab of a pane (#251). The shown tab's folder is the pane itself
/// (`FileSession::local` / `remote`); the others keep theirs here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaneTab {
    pub id: u64,
    pub pinned: bool,
    /// Not shown: its folder and what the window showed of it.
    pub kept: Option<Box<(Pane, TabView)>>,
}

/// What a pane shows of a tab besides its folder (#251).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabView {
    pub path: String,
    pub filter: String,
    pub selected: BTreeSet<String>,
    pub parent: bool,
    pub anchor: Option<String>,
    pub cursor: Option<(String, usize)>,
}

/// A tab of a saved layout (#251).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTab {
    pub side: Side,
    pub path: String,
    pub pinned: bool,
    pub shown: bool,
}

impl SavedTab {
    /// `L1/srv`: side, then 1 shown + 2 pinned, then the path.
    pub fn token(&self) -> String {
        let side = if self.side == Side::Local { 'L' } else { 'R' };
        let flags = u8::from(self.shown) + 2 * u8::from(self.pinned);
        format!("{side}{flags}{}", self.path)
    }
    pub fn parse(t: &str) -> Option<Self> {
        let mut c = t.chars();
        let side = match c.next()? {
            'L' => Side::Local,
            'R' => Side::Remote,
            _ => return None,
        };
        let flags = c.next()?.to_digit(10).filter(|f| *f < 4)?;
        let path = c.as_str().to_string();
        (!path.is_empty()).then_some(SavedTab {
            side,
            path,
            pinned: flags & 2 != 0,
            shown: flags & 1 != 0,
        })
    }
}

/// The preview of an item (#252), in the preview pane or Quick Look.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub seq: u64,
    pub side: Side,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    /// Quick Look (Space) is open on it.
    pub quick: bool,
    /// Load anyway was asked for.
    pub full: bool,
    pub state: PvState,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PvState {
    Loading,
    Ready(Arc<Shown>),
    Failed(String),
    /// Not read without Load anyway, and why.
    TooBig(String),
    /// No preview for this kind, and why.
    NoPreview(String),
}

/// A picture asked for (#260).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbItem {
    pub side: Side,
    pub path: String,
    pub name: String,
    /// Size and time of the file it is of.
    pub stamp: (u64, Option<i64>),
}

#[derive(Debug, Clone, PartialEq)]
struct GotThumb {
    stamp: (u64, Option<i64>),
    /// `None`: it could not be made.
    image: Option<Arc<Thumb>>,
    seq: u64,
}

/// Thumbnails of a window (#260), at most [`THUMBS_MAX`]; the oldest go.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Thumbs {
    got: HashMap<(Side, String), GotThumb>,
    seq: u64,
    pub asked: BTreeMap<Side, Vec<ThumbItem>>,
}

/// 160 × 160 pixels are 100 KiB: at most 80 MiB per window.
pub const THUMBS_MAX: usize = 800;

impl Thumbs {
    fn known(&self, side: Side, path: &str, e: &Entry) -> bool {
        (self.got.get(&(side, path.to_string()))).is_some_and(|g| g.stamp == (e.size, e.mtime))
    }
    /// `None`: not there yet; `Some(None)`: there is none.
    pub fn get(&self, side: Side, path: &str, e: &Entry) -> Option<Option<&Arc<Thumb>>> {
        let g = self.got.get(&(side, path.to_string()))?;
        (g.stamp == (e.size, e.mtime)).then_some(g.image.as_ref())
    }
    pub fn holds(&self, side: Side, path: &str) -> bool {
        self.got.contains_key(&(side, path.to_string()))
    }
    pub fn waiting(&self, side: Side, path: &str) -> bool {
        (self.asked.get(&side)).is_some_and(|v| v.iter().any(|i| i.path == path))
    }
    fn put(&mut self, item: ThumbItem, image: Option<Arc<Thumb>>) {
        self.seq += 1;
        let got = GotThumb {
            stamp: item.stamp,
            image,
            seq: self.seq,
        };
        self.got.insert((item.side, item.path), got);
        if self.got.len() > THUMBS_MAX
            && let Some(k) = (self.got.iter())
                .min_by_key(|(_, g)| g.seq)
                .map(|(k, _)| k.clone())
        {
            self.got.remove(&k);
        }
    }
}

/// Why this pane has no thumbnails; `None`: it can (#260).
pub fn thumbs_blocked(s: &FileSession, side: Side) -> Option<&'static str> {
    if s.pane(side).archive.is_some() {
        Some("Inside an archive: extract first")
    } else if side == Side::Remote && s.mode == Mode::Fallback {
        Some("Needs SFTP on the host")
    } else {
        None
    }
}

/// Thumbnails are on for the computer of a pane: always for this one unless
/// switched off, for a host only when switched on.
pub fn thumbs_on(s: &FileSession, side: Side, places: &BTreeMap<String, Places>) -> bool {
    let chosen = places.get(place_key(s, side)).and_then(|p| p.views.thumbs);
    chosen.unwrap_or(s.local_side(side))
}

/// Disk use below a folder (#259): the scan, and where in it the view is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageView {
    pub seq: u64,
    pub side: Side,
    pub root: String,
    pub running: bool,
    /// Items counted so far.
    pub items: u64,
    pub scan: Option<usage::Scan>,
    pub error: Option<String>,
    /// Folder names from the root to the one shown.
    pub at: Vec<String>,
}

impl UsageView {
    /// The folder shown, when it has been scanned.
    pub fn shown(&self) -> Option<&usage::Node> {
        self.scan.as_ref()?.root.at(&self.at)
    }
}

/// A search below a pane's folder (#253) and what it found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchView {
    pub seq: u64,
    pub side: Side,
    pub root: String,
    /// The search as it was run.
    pub text: String,
    pub running: bool,
    pub hits: Vec<Hit>,
    pub stats: Option<Stats>,
    pub error: Option<String>,
}

/// An item put on the shelf (#251), on any computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    /// The computer ([`place_key`]).
    pub alias: String,
    pub path: String,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct FileSession {
    pub id: FmId,
    pub host: HostEntry,
    pub status: Status,
    pub mode: Mode,
    /// Connection error (window shows it with Retry).
    pub error: Option<String>,
    pub local: Pane,
    pub remote: Pane,
    pub remote_home: String,
    /// This computer's home folder, known once connected.
    pub local_home: String,
    pub transfers: Vec<Transfer>,
    pub ask: Option<Ask>,
    /// rsync usable on both sides (else why not); `None` while checking.
    pub rsync: Option<Result<(), String>>,
    pub dialog: Option<Dialog>,
    /// Errors of the last delete / permission change (one line per item).
    pub op_errors: Vec<String>,
    /// The editor window's tabs (#64).
    pub editor: FileEditor,
    /// A remote file (relative to the home folder) to open in the editor once
    /// connected (#85: Edit file of Authorized keys).
    pub pending_edit: Option<String>,
    /// Left with transfers running when the workspace changed (#99): no
    /// window, the transfers go on; shown again when its host's files are
    /// opened, closed when the last transfer ends.
    pub background: bool,
    /// Folders to show once connected (from a workspace), instead of the
    /// remembered ones.
    pub start_paths: Option<(String, String)>,
    /// Files to open in the editor once connected (from a workspace).
    pub open_paths: Vec<(Side, String)>,
    /// One-line note shown in the window (e.g. a folder that is gone).
    pub notice: Option<String>,
    /// History of this host's transfers and file operations (#100),
    /// oldest first.
    pub history: Vec<telepad_domain::history::Entry>,
    /// Transfer settings of this host (#131): mode, new and updated only,
    /// excluded folders.
    pub opts: Options,
    /// The Synchronize dialog (#131).
    pub sync: Option<SyncView>,
    /// Operations that can be undone, and those undone that can be made
    /// again (#255), the last one at the end. Not kept after the window.
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    /// The step being undone or (`true`) made again.
    pub undoing: Option<(Step, bool)>,
    next_transfer: u64,
    /// Tabs of each pane and the one shown (#251).
    pub tabs: BTreeMap<Side, Vec<PaneTab>>,
    pub shown: BTreeMap<Side, usize>,
    next_tab: u64,
    /// Tabs whose listing is on its way, per pane, in the order asked: the
    /// window's worker answers in that order.
    listing: BTreeMap<Side, std::collections::VecDeque<u64>>,
    /// The search of the Search tab (#253).
    pub search: Option<SearchView>,
    /// Pictures of the icons view (#260).
    pub thumbs: Thumbs,
    /// The Disk use tab (#259).
    pub usage: Option<UsageView>,
    /// The extraction asked for or running (#258).
    pub extraction: Option<Extraction>,
    next_usage: u64,
    next_search: u64,
    /// The preview shown (#252) and the number of the last one asked for.
    pub preview: Option<Preview>,
    next_preview: u64,
    /// Tabs of a saved layout, made once connected.
    saved_tabs: Vec<SavedTab>,
}

/// The Synchronize dialog: the two folders, and the plan once previewed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncView {
    pub left: String,
    pub right: String,
    /// Planning in the runtime.
    pub busy: bool,
    pub plan: Option<Result<SyncPlan, String>>,
    /// The request the plan was made for (Synchronize runs only that).
    pub planned: Option<SyncRequest>,
}

impl FileSession {
    /// A window on `host`, not connected yet.
    pub fn new(host: HostEntry) -> Self {
        Self {
            id: Default::default(),
            host,
            status: Default::default(),
            mode: Default::default(),
            error: Default::default(),
            local: Default::default(),
            remote: Default::default(),
            remote_home: Default::default(),
            local_home: Default::default(),
            transfers: Default::default(),
            ask: Default::default(),
            rsync: Default::default(),
            dialog: Default::default(),
            op_errors: Default::default(),
            editor: Default::default(),
            pending_edit: Default::default(),
            background: Default::default(),
            start_paths: Default::default(),
            open_paths: Default::default(),
            notice: Default::default(),
            history: Default::default(),
            opts: Default::default(),
            sync: Default::default(),
            undo: Default::default(),
            redo: Default::default(),
            undoing: Default::default(),
            next_transfer: Default::default(),
            tabs: Default::default(),
            shown: Default::default(),
            next_tab: Default::default(),
            listing: Default::default(),
            search: Default::default(),
            thumbs: Default::default(),
            usage: Default::default(),
            extraction: Default::default(),
            next_usage: Default::default(),
            next_search: Default::default(),
            preview: Default::default(),
            next_preview: Default::default(),
            saved_tabs: Default::default(),
        }
    }

    pub fn pane(&self, side: Side) -> &Pane {
        match side {
            Side::Local => &self.local,
            Side::Remote => &self.remote,
        }
    }
    pub(crate) fn pane_mut(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }
    /// The pane shows this computer: the left one always, the right one
    /// for My Computer (#129).
    pub fn local_side(&self, side: Side) -> bool {
        side == Side::Local || self.host.is_local()
    }
    pub fn transfer(&self, id: u64) -> Option<&Transfer> {
        self.transfers.iter().find(|t| t.id == id)
    }

    /// (local, remote) folders shown, or the ones it will show.
    /// The tabs of a pane; at least the one shown.
    pub fn pane_tabs(&self, side: Side) -> &[PaneTab] {
        self.tabs.get(&side).map_or(&[], Vec::as_slice)
    }

    pub fn shown_tab(&self, side: Side) -> usize {
        self.shown.get(&side).copied().unwrap_or(0)
    }

    /// Id of the tab shown; 0 before it has one.
    pub fn shown_tab_id(&self, side: Side) -> u64 {
        self.pane_tabs(side)
            .get(self.shown_tab(side))
            .map_or(0, |t| t.id)
    }

    /// Folder of a tab.
    pub fn tab_path(&self, side: Side, i: usize) -> &str {
        match self.pane_tabs(side).get(i).and_then(|t| t.kept.as_deref()) {
            Some((p, v)) if p.path.is_empty() => &v.path,
            Some((p, _)) => &p.path,
            None => &self.pane(side).path,
        }
    }

    fn new_tab_id(&mut self) -> u64 {
        self.next_tab += 1;
        self.next_tab
    }

    /// The shown tab's id; the pane gets its first tab here.
    fn shown_id(&mut self, side: Side) -> u64 {
        if self.pane_tabs(side).is_empty() {
            let id = self.new_tab_id();
            self.tabs.insert(
                side,
                vec![PaneTab {
                    id,
                    ..Default::default()
                }],
            );
            self.shown.insert(side, 0);
        }
        self.shown_tab_id(side)
    }

    /// Every tab as a layout keeps it (#251).
    pub fn saved_tabs(&self) -> Vec<SavedTab> {
        if self.status != Status::Ready {
            return self.saved_tabs.clone();
        }
        [Side::Local, Side::Remote]
            .into_iter()
            .flat_map(|side| {
                (0..self.pane_tabs(side).len().max(1)).map(move |i| SavedTab {
                    side,
                    path: self.tab_path(side, i).to_string(),
                    pinned: self.pane_tabs(side).get(i).is_some_and(|t| t.pinned),
                    shown: i == self.shown_tab(side),
                })
            })
            .filter(|t| !t.path.is_empty())
            .collect()
    }

    pub fn folders(&self) -> (String, String) {
        if self.local.path.is_empty() && self.remote.path.is_empty() {
            return self.start_paths.clone().unwrap_or_default();
        }
        (self.local.path.clone(), self.remote.path.clone())
    }

    /// Transfers that keep running without the user (planning or copying).
    pub fn running_transfers(&self) -> usize {
        self.transfers
            .iter()
            .filter(|t| matches!(t.state, TState::Planning | TState::Queued | TState::Running))
            .count()
    }

    /// Transfers waiting for the user (overwrite question, rsync preview).
    pub fn waiting_transfers(&self) -> usize {
        self.transfers
            .iter()
            .filter(|t| matches!(t.state, TState::Asking | TState::Previewed(_)))
            .count()
    }
    fn transfer_mut(&mut self, id: u64) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|t| t.id == id)
    }
}

/// Name of the parent folder's row in a pane.
pub const PARENT: &str = "..";

/// Letters typed within this time belong to one name (#250).
const TYPE_PAUSE: Duration = Duration::from_millis(1000);

/// Where a key moves a pane's cursor (#250).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// In the icons view (#260); there Up and Down go one line.
    Left,
    Right,
}

/// The Copy / Move menu where items were dropped (#254).
#[derive(Debug, Clone, PartialEq)]
pub struct DropMenu {
    pub from: Side,
    pub names: Vec<String>,
    pub to: Side,
    pub into: Option<String>,
    pub pos: (f32, f32),
}

/// Text the window binds to.
#[derive(Debug, Clone, Default)]
pub struct FileDraft {
    pub local_path: String,
    pub remote_path: String,
    pub local_filter: String,
    pub remote_filter: String,
    pub selected_local: BTreeSet<String>,
    pub selected_remote: BTreeSet<String>,
    /// Pane that was clicked last (F5 copies from it).
    pub active: Option<Side>,
    pub show_hidden: bool,
    pub use_rsync: bool,
    /// Name field of New folder / New file / Rename.
    pub name: String,
    /// Permissions dialog: mode bits and the octal text bound to them.
    pub mode: u32,
    pub mode_text: String,
    /// Permissions dialog: also everything inside folders.
    pub recursive: bool,
    /// The editor's texts and find bar.
    pub editor: EdDraft,
    /// The History tab of the transfer panel is shown (#100), its filters
    /// and whether Clear waits for its confirmation.
    pub show_history: bool,
    pub history_filter: String,
    pub history_dir: Option<Direction>,
    pub history_failed: bool,
    pub history_clear: bool,
    /// Panes whose `..` row is highlighted (#130; never copied or deleted).
    pub parent_selected: BTreeSet<Side>,
    /// Row clicked last per pane: Shift+click selects from it (#130).
    pub anchor: BTreeMap<Side, String>,
    /// Row the keyboard is on per pane (#250): its name (`..` = the parent
    /// row) and where it was drawn, for when that name is gone.
    pub cursor: BTreeMap<Side, (String, usize)>,
    /// The cursor moved: the pane scrolls it into view.
    pub scroll_to: Option<Side>,
    /// Rows a pane shows at a time (Page Up / Page Down).
    pub page_rows: BTreeMap<Side, usize>,
    /// Letters typed to jump to a name, and when the last one came.
    pub typed: String,
    pub typed_at: Option<Instant>,
    /// The preview pane is on (#252), and the item waited for before it is
    /// read (a short delay while the selection moves).
    pub show_preview: bool,
    pub preview_wait: Option<(Side, String, Instant)>,
    /// Icons in a line of the icons view (#260); none in the details view.
    pub line: BTreeMap<Side, usize>,
    /// Groups folded in, by their title.
    pub folded: BTreeSet<(Side, String)>,
    /// Names of each pane as drawn, for Quick Look's arrow keys.
    pub order: BTreeMap<Side, Vec<String>>,
    /// The Search tab is shown (#253), its text, and on this computer the
    /// text waited for while it is typed.
    pub show_search: bool,
    /// The Disk use tab is shown (#259).
    pub show_usage: bool,
    /// The value pasted in Properties to compare the checksums with.
    pub expected_sum: String,
    /// The password typed for an encrypted zip (#258); emptied once used.
    pub archive_password: Secret,
    /// Compress makes a .tar.gz, not a .zip.
    pub compress_tar: bool,
    pub search_text: String,
    pub search_wait: Option<(String, Instant)>,
    /// The search box takes the keys when it is next drawn.
    pub search_focus: bool,
    /// Selected once its folder is listed (a search result opened).
    pub select_after: Option<(Side, String)>,
    /// The Shelf tab of the transfer panel is shown (#251).
    pub show_shelf: bool,
    /// Panes whose path is a text box now, not its clickable parts (#249).
    pub edit_path: BTreeSet<Side>,
    /// Rules of Batch rename, kept for the next time.
    pub batch: batch::Rules,
    /// Items dropped with the right button or Alt: Copy or Move is asked.
    pub drop_menu: Option<DropMenu>,
    /// The Edit favorites dialog and its rows.
    pub fav_form: Option<(Side, Vec<Favorite>)>,
    /// Compare directories (#131) is on, and identical entries are hidden.
    pub compare: bool,
    pub hide_same: bool,
    /// The Synchronize form.
    pub sync: SyncRequest,
    /// The Transfer settings dialog is open, and its form.
    pub show_opts: bool,
    pub opts_form: Options,
    pub opts_exclude: String,
}

impl FileDraft {
    pub fn selected(&self, side: Side) -> &BTreeSet<String> {
        match side {
            Side::Local => &self.selected_local,
            Side::Remote => &self.selected_remote,
        }
    }
    pub fn selected_mut(&mut self, side: Side) -> &mut BTreeSet<String> {
        match side {
            Side::Local => &mut self.selected_local,
            Side::Remote => &mut self.selected_remote,
        }
    }
    /// Nothing selected in this pane (also not its `..` row).
    pub fn clear_selection(&mut self, side: Side) {
        self.selected_mut(side).clear();
        self.parent_selected.remove(&side);
        self.anchor.remove(&side);
        self.cursor.remove(&side);
        self.typed.clear();
    }
    /// Select only `name` and put the cursor on it.
    pub(crate) fn select_one(&mut self, side: Side, name: &str) {
        self.clear_selection(side);
        self.selected_mut(side).insert(name.to_string());
        self.anchor.insert(side, name.to_string());
        self.cursor.insert(side, (name.to_string(), 0));
        self.scroll_to = Some(side);
    }
    /// Move the cursor (#250). `order`: the rows shown, with `..` when there
    /// is one. Plain = select only that row, `shift` = the rows from the
    /// anchor to it, `ctrl` = the selection stays.
    pub fn move_cursor(&mut self, side: Side, order: &[&str], to: Move, ctrl: bool, shift: bool) {
        let Some(last) = order.len().checked_sub(1) else {
            return;
        };
        self.typed.clear();
        let page = self.page_rows.get(&side).copied().unwrap_or(10).max(1);
        let line = self.line.get(&side).copied().unwrap_or(1).max(1);
        let at = self.cursor_at(side, order);
        let i = match (to, at) {
            (Move::Home, _) => 0,
            (Move::End, _) => last,
            (_, None) => 0,
            // The row the cursor was on is gone (deleted): the one in its place.
            (Move::Down, Some((i, false))) => i,
            (Move::Right, Some((i, false))) => i,
            (Move::Down, Some((i, true))) => (i + line).min(last),
            (Move::Up, Some((i, _))) => i.saturating_sub(line),
            (Move::Right, Some((i, true))) => (i + 1).min(last),
            (Move::Left, Some((i, _))) => i.saturating_sub(1),
            (Move::PageDown, Some((i, _))) => (i + page).min(last),
            (Move::PageUp, Some((i, _))) => i.saturating_sub(page),
        };
        self.put_cursor(side, order, i, ctrl, shift);
    }
    /// Index of the cursor in `order`, and whether its row is still there.
    fn cursor_at(&self, side: Side, order: &[&str]) -> Option<(usize, bool)> {
        let (name, was) = self.cursor.get(&side)?;
        match order.iter().position(|n| n == name) {
            Some(i) => Some((i, true)),
            None => Some(((*was).min(order.len().checked_sub(1)?), false)),
        }
    }
    fn put_cursor(&mut self, side: Side, order: &[&str], i: usize, ctrl: bool, shift: bool) {
        let Some(&name) = order.get(i) else {
            return;
        };
        if shift {
            let from = self
                .anchor
                .get(&side)
                .and_then(|a| order.iter().position(|n| n == a))
                .or_else(|| self.cursor_at(side, order).map(|(i, _)| i))
                .unwrap_or(i);
            let rows = &order[from.min(i)..=from.max(i)];
            self.parent_selected.remove(&side);
            self.anchor.insert(side, order[from].to_string());
            let sel = self.selected_mut(side);
            if !ctrl {
                sel.clear();
            }
            sel.extend(rows.iter().filter(|n| **n != PARENT).map(|n| n.to_string()));
        } else if !ctrl {
            if name == PARENT {
                self.click_parent(side);
            } else {
                self.click_row(side, name, &[], false, false);
            }
            self.anchor.insert(side, name.to_string());
        }
        self.cursor.insert(side, (name.to_string(), i));
        self.scroll_to = Some(side);
    }
    /// Ctrl+Space: the row under the cursor in or out of the selection.
    pub fn toggle_cursor(&mut self, side: Side) {
        if let Some((name, i)) = self.cursor.get(&side).cloned()
            && name != PARENT
        {
            self.click_row(side, &name, &[], true, false);
            self.cursor.insert(side, (name, i));
        }
    }
    /// Every row shown (never `..`).
    pub fn select_all(&mut self, side: Side, order: &[&str]) {
        self.parent_selected.remove(&side);
        *self.selected_mut(side) = names_of(order);
    }
    /// The rows shown that are not selected.
    pub fn invert(&mut self, side: Side, order: &[&str]) {
        self.parent_selected.remove(&side);
        let sel = self.selected_mut(side);
        *sel = names_of(order).difference(sel).cloned().collect();
    }
    /// Letters typed in the list: jump to the next name that starts with
    /// them. The same letter again goes on to the next such name.
    pub fn type_to(&mut self, side: Side, order: &[&str], text: &str, now: Instant) {
        if self
            .typed_at
            .is_none_or(|t| now.saturating_duration_since(t) > TYPE_PAUSE)
        {
            self.typed.clear();
        }
        // A space only inside a name being typed.
        if self.typed.is_empty() && text.trim().is_empty() {
            return;
        }
        self.typed.push_str(&text.to_lowercase());
        self.typed_at = Some(now);
        let n = order.len();
        let at = self.cursor_at(side, order).map(|(i, _)| i);
        let find = |start: usize, what: &str| {
            (0..n)
                .map(|k| (start + k) % n)
                .find(|&i| order[i] != PARENT && order[i].to_lowercase().starts_with(what))
        };
        let next = at.map_or(0, |i| i + 1);
        let one = self.typed.chars().next().unwrap_or(' ').to_string();
        let same = self.typed.chars().all(|c| one.starts_with(c));
        let hit = if self.typed.chars().count() == 1 {
            find(next, &self.typed)
        } else {
            find(at.unwrap_or(0), &self.typed).or_else(|| same.then(|| find(next, &one)).flatten())
        };
        if let Some(i) = hit {
            self.put_cursor(side, order, i, false, false);
        }
    }
    /// What Enter opens: the row under the cursor, else the one selected.
    pub fn open_target(&self, side: Side) -> Option<String> {
        self.cursor
            .get(&side)
            .map(|(n, _)| n.clone())
            .or_else(|| match self.selected(side) {
                s if s.len() == 1 => s.first().cloned(),
                _ => None,
            })
    }
    /// A click on a row (#130): plain = only this row, Ctrl = toggle it,
    /// Shift = the rows from the last clicked one to this (in `order`).
    pub fn click_row(&mut self, side: Side, name: &str, order: &[&str], ctrl: bool, shift: bool) {
        self.parent_selected.remove(&side);
        let from = self
            .anchor
            .get(&side)
            .and_then(|a| order.iter().position(|n| n == a));
        let to = order.iter().position(|n| *n == name);
        self.cursor
            .insert(side, (name.to_string(), to.unwrap_or(0)));
        let sel = self.selected_mut(side);
        match (shift, from, to) {
            (true, Some(a), Some(b)) => {
                if !ctrl {
                    sel.clear();
                }
                for n in &order[a.min(b)..=a.max(b)] {
                    sel.insert((*n).to_string());
                }
                return;
            }
            _ if ctrl => {
                if !sel.remove(name) {
                    sel.insert(name.to_string());
                }
            }
            _ => {
                sel.clear();
                sel.insert(name.to_string());
            }
        }
        self.anchor.insert(side, name.to_string());
    }
    /// A click on the `..` row: it alone is highlighted.
    pub fn click_parent(&mut self, side: Side) {
        self.clear_selection(side);
        self.parent_selected.insert(side);
        self.cursor.insert(side, (PARENT.to_string(), 0));
    }
    /// Typing on this computer searches after this pause (#253).
    pub const SEARCH_DELAY: Duration = Duration::from_millis(400);

    /// The text to search for now while typing on this computer: once it
    /// has not changed for [`Self::SEARCH_DELAY`].
    pub fn search_due(&mut self, now: Instant) -> bool {
        let text = self.search_text.trim().to_string();
        match &self.search_wait {
            Some((t, at)) if *t == text => {
                let due = now.saturating_duration_since(*at) >= Self::SEARCH_DELAY;
                if due {
                    self.search_wait = None;
                }
                due
            }
            _ => {
                self.search_wait = Some((text, now));
                false
            }
        }
    }

    /// The preview pane waits this long after the selection moved (#252).
    pub const PREVIEW_DELAY: Duration = Duration::from_millis(350);

    /// The item the preview pane should show now, once the selection has
    /// rested on it for [`Self::PREVIEW_DELAY`].
    pub fn preview_due(&mut self, target: Option<(Side, String)>, now: Instant) -> Option<String> {
        let Some((side, name)) = target else {
            self.preview_wait = None;
            return None;
        };
        match &self.preview_wait {
            Some((s, n, at)) if *s == side && *n == name => {
                (now.saturating_duration_since(*at) >= Self::PREVIEW_DELAY).then(|| {
                    self.preview_wait = None;
                    name
                })
            }
            _ => {
                self.preview_wait = Some((side, name, now));
                None
            }
        }
    }

    /// What the pane shows of its tab, taken out for another tab (#251).
    fn take_view(&mut self, side: Side) -> TabView {
        let filter = match side {
            Side::Local => &mut self.local_filter,
            Side::Remote => &mut self.remote_filter,
        };
        let filter = std::mem::take(filter);
        self.edit_path.remove(&side);
        self.typed.clear();
        TabView {
            path: std::mem::take(self.path_mut(side)),
            filter,
            selected: std::mem::take(self.selected_mut(side)),
            parent: self.parent_selected.remove(&side),
            anchor: self.anchor.remove(&side),
            cursor: self.cursor.remove(&side),
        }
    }

    fn put_view(&mut self, side: Side, v: TabView) {
        *self.path_mut(side) = v.path;
        match side {
            Side::Local => self.local_filter = v.filter,
            Side::Remote => self.remote_filter = v.filter,
        }
        *self.selected_mut(side) = v.selected;
        if v.parent {
            self.parent_selected.insert(side);
        }
        self.anchor.extend(v.anchor.map(|a| (side, a)));
        self.cursor.extend(v.cursor.map(|c| (side, c)));
        self.scroll_to = Some(side);
    }

    fn path_mut(&mut self, side: Side) -> &mut String {
        match side {
            Side::Local => &mut self.local_path,
            Side::Remote => &mut self.remote_path,
        }
    }
}

fn names_of(order: &[&str]) -> BTreeSet<String> {
    order
        .iter()
        .filter(|n| **n != PARENT)
        .map(|n| n.to_string())
        .collect()
}

/// The parts of a folder's path, each with the folder it stands for (#249).
pub fn crumbs(local: bool, path: &str) -> Vec<(String, String)> {
    if local {
        let mut v: Vec<(String, String)> = std::path::Path::new(path)
            .ancestors()
            .filter(|a| !a.as_os_str().is_empty())
            .map(|a| {
                let full = a.display().to_string();
                let name = a.file_name().map(|n| n.to_string_lossy().into_owned());
                (name.unwrap_or_else(|| full.clone()), full)
            })
            .collect();
        v.reverse();
        return v;
    }
    let mut v = Vec::new();
    let mut full = String::new();
    if path.starts_with('/') {
        v.push(("/".to_string(), "/".to_string()));
    }
    for part in path.split('/').filter(|p| !p.is_empty()) {
        full = format!("{full}/{part}");
        v.push((part.to_string(), full.clone()));
    }
    v
}

/// Name for a new favorite: the folder's own.
fn folder_name(local: bool, path: &str) -> String {
    crumbs(local, path)
        .pop()
        .map_or_else(|| path.to_string(), |(n, _)| n)
}

/// `old` lies below `new`: the folder of `new` on the way to it.
fn child_towards(local: bool, new: &str, old: &str) -> Option<String> {
    let (n, o) = (crumbs(local, new), crumbs(local, old));
    let inside = n.len() < o.len() && n.iter().zip(&o).all(|(a, b)| a.1 == b.1);
    inside.then(|| o[n.len()].0.clone())
}

/// The computer a pane shows, as its places are kept by.
pub fn place_key(s: &FileSession, side: Side) -> &str {
    if s.local_side(side) {
        LOCAL_ALIAS
    } else {
        &s.host.alias
    }
}

/// How the host was reached: mode, remote home, remembered (local, remote) folders.
pub type Connection = (Mode, String, Option<(String, String)>);

#[derive(Debug, Clone)]
pub enum FmMsg {
    /// "Open files…" of a host.
    Open(String),
    /// Reopen from a workspace (#99): these folders, these editor files.
    Restore {
        alias: String,
        folders: Option<(String, String)>,
        /// Tabs of the panes (#251); empty in older layouts.
        tabs: Vec<SavedTab>,
        edit: Vec<(Side, String)>,
    },
    /// Close without asking (the workspace was left: unsaved text goes).
    Discard(FmId),
    /// Leave the window with its running transfers in the background (#99):
    /// editor tabs, dialogs and waiting transfers are dropped.
    Background(FmId),
    /// Open a remote file (path relative to the login's home) of a host in the
    /// editor, connecting its file window first when needed (#85).
    OpenFile {
        alias: String,
        rel: String,
    },
    Connected {
        id: FmId,
        /// (mode, remote home, remembered (local, remote) folders).
        result: Result<Connection, String>,
        local_home: String,
    },
    Retry(FmId),
    Close(FmId),
    /// Go to a folder (absolute, or typed into the path bar).
    Navigate {
        id: FmId,
        side: Side,
        path: String,
    },
    /// Enter a folder of the list.
    Enter {
        id: FmId,
        side: Side,
        name: String,
    },
    Up {
        id: FmId,
        side: Side,
    },
    Home {
        id: FmId,
        side: Side,
    },
    Refresh {
        id: FmId,
        side: Side,
    },
    Listed {
        id: FmId,
        side: Side,
        result: Result<(String, Vec<Entry>), String>,
    },
    /// Back / Forward in a pane's own history (#249).
    Go {
        id: FmId,
        side: Side,
        back: bool,
    },
    OpenFavorite {
        id: FmId,
        side: Side,
        path: String,
    },
    AddFavorite {
        id: FmId,
        side: Side,
        path: String,
    },
    RemoveFavorite {
        id: FmId,
        side: Side,
        path: String,
    },
    /// Open the Edit favorites dialog (names, order, remove).
    EditFavorites {
        id: FmId,
        side: Side,
    },
    SaveFavorites(FmId),
    /// Favorites and visited folders of a computer, from `telepad.db`.
    PlacesLoaded {
        alias: String,
        places: Places,
    },
    /// A new tab in a pane (#251): of `path` (`None`: the folder shown),
    /// shown at once or behind the others.
    TabNew {
        id: FmId,
        side: Side,
        path: Option<String>,
        show: bool,
    },
    TabShow {
        id: FmId,
        side: Side,
        tab: u64,
    },
    TabClose {
        id: FmId,
        side: Side,
        tab: u64,
    },
    TabPin {
        id: FmId,
        side: Side,
        tab: u64,
    },
    /// One place left (`-1`) or right (`1`), among pinned or other tabs.
    TabMove {
        id: FmId,
        side: Side,
        tab: u64,
        by: i32,
    },
    /// Preview an item of a pane (#252); `quick`: in Quick Look.
    PreviewOpen {
        id: FmId,
        side: Side,
        name: String,
        quick: bool,
    },
    /// Load anyway: past the size limit.
    PreviewFull(FmId),
    /// Quick Look closed (Space, Esc).
    PreviewClose(FmId),
    Previewed {
        id: FmId,
        seq: u64,
        result: Result<Arc<Shown>, String>,
    },
    /// This computer only: open with its app, show in the file manager.
    PreviewOpenApp(FmId),
    PreviewReveal(FmId),
    /// Open the Search tab for a pane's folder (#253).
    /// Open a file as a read-only folder (#258).
    ArchiveOpen {
        id: FmId,
        side: Side,
        name: String,
    },
    ArchiveOpened {
        id: FmId,
        side: Side,
        path: String,
        then: Option<ExtractTo>,
        result: Result<(String, Arc<archive::Index>), String>,
    },
    ArchiveClose {
        id: FmId,
        side: Side,
    },
    /// The selection of the open archive, or the selected archive.
    ArchiveExtract {
        id: FmId,
        side: Side,
        to: ExtractTo,
    },
    /// The folder chosen for Extract to…
    ArchivePicked {
        id: FmId,
        side: Side,
        dest: Option<String>,
    },
    ArchivePlanned {
        id: FmId,
        result: Result<archive::Plan, String>,
    },
    /// The answer about existing files; `None`: cancel.
    ArchiveDecide {
        id: FmId,
        decision: Option<archive::Decision>,
    },
    ArchiveProgress {
        id: FmId,
        side: Side,
        done: u64,
    },
    ArchiveCancel {
        id: FmId,
    },
    ArchiveDone {
        id: FmId,
        result: Result<archive::Report, FileError>,
    },
    /// Compress the selection into an archive.
    CompressAsk {
        id: FmId,
        side: Side,
    },
    Compressed {
        id: FmId,
        side: Side,
        name: String,
        result: Result<archive::Report, String>,
    },
    /// Another view for the folder of a pane (#260), remembered.
    Look {
        id: FmId,
        side: Side,
        look: Look,
    },
    /// The default view for it and the folders below.
    LookReset {
        id: FmId,
        side: Side,
    },
    /// Thumbnails for the computer of a pane.
    ThumbsOn {
        id: FmId,
        side: Side,
        on: bool,
    },
    /// The pictures on screen without a thumbnail.
    ThumbsWant {
        id: FmId,
        side: Side,
        names: BTreeSet<String>,
    },
    /// One is made; `None`: it cannot be.
    Thumb {
        id: FmId,
        item: ThumbItem,
        image: Option<Arc<Thumb>>,
    },
    /// Calculate size of the selected folders (#259).
    CalcSizes {
        id: FmId,
        side: Side,
    },
    SizeDone {
        id: FmId,
        side: Side,
        dir: String,
        name: String,
        result: Result<usage::Node, String>,
        partial: bool,
    },
    /// The Disk use tab for a pane's folder; nothing runs until Scan.
    UsageShow {
        id: FmId,
        side: Side,
    },
    UsageRun(FmId),
    UsageCancel(FmId),
    UsageProgress {
        id: FmId,
        seq: u64,
        items: u64,
    },
    UsageDone {
        id: FmId,
        seq: u64,
        result: Result<usage::Scan, String>,
    },
    /// Into a folder of the one shown; `None`: up to the root's level
    /// `depth`.
    UsageInto {
        id: FmId,
        name: String,
    },
    UsageUp {
        id: FmId,
        depth: usize,
    },
    /// Show an item of the one shown in its pane, selected.
    UsageGo {
        id: FmId,
        name: String,
    },
    /// Checksums of the file in Properties.
    Checksum(FmId),
    Checksummed {
        id: FmId,
        path: String,
        result: Result<checksum::Sums, String>,
    },
    SearchShow {
        id: FmId,
        side: Side,
    },
    /// Search for the draft's text.
    SearchRun(FmId),
    SearchCancel(FmId),
    SearchFound {
        id: FmId,
        seq: u64,
        hits: Vec<Hit>,
    },
    SearchDone {
        id: FmId,
        seq: u64,
        result: Result<Stats, String>,
    },
    /// A result: show its folder with it selected, open it in the editor,
    /// copy it to the other pane's folder, put it on the shelf.
    SearchGo {
        id: FmId,
        index: usize,
    },
    SearchEdit {
        id: FmId,
        index: usize,
    },
    SearchCopy {
        id: FmId,
        index: usize,
    },
    SearchShelf {
        id: FmId,
        index: usize,
    },
    /// The selection onto the shelf (#251).
    ShelfAdd {
        id: FmId,
        side: Side,
    },
    ShelfRemove {
        id: FmId,
        index: usize,
    },
    ShelfClear(FmId),
    /// Copy everything on the shelf into the pane's folder.
    ShelfCopy {
        id: FmId,
        side: Side,
    },
    /// Room on the file system of a listed folder (#250).
    Space {
        id: FmId,
        side: Side,
        path: String,
        space: Option<Space>,
    },
    Sort {
        id: FmId,
        side: Side,
        col: SortCol,
    },
    /// Copy these names of `from` into the other pane's folder.
    Copy {
        id: FmId,
        from: Side,
        names: Vec<String>,
    },
    /// Ctrl+C / Ctrl+X: remember the selection.
    Clip {
        id: FmId,
        side: Side,
        cut: bool,
    },
    /// Ctrl+V into the pane's folder: look at the clipboard first.
    Paste {
        id: FmId,
        side: Side,
    },
    /// What the system clipboard holds: files of this computer, copied in the
    /// file manager or as their paths, and its text.
    Pasted {
        id: FmId,
        side: Side,
        files: Vec<String>,
        text: String,
    },
    /// Copies of the selection beside it.
    Duplicate {
        id: FmId,
        side: Side,
    },
    /// Move the selection to the folder of the other pane.
    MoveOver {
        id: FmId,
        side: Side,
    },
    /// Items of a pane into the folder `into` of a pane (`None`: the folder
    /// shown).
    Drop {
        id: FmId,
        from: Side,
        names: Vec<String>,
        to: Side,
        into: Option<String>,
        mv: bool,
    },
    /// Files dropped from the system's file manager.
    DropFiles {
        id: FmId,
        to: Side,
        into: Option<String>,
        paths: Vec<String>,
    },
    /// What a [`FmEffect::RunBetween`] did, just before [`FmMsg::Finished`].
    Relocated {
        id: FmId,
        transfer: u64,
        outcome: Outcome,
    },
    Planned {
        id: FmId,
        transfer: u64,
        result: Result<Vec<Item>, FileError>,
    },
    /// Stop asking: cancel the whole transfer.
    AskCancel(FmId),
    /// The overwrite question as a list (#256): one file, every file, go.
    AskRow {
        id: FmId,
        item: usize,
        decision: Decision,
    },
    AskAll {
        id: FmId,
        decision: Decision,
    },
    AskStart(FmId),
    /// Pause / go on with a transfer, or all of this window's.
    Pause {
        id: FmId,
        transfer: u64,
        on: bool,
    },
    PauseAll {
        id: FmId,
        on: bool,
    },
    /// Copy again what is missing; a part goes on.
    RetryTransfer {
        id: FmId,
        transfer: u64,
    },
    /// Move a waiting transfer up / down the queue.
    QueueMove {
        id: FmId,
        transfer: u64,
        up: bool,
    },
    /// Verify ended: files compared, the ones that differ.
    Verified {
        id: FmId,
        transfer: u64,
        checked: usize,
        /// (item, what is wrong with its copy).
        problems: Vec<(usize, String)>,
    },
    Progress {
        id: FmId,
        transfer: u64,
        event: Event,
    },
    Finished {
        id: FmId,
        transfer: u64,
        result: Result<(usize, usize, usize), FileError>,
    },
    Cancel {
        id: FmId,
        transfer: u64,
    },
    ClearFinished(FmId),
    RsyncChecked {
        id: FmId,
        result: Result<(), String>,
    },
    RsyncPreviewed {
        id: FmId,
        transfer: u64,
        result: Result<Vec<String>, FileError>,
    },
    /// Run an rsync transfer after its preview.
    RsyncRun {
        id: FmId,
        transfer: u64,
    },
    /// Open the dialog of an operation for the selection of `side`.
    Ask {
        id: FmId,
        side: Side,
        op: OpKind,
    },
    /// Do what the open dialog says (name / mode from the draft).
    Confirm(FmId),
    CloseDialog(FmId),
    Measured {
        id: FmId,
        side: Side,
        result: Result<Vec<Measure>, String>,
    },
    /// An operation finished: `Ok` with what it did (and the name to select).
    OpDone {
        id: FmId,
        side: Side,
        result: Result<(Report, Option<String>), String>,
    },
    /// Take the last operation back.
    Undo(FmId),
    /// Make the operation undone last again.
    Redo(FmId),
    Undone {
        id: FmId,
        result: Result<Report, String>,
    },
    /// Copy the full paths of the selection (or of the folder) to the clipboard.
    CopyPath {
        id: FmId,
        side: Side,
    },
    DismissErrors(FmId),
    HistoryLoaded {
        id: FmId,
        result: Result<Vec<telepad_domain::history::Entry>, String>,
    },
    /// Clear this host's history (asked first in the window).
    HistoryClear(FmId),
    /// Export the shown (filtered) history.
    HistoryExport(FmId),
    /// Open the local folder of a history line.
    HistoryOpenFolder {
        id: FmId,
        path: String,
    },
    /// The editor window (#64).
    Editor {
        id: FmId,
        msg: EdMsg,
    },
    /// This host's saved transfer settings (#131).
    OptionsLoaded {
        id: FmId,
        opts: Options,
    },
    /// Open the Transfer settings dialog with the current settings.
    OptionsOpen(FmId),
    /// Keep the dialog's settings (and save them for the host).
    OptionsSave(FmId),
    OptionsClose(FmId),
    /// Open the Synchronize dialog for the two folders shown.
    SyncOpen(FmId),
    /// Plan with the form's request (nothing changes yet).
    SyncPreview(FmId),
    SyncPlanned {
        id: FmId,
        result: Result<SyncPlan, String>,
    },
    /// Run the previewed plan.
    SyncRun(FmId),
    SyncClose(FmId),
    /// Compare one file of each pane in the editor, side by side.
    Diff(FmId),
}

#[derive(Debug, Clone)]
pub enum FmEffect {
    /// SFTP (else the `sh` fallback), home folder, remembered folders, local
    /// home → [`FmMsg::Connected`]; also checks rsync → [`FmMsg::RsyncChecked`].
    Connect {
        id: FmId,
        host: HostEntry,
    },
    /// List a folder for the editor's Open… dialog (#204) →
    /// [`EdMsg::Browsed`]; the panes stay where they are.
    Browse {
        id: FmId,
        side: Side,
        path: String,
    },
    /// → [`FmMsg::Listed`]
    List {
        id: FmId,
        side: Side,
        path: String,
    },
    /// Expand folders, find existing files → [`FmMsg::Planned`].
    Plan {
        id: FmId,
        transfer: u64,
        direction: Direction,
        sources: Vec<Source>,
        dest: String,
        opts: Options,
    },
    /// Copy over SFTP → [`FmMsg::Progress`]…, [`FmMsg::Finished`].
    Run {
        id: FmId,
        transfer: u64,
        direction: Direction,
        items: Vec<Item>,
        decisions: HashMap<usize, Decision>,
        opts: Options,
    },
    /// Plan a copy or move between two computers (#254) → [`FmMsg::Planned`].
    PlanBetween {
        id: FmId,
        transfer: u64,
        from: HostEntry,
        to: HostEntry,
        job: Job,
    },
    /// → [`FmMsg::Progress`]…, [`FmMsg::Relocated`], [`FmMsg::Finished`].
    RunBetween {
        id: FmId,
        transfer: u64,
        from: HostEntry,
        to: HostEntry,
        job: Job,
        items: Vec<Item>,
        decisions: HashMap<usize, Decision>,
    },
    /// Search → [`FmMsg::SearchFound`]…, [`FmMsg::SearchDone`]; a search
    /// still running in this window stops.
    /// Copy an archive here when it is on a host, read its index →
    /// [`FmMsg::ArchiveOpened`] (with [`FmMsg::ArchiveProgress`]).
    ArchiveOpen {
        id: FmId,
        side: Side,
        path: String,
        size: u64,
        then: Option<ExtractTo>,
    },
    /// Plan and look for existing files → [`FmMsg::ArchivePlanned`].
    ArchivePlan {
        id: FmId,
        job: ExtractJob,
    },
    /// → [`FmMsg::ArchiveDone`].
    ArchiveExtract {
        id: FmId,
        job: ExtractJob,
        plan: Arc<archive::Plan>,
        password: Option<Secret>,
        decision: archive::Decision,
    },
    /// → [`FmMsg::Compressed`], written through `.telepad-part`.
    Compress {
        id: FmId,
        side: Side,
        dir: String,
        names: Vec<String>,
        name: String,
        format: archive::Format,
    },
    ArchiveCancel(FmId),
    /// A folder of this computer → [`FmMsg::ArchivePicked`].
    PickFolder {
        id: FmId,
        side: Side,
    },
    /// Make these thumbnails, in this order; those asked for before and not
    /// started are forgotten → one [`FmMsg::Thumb`] each (#260).
    Thumbs {
        id: FmId,
        items: Vec<ThumbItem>,
    },
    /// Sizes of folders in `dir` → one [`FmMsg::SizeDone`] each.
    Sizes {
        id: FmId,
        side: Side,
        dir: String,
        names: Vec<String>,
    },
    /// Disk use below `root` → [`FmMsg::UsageProgress`]…, [`FmMsg::UsageDone`];
    /// a scan still running in this window stops.
    Usage {
        id: FmId,
        seq: u64,
        side: Side,
        root: String,
    },
    UsageCancel(FmId),
    /// → [`FmMsg::Checksummed`].
    Checksum {
        id: FmId,
        side: Side,
        path: String,
    },
    ChecksumCancel(FmId),
    Search {
        id: FmId,
        seq: u64,
        side: Side,
        root: String,
        text: String,
    },
    SearchCancel(FmId),
    /// Read for a preview → [`FmMsg::Previewed`]; an older one still
    /// running stops.
    Preview {
        id: FmId,
        seq: u64,
        side: Side,
        path: String,
        name: String,
        is_dir: bool,
        limit: u64,
    },
    /// Stop reading a preview.
    PreviewCancel(FmId),
    /// A local file with its app, or shown in the file manager.
    OpenFile(String),
    Reveal(String),
    /// → [`FmMsg::Pasted`]
    ReadClipboard {
        id: FmId,
        side: Side,
    },
    /// Fallback mode: `scp -O` each source → [`FmMsg::Finished`].
    Scp {
        id: FmId,
        transfer: u64,
        direction: Direction,
        sources: Vec<Source>,
        dest: String,
    },
    /// rsync (dry run → [`FmMsg::RsyncPreviewed`], else → [`FmMsg::Finished`]).
    Rsync {
        id: FmId,
        transfer: u64,
        direction: Direction,
        sources: Vec<String>,
        dest: String,
        dry_run: bool,
        opts: Options,
    },
    Cancel {
        id: FmId,
        transfer: u64,
    },
    /// Hold a running transfer between chunks, or let it go on (#256).
    Pause {
        id: FmId,
        transfer: u64,
        on: bool,
    },
    /// A system notification when Telepad is not in front (#256).
    Notify {
        title: String,
        body: String,
    },
    /// Close both connections.
    Close(FmId),
    /// Keep a computer's favorites and visited folders in `telepad.db`.
    SavePlaces {
        alias: String,
        places: Places,
    },
    SavePaths {
        alias: String,
        local: String,
        remote: String,
    },
    /// → [`FmMsg::OpDone`] (or [`FmMsg::Measured`] for a measure).
    Op {
        id: FmId,
        side: Side,
        op: FileOp,
    },
    CopyText(String),
    /// Write one history entry to `history.db` (#100).
    Log(telepad_domain::history::Entry),
    /// This host's history → [`FmMsg::HistoryLoaded`].
    LoadHistory {
        id: FmId,
        alias: String,
    },
    ClearHistory {
        alias: String,
    },
    /// Save entries as CSV (native save dialog).
    ExportHistory(Vec<telepad_domain::history::Entry>),
    /// Show a local folder in the system's file manager.
    OpenFolder(String),
    /// Read and decode a file for the editor → [`EdMsg::Loaded`].
    Load {
        id: FmId,
        tab: TabId,
        side: Side,
        path: String,
        load: Load,
        /// Read as this encoding (Reopen with Encoding, #203); `None` = detect.
        charset: Option<telepad_domain::files::text::Charset>,
    },
    /// Plan Synchronize of `left` (this computer) with `right` (#131) →
    /// [`FmMsg::SyncPlanned`].
    SyncPlan {
        id: FmId,
        left: String,
        right: String,
        req: SyncRequest,
        opts: Options,
    },
    /// Keep a host's transfer settings in `telepad.db`.
    SaveOptions {
        alias: String,
        opts: Options,
    },
    /// Write a file of the editor (only if it still has `expect`, when given)
    /// → [`EdMsg::Saved`].
    Save {
        id: FmId,
        tab: TabId,
        side: Side,
        path: String,
        bytes: Vec<u8>,
        expect: Option<Stamp>,
    },
}

pub(crate) fn list(
    fx: &mut Vec<FmEffect>,
    s: &mut FileSession,
    d: &mut FileDraft,
    side: Side,
    path: String,
) {
    let p = s.pane_mut(side);
    p.loading = true;
    p.error = None;
    p.nav = Nav::New;
    p.favorite = None;
    p.gone = None;
    *d.path_mut(side) = path.clone();
    let tab = s.shown_id(side);
    s.listing.entry(side).or_default().push_back(tab);
    fx.push(FmEffect::List {
        id: s.id,
        side,
        path,
    });
}

/// `local`: a path of this computer (see [`FileSession::local_side`]).
pub fn join(local: bool, dir: &str, name: &str) -> String {
    if local {
        local_join(dir, name)
    } else {
        sftp::join(dir, name)
    }
}

pub(crate) fn parent(local: bool, dir: &str) -> Option<String> {
    if local {
        local_parent(dir)
    } else {
        (dir != "/").then(|| sftp::parent(dir))
    }
}

/// Fallback mode copies whole sources with scp; the existing check is by
/// name in the target pane.
fn fallback_items(s: &FileSession, from: Side, names: &[String]) -> Vec<Item> {
    let (src, dst) = (s.pane(from), s.pane(other(from)));
    names
        .iter()
        .filter_map(|n| src.entries.iter().find(|e| &e.name == n))
        .map(|e| Item {
            src: join(s.local_side(from), &src.path, &e.name),
            dst: join(s.local_side(other(from)), &dst.path, &e.name),
            label: e.name.clone(),
            is_dir: e.is_dir(),
            size: e.size,
            mtime: e.mtime,
            perm: e.perm,
            exists: dst
                .entries
                .iter()
                .find(|x| x.name == e.name)
                .map(|x| (x.size, x.mtime)),
            ..Default::default()
        })
        .collect()
}

/// Last part of a folder path for titles (`…/www`); the full path is the transfer's `dest`.
pub fn short_dir(path: &str) -> String {
    let p = path.trim_end_matches(['/', '\\']);
    match p.rfind(['/', '\\']) {
        Some(i) if i + 1 < p.len() && p.len() > 24 => format!("…{}", &p[i..]),
        _ => path.to_string(),
    }
}

pub fn other(side: Side) -> Side {
    match side {
        Side::Local => Side::Remote,
        Side::Remote => Side::Local,
    }
}

/// Ask about the next existing file, or start the copy.
fn next_or_run(
    s: &mut FileSession,
    transfer: u64,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
) {
    let id = s.id;
    let mode = s.mode;
    let Some(t) = s.transfer_mut(transfer) else {
        return;
    };
    t.bytes_total = t
        .items
        .iter()
        .enumerate()
        .filter(|(i, it)| !it.is_dir && it.should_copy(t.decisions.get(i).copied()))
        .map(|(_, it)| it.size)
        .sum();
    // Large copies of one window one at a time (#256); small ones go ahead.
    let large = t.bytes_total >= LARGE;
    let busy = s
        .transfers
        .iter()
        .any(|o| o.id != transfer && o.state == TState::Running && o.bytes_total >= LARGE);
    let Some(t) = s.transfer_mut(transfer) else {
        return;
    };
    if large && busy {
        t.state = TState::Queued;
        return;
    }
    t.state = TState::Running;
    t.started = Some(now);
    t.paused = false;
    t.paused_at = None;
    t.done.clear();
    t.bad.clear();
    let between = t
        .between
        .clone()
        .map(|b| (b, t.items.clone(), t.decisions.clone()));
    if let Some((b, items, decisions)) = between {
        match (end(s, &b.from, host_entry), end(s, &b.to, host_entry)) {
            (Some(from), Some(to)) => fx.push(FmEffect::RunBetween {
                id,
                transfer,
                from,
                to,
                job: b.job,
                items,
                decisions,
            }),
            _ => {
                if let Some(t) = s.transfer_mut(transfer) {
                    t.state = TState::Failed("The host is no longer in the inventory".into());
                }
            }
        }
        return;
    }
    let Some(t) = s.transfer_mut(transfer) else {
        return;
    };
    match mode {
        Mode::Sftp | Mode::Local => fx.push(FmEffect::Run {
            id,
            transfer,
            direction: t.direction,
            items: t.items.clone(),
            decisions: t.decisions.clone(),
            opts: t.opts.clone(),
        }),
        Mode::Fallback => {
            let sources: Vec<Source> = t
                .items
                .iter()
                .enumerate()
                .filter(|(i, it)| it.should_copy(t.decisions.get(i).copied()))
                .map(|(_, it)| (it.src.clone(), it.is_dir))
                .collect();
            fx.push(FmEffect::Scp {
                id,
                transfer,
                direction: t.direction,
                sources,
                dest: t.dest.clone(),
            });
        }
    }
}

/// Why a transfer cannot be tried again; `None`: it can (#256).
pub fn retry_blocked(s: &FileSession, transfer: u64) -> Option<&'static str> {
    let t = s.transfer(transfer)?;
    if t.sources.is_empty() && t.between.is_none() {
        return Some("Synchronize again: it compares anew and copies what is missing");
    }
    let scp = s.mode == Mode::Fallback && t.between.is_none() && !t.rsync;
    scp.then_some("Needs SFTP on the host")
}

/// Why a transfer cannot be paused: scp and rsync run as one program.
pub fn pause_blocked(s: &FileSession, t: &Transfer) -> Option<&'static str> {
    if t.rsync {
        Some("rsync cannot be paused; cancel it and Retry goes on")
    } else if s.mode == Mode::Fallback && t.between.is_none() {
        Some("Needs SFTP on the host")
    } else {
        None
    }
}

/// Put the next transfer that waits for an answer in front of the user.
fn next_ask(s: &mut FileSession) {
    if s.ask.is_some() {
        return;
    }
    let Some(t) = s.transfers.iter_mut().find(|t| t.state == TState::Asking) else {
        return;
    };
    let conflicts: Vec<usize> = (t.items.iter().enumerate())
        .filter(|(n, i)| !i.is_dir && i.exists.is_some() && !t.decisions.contains_key(n))
        .map(|(n, _)| n)
        .collect();
    for &n in &conflicts {
        t.decisions.insert(n, Decision::Skip);
    }
    s.ask = Some(Ask {
        transfer: t.id,
        conflicts,
    });
}

/// The first waiting transfer starts when no large one runs (#256).
fn start_queued(
    s: &mut FileSession,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
) {
    let running = s
        .transfers
        .iter()
        .any(|t| t.state == TState::Running && t.bytes_total >= LARGE);
    if running {
        return;
    }
    // One that cannot start (its host is gone) does not hold up the rest.
    while let Some(id) = (s.transfers.iter())
        .find(|t| t.state == TState::Queued)
        .map(|t| t.id)
    {
        next_or_run(s, id, host_entry, fx, now);
        if s.transfer(id).is_some_and(|t| t.state == TState::Running) {
            break;
        }
    }
}

/// Items planned: ask about existing files first, if any.
fn planned(
    s: &mut FileSession,
    transfer: u64,
    items: Vec<Item>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
) {
    let Some(t) = s.transfer_mut(transfer) else {
        return;
    };
    let mut items = items;
    // Retry (#256): what arrived complete is left; a part goes on only when
    // its source is the same as in the attempt before.
    if let Some(prev) = t.previous.take() {
        let at: HashMap<&str, usize> = (prev.items.iter().enumerate())
            .filter(|(_, p)| !p.is_dir)
            .map(|(k, p)| (p.src.as_str(), k))
            .collect();
        for (n, it) in items.iter_mut().enumerate().filter(|(_, it)| !it.is_dir) {
            let Some(&k) = at.get(it.src.as_str()) else {
                continue;
            };
            let p = &prev.items[k];
            let same = p.size == it.size && p.mtime == it.mtime;
            let answer = prev.decisions.get(&k).copied();
            let again = if prev.bad.contains(&k) {
                // Verify found the copy wrong: again, never over another file.
                Some(match answer {
                    Some(Decision::KeepBoth) => Decision::KeepBoth,
                    _ => Decision::Overwrite,
                })
            } else if prev.done.contains(&k) && same {
                Some(Decision::Skip)
            } else {
                answer
            };
            // No answer yet and the file is there now: it is asked.
            if let Some(a) = again {
                t.decisions.insert(n, a);
            }
            it.resume = same && it.part.is_some();
        }
    }
    let mut conflicts: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(n, i)| !i.is_dir && i.exists.is_some() && !t.decisions.contains_key(n))
        .map(|(n, _)| n)
        .collect();
    // New and updated files only (#131): no question, newer sources win.
    if t.opts.newer_only {
        for n in conflicts.drain(..) {
            t.decisions.insert(n, Decision::NewerOnly);
        }
    }
    t.items = items;
    if conflicts.is_empty() {
        next_or_run(s, transfer, host_entry, fx, now);
    } else {
        t.state = TState::Asking;
        next_ask(s);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    sessions: &mut Vec<FileSession>,
    drafts: &mut BTreeMap<FmId, FileDraft>,
    next_id: &mut FmId,
    places: &mut BTreeMap<String, Places>,
    clip: &mut Option<Clip>,
    shelf: &mut Vec<ShelfItem>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    msg: FmMsg,
    now: Instant,
) -> Vec<FmEffect> {
    let mut fx = Vec::new();
    if let FmMsg::OpenFile { alias, rel } = msg {
        if let Some(pos) = sessions.iter().position(|s| s.host.alias == alias) {
            let s = &mut sessions[pos];
            if s.status == Status::Ready {
                let path = sftp::join(&s.remote_home, &rel);
                let d = drafts.entry(s.id).or_default();
                let close = crate::editor::update(
                    s,
                    d,
                    crate::editor::EdMsg::OpenPath {
                        side: Side::Remote,
                        path,
                    },
                    &mut fx,
                );
                debug_assert!(!close);
            } else {
                s.pending_edit = Some(rel);
            }
            return fx;
        }
        let Some(host) = host_entry(&alias) else {
            return fx;
        };
        *next_id += 1;
        let id = *next_id;
        sessions.push(FileSession {
            id,
            pending_edit: Some(rel),
            ..FileSession::new(host.clone())
        });
        drafts.insert(id, FileDraft::default());
        fx.push(FmEffect::LoadHistory {
            id,
            alias: host.alias.to_string(),
        });
        fx.push(FmEffect::Connect { id, host });
        return fx;
    }
    if let FmMsg::Restore {
        alias,
        folders,
        tabs,
        edit,
    } = msg
    {
        if let Some(s) = sessions.iter_mut().find(|s| s.host.alias == alias) {
            s.background = false;
            let id = s.id;
            if s.status == Status::Ready {
                let d = drafts.entry(id).or_default();
                for (side, path) in edit {
                    crate::editor::update(
                        s,
                        d,
                        crate::editor::EdMsg::OpenPath { side, path },
                        &mut fx,
                    );
                }
            } else {
                s.open_paths.extend(edit);
            }
            return fx;
        }
        let Some(host) = host_entry(&alias) else {
            return fx;
        };
        *next_id += 1;
        let id = *next_id;
        sessions.push(FileSession {
            id,
            start_paths: folders,
            saved_tabs: tabs,
            open_paths: edit,
            ..FileSession::new(host.clone())
        });
        drafts.insert(id, FileDraft::default());
        fx.push(FmEffect::LoadHistory {
            id,
            alias: host.alias.to_string(),
        });
        fx.push(FmEffect::Connect { id, host });
        return fx;
    }
    if let FmMsg::Open(alias) = msg {
        if let Some(s) = sessions.iter_mut().find(|s| s.host.alias == alias) {
            s.background = false;
            return fx;
        }
        let Some(host) = host_entry(&alias) else {
            return fx;
        };
        *next_id += 1;
        let id = *next_id;
        sessions.push(FileSession {
            id,
            ..FileSession::new(host.clone())
        });
        drafts.insert(id, FileDraft::default());
        fx.push(FmEffect::LoadHistory {
            id,
            alias: host.alias.to_string(),
        });
        fx.push(FmEffect::Connect { id, host });
        return fx;
    }
    if let FmMsg::PlacesLoaded { alias, places: p } = msg {
        places.insert(alias, p);
        return fx;
    }
    let id = msg_id(&msg);
    let Some(pos) = sessions.iter().position(|s| s.id == id) else {
        return fx;
    };
    if let FmMsg::Editor { msg, .. } = msg {
        if let EdMsg::Saved { tab, result } = &msg
            && let Some(t) = sessions[pos].editor.tab(*tab)
        {
            let (outcome, error) = match result {
                Ok(_) => (LogOutcome::Done, String::new()),
                Err(e) => (LogOutcome::Failed, format!("{e:?}")),
            };
            let e = file_entry(
                &sessions[pos],
                LogKind::FileOp,
                format!("Save {}", side_label(t.side, &t.path)),
                t.path.clone(),
                outcome,
                error,
            );
            log(&mut sessions[pos], &mut fx, e);
        }
        let d = drafts.entry(id).or_default();
        if crate::editor::update(&mut sessions[pos], d, msg, &mut fx) {
            close_session(sessions, drafts, pos, &mut fx);
        }
        return fx;
    }
    if let FmMsg::Discard(_) = msg {
        close_session(sessions, drafts, pos, &mut fx);
        return fx;
    }
    if let FmMsg::Background(_) = msg {
        let s = &mut sessions[pos];
        if s.running_transfers() == 0 {
            close_session(sessions, drafts, pos, &mut fx);
            return fx;
        }
        for t in s.transfers.iter_mut() {
            if matches!(t.state, TState::Asking | TState::Previewed(_)) {
                t.state = TState::Cancelled;
            }
        }
        s.ask = None;
        s.dialog = None;
        s.editor = Default::default();
        s.pending_edit = None;
        s.open_paths.clear();
        s.background = true;
        if let Some(d) = drafts.get_mut(&id) {
            d.editor = Default::default();
            d.name.clear();
        }
        return fx;
    }
    if let FmMsg::Close(_) = msg {
        // Unsaved editor tabs: ask first (the window stays open).
        let d = drafts.entry(id).or_default();
        let s = &mut sessions[pos];
        if has_unsaved(&s.editor, &d.editor) {
            s.editor.ask = Some(Unsaved::All { window: true });
            return fx;
        }
        close_session(sessions, drafts, pos, &mut fx);
        return fx;
    }
    let s = &mut sessions[pos];
    let d = drafts.entry(id).or_default();
    if let FmMsg::CompressAsk { side, .. } = msg {
        crate::archive::ask_compress(s, d, side);
        return fx;
    }
    let Some(msg) = crate::archive::route(s, d, msg, &mut fx) else {
        return fx;
    };
    // A copy or move between two computers ended: its ends.
    let mut moved: Option<(Between, LogEntry)> = None;
    // Every pane of this computer is listed again.
    let mut again: Option<String> = None;
    match msg {
        FmMsg::ArchiveOpen { .. }
        | FmMsg::ArchiveOpened { .. }
        | FmMsg::ArchiveClose { .. }
        | FmMsg::ArchiveExtract { .. }
        | FmMsg::ArchivePicked { .. }
        | FmMsg::ArchivePlanned { .. }
        | FmMsg::ArchiveDecide { .. }
        | FmMsg::ArchiveProgress { .. }
        | FmMsg::ArchiveCancel { .. }
        | FmMsg::ArchiveDone { .. }
        | FmMsg::CompressAsk { .. }
        | FmMsg::Compressed { .. } => {}
        FmMsg::Open(_)
        | FmMsg::Restore { .. }
        | FmMsg::Discard(_)
        | FmMsg::Background(_)
        | FmMsg::OpenFile { .. }
        | FmMsg::PlacesLoaded { .. }
        | FmMsg::Close(_)
        | FmMsg::Editor { .. } => {}
        FmMsg::Connected {
            result, local_home, ..
        } => match result {
            Ok((mode, home, remembered)) => {
                s.status = Status::Ready;
                s.mode = mode;
                s.error = None;
                s.remote_home = home.clone();
                s.local_home = local_home.clone();
                // The keys work from the start (#250).
                d.active.get_or_insert(Side::Local);
                let (l, r) = s
                    .start_paths
                    .take()
                    .filter(|(l, r)| !l.is_empty() && !r.is_empty())
                    .or(remembered)
                    .unwrap_or((local_home, home));
                list(&mut fx, s, d, Side::Local, l);
                list(&mut fx, s, d, Side::Remote, r);
                restore_tabs(s);
                for (side, path) in std::mem::take(&mut s.open_paths) {
                    crate::editor::update(
                        s,
                        d,
                        crate::editor::EdMsg::OpenPath { side, path },
                        &mut fx,
                    );
                }
                if let Some(rel) = s.pending_edit.take() {
                    let path = sftp::join(&s.remote_home, &rel);
                    crate::editor::update(
                        s,
                        d,
                        crate::editor::EdMsg::OpenPath {
                            side: Side::Remote,
                            path,
                        },
                        &mut fx,
                    );
                }
            }
            Err(e) => s.error = Some(e),
        },
        FmMsg::Retry(_) => {
            s.error = None;
            s.status = Status::Connecting;
            fx.push(FmEffect::Close(id));
            fx.push(FmEffect::Connect {
                id,
                host: s.host.clone(),
            });
        }
        FmMsg::Navigate { side, path, .. } => {
            let p = path.trim().to_string();
            if !p.is_empty() {
                d.clear_selection(side);
                list(&mut fx, s, d, side, p);
            }
        }
        FmMsg::Enter { side, name, .. } => {
            let p = join(s.local_side(side), &s.pane(side).path, &name);
            d.clear_selection(side);
            list(&mut fx, s, d, side, p);
        }
        FmMsg::Up { side, .. } => {
            if let Some(p) = parent(s.local_side(side), &s.pane(side).path) {
                d.clear_selection(side);
                list(&mut fx, s, d, side, p);
            }
        }
        FmMsg::Home { side, .. } => {
            let p = match side {
                Side::Local => s.local_home.clone(),
                Side::Remote => s.remote_home.clone(),
            };
            d.clear_selection(side);
            list(&mut fx, s, d, side, p);
        }
        FmMsg::Refresh { side, .. } => {
            let p = s.pane(side).path.clone();
            list(&mut fx, s, d, side, p);
        }
        FmMsg::Go { side, back, .. } => {
            let p = s.pane(side);
            let to = if back {
                p.back.last()
            } else {
                p.forward.last()
            };
            // One step at a time: the next only once this one is shown.
            if let Some(path) = to.filter(|_| !p.loading).cloned() {
                d.clear_selection(side);
                list(&mut fx, s, d, side, path);
                s.pane_mut(side).nav = if back { Nav::Back } else { Nav::Forward };
            }
        }
        FmMsg::OpenFavorite { side, path, .. } => {
            d.clear_selection(side);
            list(&mut fx, s, d, side, path.clone());
            s.pane_mut(side).favorite = Some(path);
        }
        FmMsg::AddFavorite { side, path, .. } => {
            let name = folder_name(s.local_side(side), &path);
            change_places(s, side, places, host_entry, &mut fx, |p| {
                p.add(&name, &path)
            });
        }
        FmMsg::RemoveFavorite { side, path, .. } => {
            change_places(s, side, places, host_entry, &mut fx, |p| p.remove(&path));
            let p = s.pane_mut(side);
            if p.gone.as_ref() == Some(&path) {
                p.gone = None;
                p.error = None;
            }
        }
        FmMsg::EditFavorites { side, .. } => {
            let rows = places.get(place_key(s, side)).map(|p| p.favorites.clone());
            d.fav_form = Some((side, rows.unwrap_or_default()));
        }
        FmMsg::SaveFavorites(_) => {
            if let Some((side, mut rows)) = d.fav_form.take() {
                let local = s.local_side(side);
                for f in &mut rows {
                    f.name = f.name.trim().to_string();
                    if f.name.is_empty() {
                        f.name = folder_name(local, &f.path);
                    }
                }
                change_places(s, side, places, host_entry, &mut fx, |p| {
                    let changed = p.favorites != rows;
                    p.favorites = rows;
                    changed
                });
            }
        }
        FmMsg::Listed { side, result, .. } => {
            let tab = s.listing.get_mut(&side).and_then(|q| q.pop_front());
            if tab.is_some_and(|t| t != s.shown_tab_id(side)) {
                listed_away(s, side, tab.unwrap_or(0), result);
                return fx;
            }
            let local = s.local_side(side);
            let p = s.pane_mut(side);
            p.loading = false;
            let nav = std::mem::take(&mut p.nav);
            let favorite = p.favorite.take();
            match result {
                Ok((path, entries)) => {
                    let from = (p.path != path).then(|| {
                        p.space = None;
                        p.path.clone()
                    });
                    p.went_to(nav, &path);
                    p.entries = entries;
                    p.rev += 1;
                    p.sizes.clear();
                    p.archive = None;
                    p.error = None;
                    *d.path_mut(side) = path.clone();
                    let names: BTreeSet<String> =
                        p.entries.iter().map(|e| e.name.clone()).collect();
                    d.selected_mut(side).retain(|n| names.contains(n));
                    if let Some((s2, n)) = d.select_after.take() {
                        if s2 == side && names.contains(&n) {
                            d.select_one(side, &n);
                        } else if s2 != side {
                            d.select_after = Some((s2, n));
                        }
                    }
                    if let Some(from) = from {
                        // Up or back: the cursor on the folder come from.
                        if let Some(n) = child_towards(local, &path, &from)
                            && names.contains(&n)
                            && d.selected(side).is_empty()
                        {
                            d.select_one(side, &n);
                        }
                        change_places(s, side, places, host_entry, &mut fx, |p| p.visit(&path));
                    }
                    let own = places.get(place_key(s, side));
                    let look = own.map(|p| p.views.look(&path)).unwrap_or_default();
                    s.pane_mut(side).look = look;
                }
                Err(e) if p.path.is_empty() => {
                    // A folder saved in the workspace is gone (#99): the home
                    // folder instead, with a note.
                    let home = match side {
                        Side::Local => s.local_home.clone(),
                        Side::Remote => s.remote_home.clone(),
                    };
                    let gone = d.path_mut(side).clone();
                    if !home.is_empty() && home != gone {
                        s.notice = Some(format!(
                            "{gone} cannot be opened ({e}); showing the home folder"
                        ));
                        list(&mut fx, s, d, side, home);
                    } else {
                        s.pane_mut(side).error = Some(e);
                    }
                }
                Err(e) => {
                    // Keep showing the folder that worked; the path bar goes back to it.
                    p.error = Some(e);
                    p.gone = favorite;
                    // Back does not try this one again.
                    match nav {
                        Nav::Back => drop(p.back.pop()),
                        Nav::Forward => drop(p.forward.pop()),
                        Nav::New => {}
                    }
                    *d.path_mut(side) = p.path.clone();
                }
            }
        }
        FmMsg::Space {
            side, path, space, ..
        } => {
            let p = s.pane_mut(side);
            if p.path == path {
                p.space = space;
            } else if let Some(t) = s.tabs.get_mut(&side) {
                let kept = t.iter_mut().filter_map(|t| t.kept.as_deref_mut());
                for (p, _) in kept.filter(|(p, _)| p.path == path) {
                    p.space = space;
                }
            }
        }
        FmMsg::Sort { side, col, .. } => {
            let mut look = s.pane(side).look.clone();
            look.descending = look.sort == col && !look.descending;
            look.sort = col;
            set_look(s, side, look, places, host_entry, &mut fx);
        }
        FmMsg::Look { side, look, .. } => {
            set_look(s, side, look, places, host_entry, &mut fx);
        }
        FmMsg::LookReset { side, .. } => {
            let path = s.pane(side).path.clone();
            s.pane_mut(side).look = Look::default();
            if !path.is_empty() {
                change_places(s, side, places, host_entry, &mut fx, |p| {
                    p.views.reset(&path)
                });
            }
        }
        FmMsg::ThumbsOn { side, on, .. } => {
            if !on {
                s.thumbs.asked.remove(&side);
            }
            change_places(s, side, places, host_entry, &mut fx, |p| {
                p.views.thumbs.replace(on) != Some(on)
            });
        }
        FmMsg::ThumbsWant { side, names, .. } => {
            if thumbs_blocked(s, side).is_some() || !thumbs_on(s, side, places) {
                return fx;
            }
            let local = s.local_side(side);
            let p = s.pane(side);
            let mut want = Vec::new();
            for e in p.entries.iter().filter(|e| names.contains(&e.name)) {
                let path = join(local, &p.path, &e.name);
                let ask = view::has_thumb(e)
                    && e.size <= view::thumb_limit(local)
                    && !s.thumbs.known(side, &path, e);
                if ask {
                    want.push(ThumbItem {
                        side,
                        path,
                        name: e.name.clone(),
                        stamp: (e.size, e.mtime),
                    });
                }
            }
            // What the other pane waits for stays wanted; what scrolled away
            // in this one does not.
            s.thumbs.asked.insert(side, want);
            let items = s.thumbs.asked.values().flatten().cloned().collect();
            fx.push(FmEffect::Thumbs { id, items });
        }
        FmMsg::Thumb { item, image, .. } => {
            if let Some(v) = s.thumbs.asked.get_mut(&item.side) {
                v.retain(|x| x.path != item.path);
            }
            s.thumbs.put(item, image);
        }
        FmMsg::Copy { from, names, .. } => {
            if names.is_empty() || s.status != Status::Ready {
                return fx;
            }
            let direction = match from {
                Side::Local => Direction::Upload,
                Side::Remote => Direction::Download,
            };
            let src_dir = s.pane(from).path.clone();
            let src_local = s.local_side(from);
            let dest = s.pane(other(from)).path.clone();
            // Excluded folders (#131) stay out, also when picked themselves.
            let names: Vec<String> = names
                .into_iter()
                .filter(|n| {
                    !s.pane(from)
                        .entries
                        .iter()
                        .any(|e| &e.name == n && e.is_dir() && s.opts.excluded(n))
                })
                .collect();
            let sources: Vec<Source> = names
                .iter()
                .filter_map(|n| s.pane(from).entries.iter().find(|e| &e.name == n))
                .map(|e| (join(src_local, &src_dir, &e.name), e.is_dir()))
                .collect();
            if sources.is_empty() {
                s.notice =
                    Some("Nothing to copy: the folders are excluded in Transfer settings".into());
                return fx;
            }
            s.next_transfer += 1;
            let tid = s.next_transfer;
            let rsync = d.use_rsync && matches!(s.rsync, Some(Ok(())));
            let what = if names.len() == 1 {
                names[0].clone()
            } else {
                format!("{} items", names.len())
            };
            s.transfers.push(Transfer {
                id: tid,
                direction,
                title: format!(
                    "{} {what} {} {}",
                    if direction == Direction::Upload {
                        "Upload"
                    } else {
                        "Download"
                    },
                    "→",
                    short_dir(&dest)
                ),
                sources: sources.clone(),
                dest: dest.clone(),
                rsync,
                state: TState::Planning,
                items: vec![],
                decisions: HashMap::new(),
                current: String::new(),
                done_items: 0,
                bytes_total: 0,
                bytes_done: 0,
                started: None,
                errors: vec![],
                opts: s.opts.clone(),
                between: None,
                paused: false,
                paused_at: None,
                previous: None,
                done: BTreeSet::new(),
                bad: BTreeSet::new(),
                verified: None,
            });
            if rsync {
                fx.push(FmEffect::Rsync {
                    id,
                    transfer: tid,
                    direction,
                    sources: sources.into_iter().map(|(p, _)| p).collect(),
                    dest,
                    dry_run: true,
                    opts: s.opts.clone(),
                });
            } else if s.mode == Mode::Fallback {
                let items = fallback_items(s, from, &names);
                planned(s, tid, items, host_entry, &mut fx, now);
            } else {
                fx.push(FmEffect::Plan {
                    id,
                    transfer: tid,
                    direction,
                    sources,
                    dest,
                    opts: s.opts.clone(),
                });
            }
        }
        FmMsg::TabNew {
            side, path, show, ..
        } => {
            let p = s.pane(side);
            let path = path.unwrap_or_else(|| p.path.clone());
            if s.status != Status::Ready || path.is_empty() {
                return fx;
            }
            let pane = Pane {
                path: path.clone(),
                look: p.look.clone(),
                ..Default::default()
            };
            let view = TabView {
                path,
                ..Default::default()
            };
            s.shown_id(side);
            let id = s.new_tab_id();
            let at = s.shown_tab(side) + 1;
            let tabs = s.tabs.entry(side).or_default();
            // After the pinned ones.
            let at = at.max(tabs.iter().filter(|t| t.pinned).count());
            tabs.insert(
                at,
                PaneTab {
                    id,
                    pinned: false,
                    kept: Some(Box::new((pane, view))),
                },
            );
            if at <= s.shown_tab(side) {
                *s.shown.entry(side).or_default() += 1;
            }
            if show {
                show_tab(s, d, side, at, &mut fx);
            }
        }
        FmMsg::TabShow { side, tab, .. } => {
            if let Some(i) = s.pane_tabs(side).iter().position(|t| t.id == tab) {
                show_tab(s, d, side, i, &mut fx);
            }
        }
        FmMsg::TabClose { side, tab, .. } => {
            let tabs = s.pane_tabs(side);
            let Some(i) = tabs.iter().position(|t| t.id == tab) else {
                return fx;
            };
            if tabs.len() < 2 || tabs[i].pinned {
                return fx;
            }
            if i == s.shown_tab(side) {
                let next = if i + 1 < tabs.len() { i + 1 } else { i - 1 };
                show_tab(s, d, side, next, &mut fx);
            }
            if let Some(t) = s.tabs.get_mut(&side) {
                t.remove(i);
            }
            let shown = s.shown.entry(side).or_default();
            if *shown > i {
                *shown -= 1;
            }
        }
        FmMsg::TabPin { side, tab, .. } => {
            reorder(s, side, |tabs| {
                let Some(i) = tabs.iter().position(|t| t.id == tab) else {
                    return;
                };
                let mut t = tabs.remove(i);
                t.pinned = !t.pinned;
                // Pinned first; it goes to the edge of its group.
                let pinned = tabs.iter().filter(|t| t.pinned).count();
                tabs.insert(pinned, t);
            });
        }
        FmMsg::TabMove { side, tab, by, .. } => {
            reorder(s, side, |tabs| {
                let Some(i) = tabs.iter().position(|t| t.id == tab) else {
                    return;
                };
                let j = i as i64 + i64::from(by);
                if j < 0 || j as usize >= tabs.len() {
                    return;
                }
                let j = j as usize;
                if tabs[j].pinned == tabs[i].pinned {
                    tabs.swap(i, j);
                }
            });
        }
        FmMsg::CalcSizes { side, .. } => {
            if s.status != Status::Ready {
                return fx;
            }
            let p = s.pane_mut(side);
            let names: Vec<String> = selected_entries_of(p, d.selected(side))
                .into_iter()
                .filter(|e| e.kind == Kind::Dir)
                .map(|e| e.name)
                .filter(|n| p.sizes.get(n) != Some(&FolderSize::Counting))
                .collect();
            if names.is_empty() {
                return fx;
            }
            for n in &names {
                p.sizes.insert(n.clone(), FolderSize::Counting);
                p.rev += 1;
            }
            fx.push(FmEffect::Sizes {
                id,
                side,
                dir: p.path.clone(),
                names,
            });
        }
        FmMsg::SizeDone {
            side,
            dir,
            name,
            result,
            partial,
            ..
        } => {
            let p = s.pane_mut(side);
            if p.path == dir && p.sizes.contains_key(&name) {
                let v = match result {
                    Ok(n) => FolderSize::Done {
                        bytes: n.bytes,
                        partial: partial || n.denied > 0,
                    },
                    Err(e) => FolderSize::Failed(e),
                };
                p.sizes.insert(name, v);
                p.rev += 1;
            }
        }
        FmMsg::UsageShow { side, .. } => {
            d.show_usage = true;
            d.show_search = false;
            d.show_history = false;
            d.show_shelf = false;
            let root = s.pane(side).path.clone();
            let running = s.usage.as_ref().is_some_and(|v| v.running);
            let same = s
                .usage
                .as_ref()
                .is_some_and(|v| v.side == side && v.root == root);
            if !running && !same && !root.is_empty() {
                s.usage = Some(UsageView {
                    side,
                    root,
                    ..Default::default()
                });
            }
        }
        FmMsg::UsageRun(_) => {
            if s.status != Status::Ready {
                return fx;
            }
            let Some(v) = s.usage.as_mut() else {
                return fx;
            };
            if v.running {
                return fx;
            }
            s.next_usage += 1;
            v.seq = s.next_usage;
            v.running = true;
            v.items = 0;
            v.scan = None;
            v.error = None;
            v.at.clear();
            fx.push(FmEffect::Usage {
                id,
                seq: v.seq,
                side: v.side,
                root: v.root.clone(),
            });
        }
        FmMsg::UsageCancel(_) => {
            if s.usage.as_ref().is_some_and(|v| v.running) {
                fx.push(FmEffect::UsageCancel(id));
            }
        }
        FmMsg::UsageProgress { seq, items, .. } => {
            if let Some(v) = s.usage.as_mut().filter(|v| v.seq == seq && v.running) {
                v.items = items;
            }
        }
        FmMsg::UsageDone { seq, result, .. } => {
            if let Some(v) = s.usage.as_mut().filter(|v| v.seq == seq) {
                v.running = false;
                match result {
                    Ok(sc) => {
                        v.items = sc.root.files + sc.root.dirs;
                        v.scan = Some(sc);
                    }
                    Err(e) => v.error = Some(e),
                }
            }
        }
        FmMsg::UsageInto { name, .. } => {
            if let Some(v) = s.usage.as_mut() {
                let mut at = v.at.clone();
                at.push(name);
                if v.scan.as_ref().and_then(|sc| sc.root.at(&at)).is_some() {
                    v.at = at;
                }
            }
        }
        FmMsg::UsageUp { depth, .. } => {
            if let Some(v) = s.usage.as_mut() {
                v.at.truncate(depth);
            }
        }
        FmMsg::UsageGo { name, .. } => {
            let Some(v) = s.usage.as_ref() else {
                return fx;
            };
            let side = v.side;
            let local = s.local_side(side);
            let mut dir = v.root.clone();
            for n in &v.at {
                dir = join(local, &dir, n);
            }
            let is_rest = v
                .shown()
                .and_then(|n| n.children.iter().find(|c| c.name == name))
                .is_none_or(|c| c.rest);
            if !is_rest {
                d.clear_selection(side);
                d.select_after = Some((side, name));
            }
            d.active = Some(side);
            list(&mut fx, s, d, side, dir);
        }
        FmMsg::Checksum(_) => {
            let Some(dl) = s.dialog.as_mut() else {
                return fx;
            };
            let side = dl.side;
            if let DialogKind::Properties {
                item,
                path,
                sums,
                summing,
                ..
            } = &mut dl.kind
                && item.kind == Kind::File
                && !*summing
            {
                *summing = true;
                *sums = None;
                fx.push(FmEffect::Checksum {
                    id,
                    side,
                    path: path.clone(),
                });
            }
        }
        FmMsg::Checksummed {
            path: done, result, ..
        } => {
            if let Some(dl) = s.dialog.as_mut()
                && let DialogKind::Properties {
                    path,
                    sums,
                    summing,
                    ..
                } = &mut dl.kind
                && *path == done
            {
                *summing = false;
                *sums = Some(result);
            }
        }
        FmMsg::SearchShow { side, .. } => {
            d.show_search = true;
            d.show_usage = false;
            d.search_focus = true;
            d.show_history = false;
            d.show_shelf = false;
            let root = s.pane(side).path.clone();
            let running = s.search.as_ref().is_some_and(|v| v.running);
            if !running && !root.is_empty() {
                let old = s.search.take().unwrap_or_default();
                // The same folder: the results stay.
                s.search = Some(if old.side == side && old.root == root {
                    old
                } else {
                    SearchView {
                        side,
                        root,
                        ..Default::default()
                    }
                });
            }
        }
        FmMsg::SearchRun(_) => {
            let text = d.search_text.trim().to_string();
            d.search_wait = None;
            let Some(v) = s.search.as_mut() else {
                return fx;
            };
            if text.is_empty() {
                return fx;
            }
            if let Err(e) = search::Query::parse(&text, 0) {
                v.error = Some(e);
                return fx;
            }
            if v.running {
                fx.push(FmEffect::SearchCancel(id));
            }
            s.next_search += 1;
            let v = s.search.as_mut().map(|v| {
                v.seq = s.next_search;
                v.text = text.clone();
                v.running = true;
                v.hits.clear();
                v.stats = None;
                v.error = None;
                v.clone()
            });
            if let Some(v) = v {
                fx.push(FmEffect::Search {
                    id,
                    seq: v.seq,
                    side: v.side,
                    root: v.root,
                    text,
                });
            }
        }
        FmMsg::SearchCancel(_) => {
            if s.search.as_ref().is_some_and(|v| v.running) {
                fx.push(FmEffect::SearchCancel(id));
            }
        }
        FmMsg::SearchFound { seq, hits, .. } => {
            if let Some(v) = s.search.as_mut().filter(|v| v.seq == seq) {
                let room = search::MAX_HITS.saturating_sub(v.hits.len());
                v.hits.extend(hits.into_iter().take(room));
            }
        }
        FmMsg::SearchDone { seq, result, .. } => {
            if let Some(v) = s.search.as_mut().filter(|v| v.seq == seq) {
                v.running = false;
                match result {
                    Ok(st) => v.stats = Some(st),
                    Err(e) => v.error = Some(e),
                }
            }
        }
        FmMsg::SearchGo { index, .. } => {
            let Some((side, hit)) = search_hit(s, index) else {
                return fx;
            };
            let local = s.local_side(side);
            if let Some(dir) = parent(local, &hit.path) {
                d.clear_selection(side);
                d.select_after = Some((side, hit.name.clone()));
                d.active = Some(side);
                list(&mut fx, s, d, side, dir);
            }
        }
        FmMsg::SearchEdit { index, .. } => {
            if let Some((side, hit)) = search_hit(s, index).filter(|(_, h)| !h.is_dir) {
                let path = hit.path;
                crate::editor::update(s, d, EdMsg::OpenPath { side, path }, &mut fx);
            }
        }
        FmMsg::SearchCopy { index, .. } => {
            if let Some((side, hit)) = search_hit(s, index) {
                let r = Relocate {
                    from: place_key(s, side).to_string(),
                    sources: vec![(hit.path, hit.is_dir)],
                    to: other(side),
                    dest: s.pane(other(side)).path.clone(),
                    mv: false,
                };
                relocate(s, d, r, false, host_entry, &mut fx);
            }
        }
        FmMsg::SearchShelf { index, .. } => {
            if let Some((side, hit)) = search_hit(s, index) {
                let alias = place_key(s, side).to_string();
                if !shelf.iter().any(|x| x.alias == alias && x.path == hit.path) {
                    shelf.push(ShelfItem {
                        alias,
                        path: hit.path,
                        name: hit.name,
                        is_dir: hit.is_dir,
                    });
                }
            }
        }
        FmMsg::PreviewOpen {
            side, name, quick, ..
        } => {
            if s.status != Status::Ready || name == PARENT {
                return fx;
            }
            let path = join(s.local_side(side), &s.pane(side).path, &name);
            if let Some(p) = s.preview.as_mut()
                && p.side == side
                && p.name == name
                && p.path == path
            {
                p.quick |= quick;
                return fx;
            }
            let Some(e) = s
                .pane(side)
                .entries
                .iter()
                .find(|e| e.name == name)
                .cloned()
            else {
                return fx;
            };
            s.next_preview += 1;
            let mut p = Preview {
                seq: s.next_preview,
                side,
                path,
                name,
                is_dir: e.is_dir(),
                size: e.size,
                mtime: e.mtime,
                quick,
                full: false,
                state: PvState::Loading,
            };
            let kind = preview::kind_of(&p.name);
            if side == Side::Remote && s.mode == Mode::Fallback {
                p.state = PvState::Failed("Needs SFTP on the host".into());
            } else if let (false, preview::Kind::Other(why)) = (p.is_dir, kind) {
                p.state = PvState::NoPreview(why.into());
            } else if let Some(why) = preview::too_big(kind, p.size).filter(|_| !p.is_dir) {
                p.state = PvState::TooBig(why);
            } else {
                fx.push(preview_read(s.id, &p));
            }
            s.preview = Some(p);
        }
        FmMsg::PreviewFull(_) => {
            if let Some(p) = s.preview.as_mut().filter(|p| !p.full && !p.is_dir) {
                let part = matches!(&p.state, PvState::Ready(sh) if matches!(**sh, Shown::Text { part: true, .. } | Shown::Markdown { part: true, .. }));
                if part || matches!(p.state, PvState::TooBig(_)) {
                    p.full = true;
                    p.state = PvState::Loading;
                    fx.push(preview_read(id, p));
                }
            }
        }
        FmMsg::PreviewClose(_) => {
            if s.preview.as_ref().is_some_and(|p| p.quick) {
                s.preview = None;
                fx.push(FmEffect::PreviewCancel(id));
            }
        }
        FmMsg::Previewed { seq, result, .. } => {
            if let Some(p) = s.preview.as_mut().filter(|p| p.seq == seq) {
                p.state = match result {
                    Ok(v) => PvState::Ready(v),
                    Err(e) => PvState::Failed(e),
                };
            }
        }
        FmMsg::PreviewOpenApp(_) | FmMsg::PreviewReveal(_) => {
            let open = matches!(msg, FmMsg::PreviewOpenApp(_));
            if let Some(p) = s.preview.as_ref().filter(|p| s.local_side(p.side)) {
                fx.push(if open {
                    FmEffect::OpenFile(p.path.clone())
                } else {
                    FmEffect::Reveal(p.path.clone())
                });
            }
        }
        FmMsg::ShelfAdd { side, .. } => {
            let alias = place_key(s, side).to_string();
            let local = s.local_side(side);
            for (path, is_dir) in sources_of(s, side, d.selected(side)) {
                if !shelf.iter().any(|x| x.alias == alias && x.path == path) {
                    shelf.push(ShelfItem {
                        alias: alias.clone(),
                        name: folder_name(local, &path),
                        path,
                        is_dir,
                    });
                }
            }
        }
        FmMsg::ShelfRemove { index, .. } => {
            if index < shelf.len() {
                shelf.remove(index);
            }
        }
        FmMsg::ShelfClear(_) => shelf.clear(),
        FmMsg::ShelfCopy { side, .. } => {
            // One copy per computer the items are on, in shelf order.
            let mut from: Vec<String> = Vec::new();
            for x in shelf.iter() {
                if !from.contains(&x.alias) {
                    from.push(x.alias.clone());
                }
            }
            for alias in from {
                let sources = shelf
                    .iter()
                    .filter(|x| x.alias == alias)
                    .map(|x| (x.path.clone(), x.is_dir))
                    .collect();
                let r = Relocate {
                    from: alias,
                    sources,
                    to: side,
                    dest: s.pane(side).path.clone(),
                    mv: false,
                };
                relocate(s, d, r, false, host_entry, &mut fx);
            }
        }
        FmMsg::Clip { side, cut, .. } => {
            let sources = sources_of(s, side, d.selected(side));
            if sources.is_empty() {
                return fx;
            }
            let paths: Vec<&str> = sources.iter().map(|(p, _)| p.as_str()).collect();
            let text = paths.join("\n");
            fx.push(FmEffect::CopyText(text.clone()));
            *clip = Some(Clip {
                alias: place_key(s, side).to_string(),
                sources,
                cut,
                text,
            });
        }
        FmMsg::Paste { side, .. } => {
            if s.status == Status::Ready {
                fx.push(FmEffect::ReadClipboard { id, side });
            }
        }
        FmMsg::Pasted {
            side, files, text, ..
        } => {
            let dest = s.pane(side).path.clone();
            let ours = clip
                .as_ref()
                .filter(|c| files.is_empty() && lines(&c.text).eq(lines(&text)));
            let r = if let Some(c) = ours {
                Relocate {
                    from: c.alias.clone(),
                    sources: c.sources.clone(),
                    to: side,
                    dest,
                    mv: c.cut,
                }
            } else if !files.is_empty() {
                Relocate {
                    from: LOCAL_ALIAS.to_string(),
                    sources: files.into_iter().map(|p| (p, false)).collect(),
                    to: side,
                    dest,
                    mv: false,
                }
            } else {
                s.notice = Some("Nothing to paste: no copied files on the clipboard".into());
                return fx;
            };
            // Cut items are moved once.
            if r.mv {
                *clip = None;
            }
            relocate(s, d, r, false, host_entry, &mut fx);
        }
        FmMsg::Duplicate { side, .. } => {
            let r = Relocate {
                from: place_key(s, side).to_string(),
                sources: sources_of(s, side, d.selected(side)),
                to: side,
                dest: s.pane(side).path.clone(),
                mv: false,
            };
            relocate(s, d, r, false, host_entry, &mut fx);
        }
        FmMsg::MoveOver { side, .. } => {
            let r = Relocate {
                from: place_key(s, side).to_string(),
                sources: sources_of(s, side, d.selected(side)),
                to: other(side),
                dest: s.pane(other(side)).path.clone(),
                mv: true,
            };
            relocate(s, d, r, false, host_entry, &mut fx);
        }
        FmMsg::Drop {
            from,
            names,
            to,
            into,
            mv,
            ..
        } => {
            let Some(dest) = folder_in(s, to, into) else {
                return fx;
            };
            let r = Relocate {
                from: place_key(s, from).to_string(),
                sources: sources_of(s, from, &names.into_iter().collect()),
                to,
                dest,
                mv,
            };
            relocate(s, d, r, false, host_entry, &mut fx);
        }
        FmMsg::DropFiles {
            to, into, paths, ..
        } => {
            let Some(dest) = folder_in(s, to, into) else {
                return fx;
            };
            let r = Relocate {
                from: LOCAL_ALIAS.to_string(),
                sources: paths.into_iter().map(|p| (p, false)).collect(),
                to,
                dest,
                mv: false,
            };
            relocate(s, d, r, false, host_entry, &mut fx);
        }
        FmMsg::Relocated {
            transfer, outcome, ..
        } => {
            let side = s.transfer(transfer).map(|t| match t.direction {
                Direction::Upload => Side::Remote,
                Direction::Download => Side::Local,
            });
            // A move inside one file system can be taken back.
            if let Some(side) = side.filter(|_| !outcome.renamed.is_empty()) {
                let label = match &outcome.renamed[..] {
                    [c] => format!("Move {}", folder_name(s.local_side(side), c.path())),
                    v => format!("Move {} items", v.len()),
                };
                remember(s, side, label, outcome.renamed);
            }
            if let Some(t) = s.transfer_mut(transfer) {
                let why = "the folder stays: not everything in it was moved";
                t.errors
                    .extend(outcome.kept.iter().map(|p| format!("{p}: {why}")));
            }
        }
        FmMsg::Planned {
            transfer, result, ..
        } => match result {
            Ok(items) => planned(s, transfer, items, host_entry, &mut fx, now),
            Err(e) => {
                if let Some(t) = s.transfer_mut(transfer) {
                    t.state = match e {
                        FileError::Cancelled => TState::Cancelled,
                        e => TState::Failed(e.to_string()),
                    };
                }
            }
        },
        FmMsg::AskRow { item, decision, .. } => {
            if let Some(a) = &s.ask
                && a.conflicts.contains(&item)
                && let Some(t) = s.transfer_mut(a.transfer)
            {
                t.decisions.insert(item, decision);
            }
        }
        FmMsg::AskAll { decision, .. } => {
            if let Some(a) = s.ask.clone()
                && let Some(t) = s.transfer_mut(a.transfer)
            {
                for i in a.conflicts {
                    t.decisions.insert(i, decision);
                }
            }
        }
        FmMsg::AskStart(_) => {
            if let Some(a) = s.ask.clone() {
                s.ask = None;
                next_or_run(s, a.transfer, host_entry, &mut fx, now);
                next_ask(s);
            }
        }
        FmMsg::Pause { transfer, on, .. } => {
            let why = s.transfer(transfer).and_then(|t| pause_blocked(s, t));
            if let Some(why) = why {
                s.notice = Some(why.into());
            } else if let Some(t) = s.transfer_mut(transfer)
                && t.set_paused(on, now)
            {
                fx.push(FmEffect::Pause { id, transfer, on });
            }
        }
        FmMsg::PauseAll { on, .. } => {
            let can: Vec<u64> = (s.transfers.iter())
                .filter(|t| pause_blocked(s, t).is_none())
                .map(|t| t.id)
                .collect();
            for t in s.transfers.iter_mut().filter(|t| can.contains(&t.id)) {
                if t.set_paused(on, now) {
                    fx.push(FmEffect::Pause {
                        id,
                        transfer: t.id,
                        on,
                    });
                }
            }
        }
        FmMsg::RetryTransfer { transfer, .. } => {
            if let Some(why) = retry_blocked(s, transfer) {
                s.notice = Some(why.into());
                return fx;
            }
            let Some(t) = s.transfer_mut(transfer).filter(|t| t.can_retry()) else {
                return fx;
            };
            t.state = TState::Planning;
            t.errors.clear();
            t.done_items = 0;
            t.bytes_done = 0;
            t.bytes_total = 0;
            t.current.clear();
            t.started = None;
            t.verified = None;
            if t.rsync {
                // rsync itself copies only what is missing.
                fx.push(FmEffect::Rsync {
                    id,
                    transfer,
                    direction: t.direction,
                    sources: t.sources.iter().map(|(p, _)| p.clone()).collect(),
                    dest: t.dest.clone(),
                    dry_run: true,
                    opts: t.opts.clone(),
                });
                return fx;
            }
            let before = Attempt {
                items: std::mem::take(&mut t.items),
                decisions: std::mem::take(&mut t.decisions),
                done: std::mem::take(&mut t.done),
                bad: std::mem::take(&mut t.bad),
            };
            // A Retry stopped while it was still listing keeps the attempt
            // before it.
            if !before.items.is_empty() {
                if let Some(b) = t.between.as_mut().filter(|b| b.job.mv) {
                    // What moved is no longer at the source.
                    b.job.sources.retain(|(src, _)| !before.moved(src));
                }
                t.previous = Some(before);
            }
            let between = t.between.clone();
            let (direction, sources, dest, opts) = (
                t.direction,
                t.sources.clone(),
                t.dest.clone(),
                t.opts.clone(),
            );
            match between {
                Some(b) => match (end(s, &b.from, host_entry), end(s, &b.to, host_entry)) {
                    (Some(from), Some(to)) => fx.push(FmEffect::PlanBetween {
                        id,
                        transfer,
                        from,
                        to,
                        job: b.job,
                    }),
                    _ => {
                        if let Some(t) = s.transfer_mut(transfer) {
                            t.state =
                                TState::Failed("The host is no longer in the inventory".into());
                        }
                    }
                },
                None => fx.push(FmEffect::Plan {
                    id,
                    transfer,
                    direction,
                    sources,
                    dest,
                    opts,
                }),
            }
        }
        FmMsg::QueueMove { transfer, up, .. } => {
            let queued: Vec<usize> = (0..s.transfers.len())
                .filter(|&i| s.transfers[i].state == TState::Queued)
                .collect();
            if let Some(k) = queued.iter().position(|&i| s.transfers[i].id == transfer) {
                let other = if up { k.checked_sub(1) } else { Some(k + 1) };
                if let Some(&j) = other.and_then(|o| queued.get(o)) {
                    s.transfers.swap(queued[k], j);
                }
            }
        }
        FmMsg::Verified {
            transfer,
            checked,
            problems,
            ..
        } => {
            if let Some(t) = s.transfer_mut(transfer) {
                t.verified = Some(checked);
                for (i, why) in problems {
                    t.bad.insert(i);
                    t.errors.push(why);
                }
            }
        }
        FmMsg::AskCancel(_) => {
            if let Some(a) = s.ask.take()
                && let Some(t) = s.transfer_mut(a.transfer)
            {
                t.state = TState::Cancelled;
            }
            next_ask(s);
        }
        FmMsg::Progress {
            transfer, event, ..
        } => {
            if let Some(t) = s.transfer_mut(transfer) {
                match event {
                    Event::Start(i) => {
                        if let Some(it) = t.items.get(i) {
                            t.current = it.label.clone();
                        }
                    }
                    Event::Bytes(n) => t.bytes_done += n,
                    Event::Wrote(..) => {}
                    Event::Done(i, r) => {
                        t.done_items += 1;
                        if r == Ok(true) {
                            t.done.insert(i);
                        }
                        if let Err(e) = r
                            && !e.is_cancelled()
                        {
                            let label = t
                                .items
                                .get(i)
                                .map(|it| it.label.clone())
                                .unwrap_or_default();
                            t.errors.push(format!("{label}: {e}"));
                        }
                    }
                }
            }
        }
        FmMsg::Finished {
            transfer, result, ..
        } => {
            let mut refresh = None;
            let mut entry = None;
            let mode = s.mode;
            if let Some(t) = s.transfer_mut(transfer) {
                t.current.clear();
                t.paused = false;
                let now = t.paused_at.take().unwrap_or(now);
                let bad = t.bad.len();
                t.state = match result {
                    Ok((copied, skipped, failed)) => TState::Done {
                        copied: copied.saturating_sub(bad),
                        skipped,
                        failed: failed + bad,
                    },
                    Err(FileError::Cancelled) => TState::Cancelled,
                    Err(e) => TState::Failed(e.to_string()),
                };
                // Telepad may be behind other windows: a notification.
                if t.started
                    .is_some_and(|at| now.duration_since(at).as_secs() >= 10)
                {
                    let how = match &t.state {
                        TState::Done { failed: 0, .. } => "done".to_string(),
                        TState::Done { failed, .. } => format!("done, {failed} failed"),
                        TState::Cancelled => "cancelled".into(),
                        _ => "failed".into(),
                    };
                    fx.push(FmEffect::Notify {
                        title: format!("Telepad: copy {how}"),
                        body: t.title.clone(),
                    });
                }
                if t.between.is_none() {
                    refresh = Some(match t.direction {
                        Direction::Upload => Side::Remote,
                        Direction::Download => Side::Local,
                    });
                }
                entry = Some(transfer_entry(t, mode, now));
            }
            if let Some(e) = entry {
                let e = LogEntry {
                    host: s.host.alias.to_string(),
                    ..e
                };
                moved = s
                    .transfer(transfer)
                    .and_then(|t| t.between.clone())
                    .map(|b| (b, e.clone()));
                log(s, &mut fx, e);
            }
            if let Some(side) = refresh {
                let p = s.pane(side).path.clone();
                list(&mut fx, s, d, side, p);
            }
            start_queued(s, host_entry, &mut fx, now);
        }
        FmMsg::Cancel { transfer, .. } => {
            if let Some(t) = s.transfer_mut(transfer) {
                match t.state {
                    TState::Queued => t.state = TState::Cancelled,
                    TState::Asking | TState::Previewed(_) => {
                        t.state = TState::Cancelled;
                        if s.ask.as_ref().is_some_and(|a| a.transfer == transfer) {
                            s.ask = None;
                            next_ask(s);
                        }
                    }
                    TState::Planning | TState::Running => {
                        fx.push(FmEffect::Cancel { id, transfer })
                    }
                    _ => {}
                }
            }
        }
        FmMsg::ClearFinished(_) => s.transfers.retain(|t| !t.state.finished()),
        FmMsg::RsyncChecked { result, .. } => s.rsync = Some(result),
        FmMsg::RsyncPreviewed {
            transfer, result, ..
        } => {
            if let Some(t) = s.transfer_mut(transfer) {
                t.state = match result {
                    Ok(list) => TState::Previewed(list),
                    Err(FileError::Cancelled) => TState::Cancelled,
                    Err(e) => TState::Failed(e.to_string()),
                };
            }
        }
        FmMsg::Ask { side, op, .. } => ask(s, d, side, op, &mut fx),
        FmMsg::Confirm(_) => match s.dialog.take() {
            Some(Dialog {
                kind: DialogKind::MoveFolders(r),
                ..
            }) => relocate(s, d, r, true, host_entry, &mut fx),
            Some(
                dl @ Dialog {
                    kind:
                        DialogKind::Compress { .. }
                        | DialogKind::ArchivePassword { .. }
                        | DialogKind::ArchiveExisting { .. },
                    ..
                },
            ) => {
                s.dialog = Some(dl);
                crate::archive::confirm(s, d, &mut fx);
            }
            other => {
                s.dialog = other;
                confirm(s, d, &mut fx);
            }
        },
        FmMsg::CloseDialog(_) => match s.dialog.take().map(|dl| dl.kind) {
            Some(DialogKind::Properties { summing: true, .. }) => {
                fx.push(FmEffect::ChecksumCancel(id));
            }
            // An extraction waiting for an answer ends here.
            Some(DialogKind::ArchivePassword { .. } | DialogKind::ArchiveExisting { .. }) => {
                s.extraction = None;
                d.archive_password = Secret::default();
            }
            _ => {}
        },
        FmMsg::Measured { side, result, .. } => {
            if let Some(dl) = s.dialog.as_mut()
                && dl.side == side
            {
                match &mut dl.kind {
                    DialogKind::Delete { measure, .. } => *measure = Some(result),
                    DialogKind::Properties { measure, .. } => {
                        *measure = Some(result.and_then(|v| {
                            v.into_iter()
                                .next()
                                .ok_or_else(|| "nothing measured".to_string())
                        }))
                    }
                    _ => {}
                }
            }
        }
        FmMsg::Undo(_) | FmMsg::Redo(_) => {
            let redo = matches!(msg, FmMsg::Redo(_));
            if s.status != Status::Ready || s.undoing.is_some() || s.dialog.is_some() {
                return fx;
            }
            let step = if redo { s.redo.pop() } else { s.undo.pop() };
            if let Some(step) = step {
                s.op_errors.clear();
                fx.push(FmEffect::Op {
                    id,
                    side: step.side,
                    op: FileOp::Undo {
                        changes: step.changes.clone(),
                        redo,
                    },
                });
                s.undoing = Some((step, redo));
            }
        }
        FmMsg::Undone { result, .. } => {
            let Some((step, redo)) = s.undoing.take() else {
                return fx;
            };
            let what = if redo { "Redo" } else { "Undo" };
            let detail: Vec<String> = step.changes.iter().map(|c| c.path().to_string()).collect();
            let (changes, errors) = match result {
                Ok(r) => (r.changes, r.errors),
                Err(e) => (vec![], vec![e]),
            };
            let outcome = if errors.is_empty() {
                LogOutcome::Done
            } else {
                LogOutcome::Failed
            };
            let e = file_entry(
                s,
                LogKind::FileOp,
                side_label(step.side, &format!("{what}: {}", step.label)),
                detail.join("\n"),
                outcome,
                errors.join("\n"),
            );
            log(s, &mut fx, e);
            // What was refused is not tried again.
            if !changes.is_empty() {
                let to = if redo { &mut s.undo } else { &mut s.redo };
                to.push(Step { changes, ..step });
            }
            s.op_errors = errors
                .into_iter()
                .map(|e| format!("{what} refused — {e}"))
                .collect();
            again = Some(place_key(s, step.side).to_string());
        }
        FmMsg::OpDone { side, result, .. } => {
            let path = s.pane(side).path.clone();
            let mut label = String::new();
            let local = s.local_side(side);
            if let Some(dl) = s.dialog.as_ref().filter(|dl| dl.side == side) {
                let (mut title, mut detail) = op_text(dl, s.local_side(dl.side), &d.name, d.mode);
                // A batch rename writes down every name it changed.
                if let Ok((r, _)) = &result
                    && let [Change::RenamedMany { items, .. }] = &r.changes[..]
                {
                    title = format!("Rename {} items", items.len());
                    let line = |(a, b, _): &(String, String, _)| format!("{a} → {b}");
                    detail = items.iter().map(line).collect::<Vec<_>>().join("\n");
                    detail = format!("{path}\n{detail}");
                }
                let (outcome, error) = match &result {
                    Ok((r, _)) if r.errors.is_empty() => (LogOutcome::Done, String::new()),
                    Ok((r, _)) => (LogOutcome::Failed, r.errors.join("\n")),
                    Err(e) => (LogOutcome::Failed, e.clone()),
                };
                label = title.clone();
                if !matches!(dl.kind, DialogKind::Properties { .. }) {
                    let e = file_entry(
                        s,
                        LogKind::FileOp,
                        side_label(side, &title),
                        detail,
                        outcome,
                        error,
                    );
                    log(s, &mut fx, e);
                }
            }
            match result {
                Ok((report, select)) => {
                    s.dialog = None;
                    s.op_errors = report.errors;
                    d.selected_mut(side).clear();
                    if let [Change::RenamedMany { items, .. }] = &report.changes[..] {
                        let names = items.iter().map(|(_, to, _)| to.clone());
                        d.selected_mut(side).extend(names);
                    }
                    remember(s, side, label, report.changes);
                    if !report.refused.is_empty() {
                        // The Recycle Bin did not take them: for good, or not.
                        let line = |(e, why): &(Entry, String)| format!("{}: {why}", e.name);
                        let refused = report.refused.iter().map(line).collect();
                        let items: Vec<Entry> =
                            report.refused.into_iter().map(|(e, _)| e).collect();
                        let measure = measured(&mut fx, id, side, &path, &items);
                        debug_assert!(local);
                        s.dialog = Some(Dialog {
                            side,
                            dir: path.clone(),
                            kind: DialogKind::Delete {
                                items,
                                measure,
                                forever: true,
                                refused,
                            },
                            error: None,
                            busy: false,
                        });
                    }
                    if let Some(n) = select {
                        d.select_one(side, &n);
                    }
                    list(&mut fx, s, d, side, path);
                }
                Err(e) => match s.dialog.as_mut() {
                    // New / Rename: say why and let the user try another name.
                    Some(dl) if dl.side == side => {
                        dl.busy = false;
                        dl.error = Some(e);
                    }
                    _ => s.op_errors = vec![e],
                },
            }
        }
        FmMsg::CopyPath { side, .. } => {
            let p = s.pane(side);
            let sel = d.selected(side);
            let text = if sel.is_empty() {
                p.path.clone()
            } else {
                sel.iter()
                    .map(|n| join(s.local_side(side), &p.path, n))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            if !text.is_empty() {
                fx.push(FmEffect::CopyText(text));
            }
        }
        FmMsg::DismissErrors(_) => {
            s.op_errors.clear();
            s.notice = None;
        }
        FmMsg::HistoryLoaded { result, .. } => match result {
            Ok(mut v) => {
                v.extend(s.history.drain(..).filter(|e| e.at.is_none()));
                s.history = v;
            }
            Err(e) => s.notice = Some(format!("History not available: {e}")),
        },
        FmMsg::HistoryClear(_) => {
            d.history_clear = false;
            s.history.clear();
            fx.push(FmEffect::ClearHistory {
                alias: s.host.alias.to_string(),
            });
        }
        FmMsg::HistoryExport(_) => {
            fx.push(FmEffect::ExportHistory(
                history_shown(s, d).into_iter().cloned().collect(),
            ));
        }
        FmMsg::HistoryOpenFolder { path, .. } => fx.push(FmEffect::OpenFolder(path)),
        FmMsg::RsyncRun { transfer, .. } => {
            if let Some(t) = s.transfer_mut(transfer)
                && matches!(t.state, TState::Previewed(_))
            {
                t.state = TState::Running;
                t.started = Some(now);
                fx.push(FmEffect::Rsync {
                    id,
                    transfer,
                    direction: t.direction,
                    sources: t.sources.iter().map(|(p, _)| p.clone()).collect(),
                    dest: t.dest.clone(),
                    dry_run: false,
                    opts: t.opts.clone(),
                });
            }
        }
        FmMsg::OptionsLoaded { opts, .. } => s.opts = opts,
        FmMsg::OptionsOpen(_) => {
            d.opts_form = s.opts.clone();
            d.opts_exclude = s.opts.exclude.join("; ");
            d.show_opts = true;
        }
        FmMsg::OptionsSave(_) => {
            let opts = Options {
                exclude: Options::parse_exclude(&d.opts_exclude),
                ..d.opts_form.clone()
            };
            d.show_opts = false;
            if opts != s.opts {
                s.opts = opts.clone();
                fx.push(FmEffect::SaveOptions {
                    alias: s.host.alias.to_string(),
                    opts,
                });
            }
        }
        FmMsg::OptionsClose(_) => d.show_opts = false,
        FmMsg::SyncOpen(_) => {
            if s.status != Status::Ready {
                return fx;
            }
            if s.mode == Mode::Fallback {
                s.notice = Some("Synchronize needs SFTP on the host".into());
                return fx;
            }
            s.sync = Some(SyncView {
                left: s.local.path.clone(),
                right: s.remote.path.clone(),
                ..Default::default()
            });
        }
        FmMsg::SyncPreview(_) => {
            if let Some(v) = s.sync.as_mut()
                && !v.busy
            {
                v.busy = true;
                v.plan = None;
                v.planned = Some(d.sync);
                fx.push(FmEffect::SyncPlan {
                    id,
                    left: v.left.clone(),
                    right: v.right.clone(),
                    req: d.sync,
                    opts: s.opts.clone(),
                });
            }
        }
        FmMsg::SyncPlanned { result, .. } => {
            if let Some(v) = s.sync.as_mut() {
                v.busy = false;
                v.plan = Some(result);
            }
        }
        FmMsg::SyncRun(_) => {
            let ready = matches!(
                &s.sync,
                Some(SyncView {
                    busy: false,
                    plan: Some(Ok(_)),
                    planned: Some(_),
                    ..
                })
            );
            if !ready {
                return fx;
            }
            let Some(SyncView {
                left,
                right,
                plan: Some(Ok(plan)),
                planned: Some(_),
                ..
            }) = s.sync.take()
            else {
                return fx;
            };
            run_sync(s, plan, &left, &right, host_entry, &mut fx, now);
        }
        FmMsg::SyncClose(_) => s.sync = None,
        FmMsg::Diff(_) => diff(s, d, &mut fx),
    }
    if let Some((b, e)) = moved {
        after_between(sessions, drafts, pos, &b, e, &mut fx);
    }
    if let Some(alias) = again {
        for s in sessions.iter_mut().filter(|s| s.status == Status::Ready) {
            let Some(d) = drafts.get_mut(&s.id) else {
                continue;
            };
            for side in [Side::Local, Side::Remote] {
                if place_key(s, side) == alias {
                    let p = s.pane(side).path.clone();
                    list(&mut fx, s, d, side, p);
                }
            }
        }
    }
    fx
}

/// A result of the search, with the pane it belongs to.
fn search_hit(s: &FileSession, index: usize) -> Option<(Side, Hit)> {
    let v = s.search.as_ref()?;
    Some((v.side, v.hits.get(index)?.clone()))
}

fn preview_read(id: FmId, p: &Preview) -> FmEffect {
    FmEffect::Preview {
        id,
        seq: p.seq,
        side: p.side,
        path: p.path.clone(),
        name: p.name.clone(),
        is_dir: p.is_dir,
        limit: preview::limit(preview::kind_of(&p.name), p.size, p.full),
    }
}

/// Show another tab of a pane; its folder is listed again.
fn show_tab(s: &mut FileSession, d: &mut FileDraft, side: Side, i: usize, fx: &mut Vec<FmEffect>) {
    let cur = s.shown_tab(side);
    if i == cur || i >= s.pane_tabs(side).len() {
        return;
    }
    let pane = std::mem::take(s.pane_mut(side));
    let view = d.take_view(side);
    let Some(tabs) = s.tabs.get_mut(&side) else {
        return;
    };
    tabs[cur].kept = Some(Box::new((pane, view)));
    let (pane, view) = *tabs[i].kept.take().unwrap_or_default();
    s.shown.insert(side, i);
    let path = if pane.path.is_empty() {
        view.path.clone()
    } else {
        pane.path.clone()
    };
    *s.pane_mut(side) = pane;
    d.put_view(side, view);
    d.active = Some(side);
    if !path.is_empty() {
        list(fx, s, d, side, path);
    }
}

/// Change the order of a pane's tabs; the shown one stays shown.
fn reorder(s: &mut FileSession, side: Side, f: impl FnOnce(&mut Vec<PaneTab>)) {
    let shown = s.shown_id(side);
    let tabs = s.tabs.entry(side).or_default();
    f(tabs);
    let at = tabs.iter().position(|t| t.id == shown).unwrap_or(0);
    s.shown.insert(side, at);
}

/// The listing of a tab that is not shown arrived.
fn listed_away(
    s: &mut FileSession,
    side: Side,
    tab: u64,
    result: Result<(String, Vec<Entry>), String>,
) {
    let Some(t) = s
        .tabs
        .get_mut(&side)
        .and_then(|t| t.iter_mut().find(|t| t.id == tab))
    else {
        return;
    };
    let Some((p, v)) = t.kept.as_deref_mut() else {
        return;
    };
    p.loading = false;
    let nav = std::mem::take(&mut p.nav);
    match result {
        Ok((path, entries)) => {
            p.went_to(nav, &path);
            p.entries = entries;
            p.rev += 1;
            p.error = None;
            v.path = path;
            let names: BTreeSet<&str> = p.entries.iter().map(|e| e.name.as_str()).collect();
            v.selected.retain(|n| names.contains(n.as_str()));
        }
        Err(e) => {
            p.error = Some(e);
            v.path = p.path.clone();
        }
    }
}

/// Tabs of a restored layout: the shown one is the pane, the others are
/// listed when they are shown.
fn restore_tabs(s: &mut FileSession) {
    for side in [Side::Local, Side::Remote] {
        let saved: Vec<SavedTab> = s
            .saved_tabs
            .iter()
            .filter(|t| t.side == side)
            .cloned()
            .collect();
        if saved.len() < 2 {
            continue;
        }
        let shown = saved.iter().position(|t| t.shown).unwrap_or(0);
        let live = s.shown_id(side);
        let mut tabs = Vec::new();
        for (i, t) in saved.into_iter().enumerate() {
            let id = if i == shown { live } else { s.new_tab_id() };
            let kept = (i != shown).then(|| {
                let pane = Pane {
                    path: t.path.clone(),
                    ..Default::default()
                };
                let view = TabView {
                    path: t.path,
                    ..Default::default()
                };
                Box::new((pane, view))
            });
            tabs.push(PaneTab {
                id,
                pinned: t.pinned,
                kept,
            });
        }
        s.tabs.insert(side, tabs);
        s.shown.insert(side, shown);
    }
    s.saved_tabs.clear();
}

/// Keep an operation for undo; what was undone before cannot be redone then.
fn remember(s: &mut FileSession, side: Side, label: String, changes: Vec<Change>) {
    if changes.is_empty() {
        return;
    }
    s.redo.clear();
    s.undo.push(Step {
        side,
        label,
        changes,
    });
    if s.undo.len() > UNDO_MAX {
        s.undo.remove(0);
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim_end).filter(|l| !l.is_empty())
}

/// Full paths of the named items of a pane.
fn sources_of(s: &FileSession, side: Side, names: &BTreeSet<String>) -> Vec<Source> {
    let p = s.pane(side);
    let local = s.local_side(side);
    p.entries
        .iter()
        .filter(|e| names.contains(&e.name))
        .map(|e| (join(local, &p.path, &e.name), e.is_dir()))
        .collect()
}

/// The folder shown in a pane, or a folder in it (`..`: the one above).
fn folder_in(s: &FileSession, side: Side, into: Option<String>) -> Option<String> {
    if s.pane(side).archive.is_some() {
        return None;
    }
    let dir = &s.pane(side).path;
    match into.as_deref() {
        None => Some(dir.clone()),
        Some(PARENT) => parent(s.local_side(side), dir),
        Some(n) => Some(join(s.local_side(side), dir, n)),
    }
}

/// The computer behind an end of a transfer.
fn end(
    s: &FileSession,
    alias: &str,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
) -> Option<HostEntry> {
    if alias == LOCAL_ALIAS {
        Some(HostEntry::local())
    } else if alias == s.host.alias {
        Some(s.host.clone())
    } else {
        host_entry(alias)
    }
}

/// Start a copy or move between two computers, or inside one (#254). Moving
/// folders to or from a host asks first, unless `confirmed`.
fn relocate(
    s: &mut FileSession,
    d: &mut FileDraft,
    r: Relocate,
    confirmed: bool,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
) {
    if s.status != Status::Ready || r.sources.is_empty() {
        return;
    }
    let to = place_key(s, r.to).to_string();
    if s.mode == Mode::Fallback && (r.from == s.host.alias || to == s.host.alias) {
        let what = if r.mv { "Moving" } else { "Pasting" };
        s.notice = Some(format!(
            "{what} needs SFTP on the host; Upload / Download work without it"
        ));
        return;
    }
    let same = r.from == to;
    let local = |alias: &str| alias == LOCAL_ALIAS;
    if r.mv
        && same
        && r.sources
            .iter()
            .all(|(p, _)| parent(local(&r.from), p).as_ref() == Some(&r.dest))
    {
        s.notice = Some("Nothing to move: the items are in this folder already".into());
        return;
    }
    let folders = r.sources.iter().any(|(_, dir)| *dir);
    if r.mv && folders && !(local(&r.from) && local(&to)) && !confirmed {
        s.dialog = Some(Dialog {
            side: r.to,
            dir: r.dest.clone(),
            kind: DialogKind::MoveFolders(r),
            error: None,
            busy: false,
        });
        return;
    }
    d.active = Some(r.to);
    let (Some(from_host), Some(to_host)) = (end(s, &r.from, host_entry), end(s, &to, host_entry))
    else {
        s.notice = Some(format!("{} is no longer in the inventory", r.from));
        return;
    };
    s.next_transfer += 1;
    let transfer = s.next_transfer;
    // Inside one computer nothing is converted, left out or skipped unasked.
    let opts = if same {
        Options {
            mode: TransferMode::Binary,
            newer_only: false,
            exclude: vec![],
            ..s.opts.clone()
        }
    } else {
        s.opts.clone()
    };
    let what = match &r.sources[..] {
        [(p, _)] => folder_name(local(&r.from), p),
        v => format!("{} items", v.len()),
    };
    let place = |a: &str| (a != s.host.alias && !local(a)).then(|| format!(" from {a}"));
    let title = format!(
        "{} {what}{} → {}",
        if r.mv { "Move" } else { "Copy" },
        place(&r.from).unwrap_or_default(),
        short_dir(&r.dest)
    );
    let job = Job {
        sources: r.sources.clone(),
        dest: r.dest.clone(),
        mv: r.mv,
        same,
        to_local: local(&to),
        opts: opts.clone(),
    };
    s.transfers.push(Transfer {
        id: transfer,
        direction: match r.to {
            Side::Remote => Direction::Upload,
            Side::Local => Direction::Download,
        },
        title,
        sources: r.sources,
        dest: r.dest,
        rsync: false,
        state: TState::Planning,
        items: vec![],
        decisions: HashMap::new(),
        current: String::new(),
        done_items: 0,
        bytes_total: 0,
        bytes_done: 0,
        started: None,
        errors: vec![],
        opts,
        between: Some(Between {
            from: r.from,
            to,
            job: job.clone(),
        }),
        paused: false,
        paused_at: None,
        previous: None,
        done: BTreeSet::new(),
        bad: BTreeSet::new(),
        verified: None,
    });
    fx.push(FmEffect::PlanBetween {
        id: s.id,
        transfer,
        from: from_host,
        to: to_host,
        job,
    });
}

/// A copy or move between two computers ended: list again every pane that
/// shows one of its folders, and tell the other host's history.
fn after_between(
    sessions: &mut [FileSession],
    drafts: &mut BTreeMap<FmId, FileDraft>,
    pos: usize,
    b: &Between,
    entry: LogEntry,
    fx: &mut Vec<FmEffect>,
) {
    let mut shown: BTreeSet<(String, String)> = BTreeSet::new();
    shown.insert((b.to.clone(), b.job.dest.clone()));
    if b.job.mv {
        for (p, _) in &b.job.sources {
            shown.extend(parent(b.from == LOCAL_ALIAS, p).map(|d| (b.from.clone(), d)));
        }
    }
    for s in sessions.iter_mut().filter(|s| s.status == Status::Ready) {
        let Some(d) = drafts.get_mut(&s.id) else {
            continue;
        };
        for side in [Side::Local, Side::Remote] {
            let at = (place_key(s, side).to_string(), s.pane(side).path.clone());
            if shown.contains(&at) {
                list(fx, s, d, side, at.1);
            }
        }
    }
    let here = sessions[pos].host.alias.clone();
    if b.from != here && b.from != LOCAL_ALIAS {
        let e = LogEntry {
            host: b.from.clone(),
            ..entry
        };
        match sessions.iter_mut().find(|s| s.host.alias == b.from) {
            Some(s) => log(s, fx, e),
            None => fx.push(FmEffect::Log(e)),
        }
    }
}

/// Change the places of a pane's computer and keep them, unless its host was
/// deleted meanwhile. `f` says whether anything changed.
/// Another view for a pane, remembered for its folder (#260).
fn set_look(
    s: &mut FileSession,
    side: Side,
    mut look: Look,
    places: &mut BTreeMap<String, Places>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
) {
    look.icon = look.icon.clamp(view::ICON_MIN, view::ICON_MAX);
    let path = s.pane(side).path.clone();
    s.pane_mut(side).look = look.clone();
    if !path.is_empty() {
        change_places(s, side, places, host_entry, fx, |p| {
            p.views.set(&path, &look)
        });
    }
}

fn change_places(
    s: &FileSession,
    side: Side,
    places: &mut BTreeMap<String, Places>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    f: impl FnOnce(&mut Places) -> bool,
) {
    let alias = place_key(s, side).to_string();
    let p = places.entry(alias.clone()).or_default();
    if f(p) && host_entry(&alias).is_some() {
        fx.push(FmEffect::SavePlaces {
            alias,
            places: p.clone(),
        });
    }
}

/// Run a previewed Synchronize plan: one transfer each way (existing files
/// replaced without asking: the preview showed them), and the deletes.
fn run_sync(
    s: &mut FileSession,
    plan: SyncPlan,
    left: &str,
    right: &str,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
) {
    let id = s.id;
    for (direction, items, dest) in [
        (Direction::Upload, plan.upload, right),
        (Direction::Download, plan.download, left),
    ] {
        if items.is_empty() {
            continue;
        }
        s.next_transfer += 1;
        let tid = s.next_transfer;
        let decisions: HashMap<usize, Decision> = items
            .iter()
            .enumerate()
            .filter(|(_, i)| !i.is_dir && i.exists.is_some())
            .map(|(n, _)| (n, Decision::Overwrite))
            .collect();
        let files = items.iter().filter(|i| !i.is_dir).count();
        s.transfers.push(Transfer {
            id: tid,
            direction,
            title: format!("Synchronize {files} file(s) {} {}", "→", short_dir(dest)),
            sources: vec![],
            dest: dest.to_string(),
            rsync: false,
            state: TState::Planning,
            items: vec![],
            decisions,
            current: String::new(),
            done_items: 0,
            bytes_total: 0,
            bytes_done: 0,
            started: None,
            errors: vec![],
            // Decided already; "newer only" was applied by the plan.
            opts: Options {
                newer_only: false,
                ..s.opts.clone()
            },
            between: None,
            paused: false,
            paused_at: None,
            previous: None,
            done: BTreeSet::new(),
            bad: BTreeSet::new(),
            verified: None,
        });
        planned(s, tid, items, host_entry, fx, now);
    }
    for (side, gone) in [
        (Side::Local, plan.delete_left),
        (Side::Remote, plan.delete_right),
    ] {
        let mut by_dir: BTreeMap<String, Vec<Gone>> = BTreeMap::new();
        for g in gone {
            by_dir.entry(g.dir.clone()).or_default().push(g);
        }
        for (dir, v) in by_dir {
            let detail = v
                .iter()
                .map(|g| g.label.clone())
                .collect::<Vec<_>>()
                .join("\n");
            let e = file_entry(
                s,
                LogKind::FileOp,
                side_label(side, &format!("Synchronize: delete {} item(s)", v.len())),
                detail,
                LogOutcome::Done,
                String::new(),
            );
            log(s, fx, e);
            fx.push(FmEffect::Op {
                id,
                side,
                op: FileOp::Delete {
                    dir,
                    items: v.into_iter().map(|g| g.entry).collect(),
                },
            });
        }
    }
}

/// Compare one file of each pane in the editor, side by side (#131): the
/// selected file of each pane, or the one selected file and the file of the
/// same name in the other pane.
fn diff(s: &mut FileSession, d: &mut FileDraft, fx: &mut Vec<FmEffect>) {
    let one = |side: Side| -> Option<String> {
        let sel = d.selected(side);
        if sel.len() != 1 {
            return None;
        }
        let n = sel.iter().next()?;
        s.pane(side)
            .entries
            .iter()
            .find(|e| &e.name == n && !e.is_dir())
            .map(|e| e.name.clone())
    };
    let has = |side: Side, n: &str| {
        s.pane(side)
            .entries
            .iter()
            .any(|e| e.name == n && !e.is_dir())
    };
    let pair = match (one(Side::Local), one(Side::Remote)) {
        (Some(l), Some(r)) => Some((l, r)),
        (Some(l), None) if d.selected(Side::Remote).is_empty() && has(Side::Remote, &l) => {
            Some((l.clone(), l))
        }
        (None, Some(r)) if d.selected(Side::Local).is_empty() && has(Side::Local, &r) => {
            Some((r.clone(), r))
        }
        _ => None,
    };
    let Some((l, r)) = pair else {
        s.notice =
            Some("Diff: select one file in each pane, or one file whose name is in both".into());
        return;
    };
    if s.mode == Mode::Fallback {
        s.notice = Some("Diff needs SFTP on the host".into());
        return;
    }
    crate::editor::update(
        s,
        d,
        EdMsg::Open {
            side: Side::Local,
            name: l.clone(),
        },
        fx,
    );
    crate::editor::update(
        s,
        d,
        EdMsg::Open {
            side: Side::Remote,
            name: r.clone(),
        },
        fx,
    );
    let path = |side: Side, n: &str| join(s.local_side(side), &s.pane(side).path, n);
    let (lp, rp) = (path(Side::Local, &l), path(Side::Remote, &r));
    let find = |side: Side, p: &str| {
        s.editor
            .tabs
            .iter()
            .find(|t| t.side == side && t.path == p)
            .map(|t| t.id)
    };
    if let (Some(a), Some(b)) = (find(Side::Local, &lp), find(Side::Remote, &rp)) {
        s.editor.compare = Some((a, b));
        s.editor.active = Some(a);
    }
}

fn close_session(
    sessions: &mut Vec<FileSession>,
    drafts: &mut BTreeMap<FmId, FileDraft>,
    pos: usize,
    fx: &mut Vec<FmEffect>,
) {
    let s = sessions.remove(pos);
    let id = s.id;
    drafts.remove(&id);
    if s.status == Status::Ready {
        fx.push(FmEffect::SavePaths {
            alias: s.host.alias.to_string(),
            local: s.local.path.clone(),
            remote: s.remote.path.clone(),
        });
    }
    for t in s.transfers.iter().filter(|t| !t.state.finished()) {
        fx.push(FmEffect::Cancel { id, transfer: t.id });
    }
    fx.push(FmEffect::Close(id));
}

/// Why `op` cannot run on `side` now (with `sel` items selected), if it cannot.
pub fn op_blocked(s: &FileSession, sel: usize, side: Side, op: OpKind) -> Option<&'static str> {
    if s.status != Status::Ready {
        return Some("Not connected");
    }
    if side == Side::Remote && s.mode == Mode::Fallback {
        return Some("Needs SFTP on the host");
    }
    if s.pane(side).archive.is_some() {
        return Some("Inside an archive: extract first");
    }
    if s.pane(side).busy.is_some() {
        return Some("Busy with an archive");
    }
    if s.dialog.is_some() {
        return Some("Another dialog is open");
    }
    match op {
        OpKind::NewFolder | OpKind::NewFile => None,
        OpKind::Properties if sel != 1 => Some("Select one item"),
        OpKind::Rename if sel == 0 => Some("Select items first"),
        OpKind::Edit if sel != 1 => Some("Select one file"),
        OpKind::Delete | OpKind::DeleteForever | OpKind::MoveToNew if sel == 0 => {
            Some("Select items first")
        }
        OpKind::Permissions if s.local_side(side) => Some("Host side only"),
        OpKind::Permissions if sel == 0 => Some("Select items first"),
        _ => None,
    }
}

/// Why items cannot be moved, pasted or duplicated on `side`, if they cannot.
/// Why archive work cannot be done on `side` now (#258).
pub fn archive_blocked(s: &FileSession, side: Side) -> Option<&'static str> {
    crate::archive::blocked(s, side)
}

pub fn relocate_blocked(s: &FileSession, side: Side) -> Option<&'static str> {
    if s.status != Status::Ready {
        Some("Not connected")
    } else if side == Side::Remote && s.mode == Mode::Fallback {
        Some("Needs SFTP on the host")
    } else if s.pane(side).archive.is_some() {
        Some("Inside an archive: extract first")
    } else {
        None
    }
}

fn selected_entries_of(p: &Pane, sel: &BTreeSet<String>) -> Vec<Entry> {
    p.entries
        .iter()
        .filter(|e| sel.contains(&e.name))
        .cloned()
        .collect()
}

fn selected_entries(s: &FileSession, d: &FileDraft, side: Side) -> Vec<Entry> {
    let sel = d.selected(side);
    s.pane(side)
        .entries
        .iter()
        .filter(|e| sel.contains(&e.name))
        .cloned()
        .collect()
}

/// Files and bytes of each item; folders are counted on the worker, files
/// are known already.
fn measured(
    fx: &mut Vec<FmEffect>,
    id: FmId,
    side: Side,
    dir: &str,
    items: &[Entry],
) -> Option<Result<Vec<Measure>, String>> {
    if items.iter().any(|e| e.kind == Kind::Dir) {
        measure_op(fx, id, side, dir, items);
        return None;
    }
    Some(Ok(items.iter().map(file_measure).collect()))
}

fn measure_op(fx: &mut Vec<FmEffect>, id: FmId, side: Side, dir: &str, items: &[Entry]) {
    fx.push(FmEffect::Op {
        id,
        side,
        op: FileOp::Measure {
            dir: dir.to_string(),
            items: items.to_vec(),
        },
    });
}

fn file_measure(e: &Entry) -> Measure {
    Measure {
        files: 1,
        bytes: e.size,
        ..Default::default()
    }
}

fn ask(s: &mut FileSession, d: &mut FileDraft, side: Side, op: OpKind, fx: &mut Vec<FmEffect>) {
    let items = selected_entries(s, d, side);
    if op_blocked(s, items.len(), side, op).is_some() {
        return;
    }
    if op == OpKind::Edit {
        d.active = Some(side);
        let name = items[0].name.clone();
        crate::editor::update(s, d, EdMsg::Open { side, name }, fx);
        return;
    }
    let id = s.id;
    let dir = s.pane(side).path.clone();
    d.active = Some(side);
    let kind = match op {
        OpKind::NewFolder => {
            d.name.clear();
            DialogKind::NewFolder
        }
        OpKind::NewFile => {
            d.name.clear();
            DialogKind::NewFile
        }
        OpKind::Rename if items.len() > 1 => {
            // In the order shown, which the numbers follow.
            let sel = d.selected(side);
            let shown = s.pane(side).sorted(true, "");
            let items = shown
                .into_iter()
                .filter(|e| sel.contains(&e.name))
                .cloned()
                .collect();
            DialogKind::BatchRename { items }
        }
        OpKind::Rename => {
            d.name = items[0].name.clone();
            DialogKind::Rename {
                from: items[0].name.clone(),
            }
        }
        OpKind::Delete | OpKind::DeleteForever => {
            let measure = measured(fx, id, side, &dir, &items);
            DialogKind::Delete {
                items,
                measure,
                forever: op == OpKind::DeleteForever || !s.local_side(side),
                refused: vec![],
            }
        }
        OpKind::Properties => {
            let item = items[0].clone();
            let measure = if item.kind == Kind::Dir {
                measure_op(fx, id, side, &dir, std::slice::from_ref(&item));
                None
            } else {
                Some(Ok(file_measure(&item)))
            };
            d.expected_sum.clear();
            DialogKind::Properties {
                path: join(s.local_side(side), &dir, &item.name),
                item,
                measure,
                sums: None,
                summing: false,
            }
        }
        OpKind::Edit => return,
        OpKind::MoveToNew => {
            d.name.clear();
            let items = items.iter().map(|e| e.name.clone()).collect();
            DialogKind::MoveToNew { items }
        }
        OpKind::Permissions => {
            d.mode = items.iter().find_map(|e| e.perm).unwrap_or(0o644) & 0o7777;
            d.mode_text = format!("{:o}", d.mode);
            d.recursive = false;
            DialogKind::Permissions { items }
        }
    };
    s.op_errors.clear();
    s.dialog = Some(Dialog {
        side,
        dir,
        kind,
        error: None,
        busy: false,
    });
}

/// New names of the open Batch rename dialog; `None` when it is not open.
pub fn batch_preview(s: &FileSession, d: &FileDraft) -> Option<Result<Vec<batch::Line>, String>> {
    let dl = s.dialog.as_ref()?;
    let DialogKind::BatchRename { items } = &dl.kind else {
        return None;
    };
    let local = s.local_side(dl.side);
    let ci = local && cfg!(any(windows, target_os = "macos"));
    let p = s.pane(dl.side);
    let folder: Vec<&str> = p.entries.iter().map(|e| e.name.as_str()).collect();
    Some(batch::preview(&d.batch, items, &folder, local, ci))
}

/// Octal mode typed by the user (`644`, `0755`, `2775`).
pub fn parse_mode(text: &str) -> Option<u32> {
    let t = text.trim();
    if t.is_empty() || t.len() > 5 {
        return None;
    }
    u32::from_str_radix(t, 8).ok().filter(|m| *m <= 0o7777)
}

fn confirm(s: &mut FileSession, d: &FileDraft, fx: &mut Vec<FmEffect>) {
    let id = s.id;
    let local_host = s.host.is_local();
    let Some(dl) = s.dialog.as_mut() else {
        return;
    };
    if dl.busy {
        return;
    }
    let local = dl.side == Side::Local || local_host;
    let name = d.name.clone();
    let name_ok = |dl: &mut Dialog| match check_name(&name, local) {
        Ok(()) => true,
        Err(e) => {
            dl.error = Some(e);
            false
        }
    };
    let dir = dl.dir.clone();
    let op = match dl.kind.clone() {
        DialogKind::NewFolder => name_ok(dl).then(|| FileOp::NewFolder {
            dir,
            name: name.clone(),
        }),
        DialogKind::NewFile => name_ok(dl).then(|| FileOp::NewFile {
            dir,
            name: name.clone(),
        }),
        DialogKind::Rename { from } => {
            if from == name {
                s.dialog = None;
                return;
            }
            name_ok(dl).then(|| FileOp::Rename {
                dir,
                from,
                to: name.clone(),
            })
        }
        DialogKind::Delete { items, forever, .. } => Some(if forever {
            FileOp::Delete { dir, items }
        } else {
            FileOp::Recycle { dir, items }
        }),
        DialogKind::Permissions { items } => match parse_mode(&d.mode_text) {
            Some(mode) => Some(FileOp::Chmod {
                dir,
                items,
                mode,
                recursive: d.recursive,
            }),
            None => {
                dl.error = Some("Permissions are 3 or 4 octal digits, for example 644".into());
                None
            }
        },
        DialogKind::BatchRename { .. } => {
            let lines = batch_preview(s, d);
            let Some(Ok(lines)) = lines.filter(|l| l.as_ref().is_ok_and(|l| batch::ready(l)))
            else {
                return;
            };
            let pairs = batch::pairs(&lines);
            Some(FileOp::RenameMany { dir, pairs })
        }
        DialogKind::MoveToNew { items } => {
            name_ok(dl).then_some(FileOp::MoveToNew { dir, name, items })
        }
        DialogKind::Properties { .. }
        | DialogKind::MoveFolders(_)
        | DialogKind::Compress { .. }
        | DialogKind::ArchivePassword { .. }
        | DialogKind::ArchiveExisting { .. } => {
            s.dialog = None;
            return;
        }
    };
    let Some(dl) = s.dialog.as_mut() else {
        return;
    };
    if let Some(op) = op {
        dl.error = None;
        dl.busy = true;
        fx.push(FmEffect::Op {
            id,
            side: dl.side,
            op,
        });
    }
}

fn msg_id(m: &FmMsg) -> FmId {
    use FmMsg::*;
    match m {
        Open(_) | Restore { .. } | OpenFile { .. } | PlacesLoaded { .. } => 0,
        SearchRun(id) | SearchCancel(id) => *id,
        UsageRun(id) | UsageCancel(id) | Checksum(id) => *id,
        PreviewFull(id) | PreviewClose(id) | PreviewOpenApp(id) | PreviewReveal(id) => *id,
        SaveFavorites(id) | ShelfClear(id) | Undo(id) | Redo(id) | Undone { id, .. } => *id,
        Discard(id) | Background(id) | HistoryClear(id) | HistoryExport(id) => *id,
        HistoryLoaded { id, .. } | HistoryOpenFolder { id, .. } => *id,
        Connected { id, .. }
        | Navigate { id, .. }
        | Enter { id, .. }
        | Up { id, .. }
        | Home { id, .. }
        | Refresh { id, .. }
        | Listed { id, .. }
        | Space { id, .. }
        | TabNew { id, .. }
        | TabShow { id, .. }
        | TabClose { id, .. }
        | TabPin { id, .. }
        | TabMove { id, .. }
        | SearchShow { id, .. }
        | CalcSizes { id, .. }
        | Look { id, .. }
        | LookReset { id, .. }
        | ThumbsOn { id, .. }
        | ThumbsWant { id, .. }
        | Thumb { id, .. }
        | ArchiveOpen { id, .. }
        | ArchiveOpened { id, .. }
        | ArchiveClose { id, .. }
        | ArchiveExtract { id, .. }
        | ArchivePicked { id, .. }
        | ArchivePlanned { id, .. }
        | ArchiveDecide { id, .. }
        | ArchiveProgress { id, .. }
        | ArchiveCancel { id, .. }
        | ArchiveDone { id, .. }
        | CompressAsk { id, .. }
        | Compressed { id, .. }
        | SizeDone { id, .. }
        | UsageShow { id, .. }
        | UsageProgress { id, .. }
        | UsageDone { id, .. }
        | UsageInto { id, .. }
        | UsageUp { id, .. }
        | UsageGo { id, .. }
        | Checksummed { id, .. }
        | SearchFound { id, .. }
        | SearchDone { id, .. }
        | SearchGo { id, .. }
        | SearchEdit { id, .. }
        | SearchCopy { id, .. }
        | SearchShelf { id, .. }
        | PreviewOpen { id, .. }
        | Previewed { id, .. }
        | ShelfAdd { id, .. }
        | ShelfRemove { id, .. }
        | ShelfCopy { id, .. }
        | Go { id, .. }
        | OpenFavorite { id, .. }
        | AddFavorite { id, .. }
        | RemoveFavorite { id, .. }
        | EditFavorites { id, .. }
        | Sort { id, .. }
        | Copy { id, .. }
        | Clip { id, .. }
        | Paste { id, .. }
        | Pasted { id, .. }
        | Duplicate { id, .. }
        | MoveOver { id, .. }
        | Drop { id, .. }
        | DropFiles { id, .. }
        | Relocated { id, .. }
        | Planned { id, .. }
        | AskRow { id, .. }
        | AskAll { id, .. }
        | Pause { id, .. }
        | PauseAll { id, .. }
        | RetryTransfer { id, .. }
        | QueueMove { id, .. }
        | Verified { id, .. }
        | Progress { id, .. }
        | Finished { id, .. }
        | Cancel { id, .. }
        | RsyncChecked { id, .. }
        | RsyncPreviewed { id, .. }
        | RsyncRun { id, .. }
        | Ask { id, .. }
        | Measured { id, .. }
        | OpDone { id, .. }
        | CopyPath { id, .. }
        | OptionsLoaded { id, .. }
        | SyncPlanned { id, .. }
        | Editor { id, .. } => *id,
        AskStart(id) | Retry(id) | Close(id) | AskCancel(id) | ClearFinished(id) | Confirm(id)
        | CloseDialog(id) | DismissErrors(id) => *id,
        OptionsOpen(id) | OptionsSave(id) | OptionsClose(id) | SyncOpen(id) | SyncPreview(id)
        | SyncRun(id) | SyncClose(id) | Diff(id) => *id,
    }
}

/// What closing this window would throw away (#99), one line each.
pub fn unsaved(s: &FileSession, d: &FileDraft) -> Vec<String> {
    let mut v = Vec::new();
    let dirty: Vec<String> = s
        .editor
        .tabs
        .iter()
        .filter(|t| d.editor.dirty(t))
        .map(|t| {
            t.path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&t.path)
                .to_string()
        })
        .collect();
    if !dirty.is_empty() {
        v.push(format!("Unsaved editor text: {}", dirty.join(", ")));
    }
    if let Some(dl) = &s.dialog {
        let what = match dl.kind {
            DialogKind::NewFolder => "New folder",
            DialogKind::NewFile => "New file",
            DialogKind::Rename { .. } => "Rename",
            DialogKind::Delete { .. } => "Delete",
            DialogKind::Properties { .. } => "Properties",
            DialogKind::Permissions { .. } => "Permissions",
            DialogKind::MoveToNew { .. } => "Move to new folder",
            DialogKind::BatchRename { .. } => "Batch rename",
            DialogKind::MoveFolders(_) => "Move",
            DialogKind::Compress { .. } => "Compress",
            DialogKind::ArchivePassword { .. } | DialogKind::ArchiveExisting { .. } => "Extract",
        };
        v.push(format!("{what} dialog, not done"));
    }
    let waiting = s.waiting_transfers();
    if waiting > 0 {
        v.push(format!(
            "{waiting} transfer(s) waiting for your answer, cancelled"
        ));
    }
    v
}

fn log(s: &mut FileSession, fx: &mut Vec<FmEffect>, e: LogEntry) {
    s.history.push(e.clone());
    fx.push(FmEffect::Log(e));
}

fn side_label(side: Side, text: &str) -> String {
    match side {
        Side::Local => format!("{text} (this computer)"),
        Side::Remote => text.to_string(),
    }
}

fn file_entry(
    s: &FileSession,
    kind: LogKind,
    title: String,
    detail: String,
    outcome: LogOutcome,
    error: String,
) -> LogEntry {
    LogEntry {
        kind,
        host: s.host.alias.to_string(),
        title,
        detail,
        outcome,
        error,
        method: match s.mode {
            Mode::Sftp => "SFTP".into(),
            Mode::Fallback => "sh".into(),
            Mode::Local => "local".into(),
        },
        ..Default::default()
    }
}

/// A finished transfer as a history entry (#100); `host` is set by the caller.
fn transfer_entry(t: &Transfer, mode: Mode, now: Instant) -> LogEntry {
    let dir = match t.direction {
        Direction::Upload => "Upload",
        Direction::Download => "Download",
    };
    let (outcome, error, files) = match &t.state {
        TState::Done {
            copied,
            skipped,
            failed,
        } => {
            let mut why = Vec::new();
            if *skipped > 0 {
                why.push(format!("{skipped} skipped (exists)"));
            }
            if *failed > 0 {
                why.push(format!("{failed} failed"));
            }
            why.extend(t.errors.iter().cloned());
            let outcome = if *failed > 0 {
                LogOutcome::Failed
            } else {
                LogOutcome::Done
            };
            (outcome, why.join("\n"), Some(*copied as u64))
        }
        TState::Cancelled => (LogOutcome::Cancelled, String::new(), None),
        TState::Failed(e) => (LogOutcome::Failed, e.clone(), None),
        _ => (LogOutcome::Done, String::new(), None),
    };
    let mut detail: Vec<String> = t.sources.iter().map(|(p, _)| p.clone()).collect();
    detail.push(format!("→ {}", t.dest));
    LogEntry {
        kind: LogKind::Transfer,
        title: if t.between.is_some() || t.title.starts_with(dir) {
            t.title.clone()
        } else {
            format!("{dir} {}", t.title)
        },
        detail: detail.join("\n"),
        outcome,
        error,
        bytes: Some(t.bytes_done),
        files,
        duration_ms: t
            .started
            .map(|st| now.saturating_duration_since(st).as_millis() as u64),
        method: if t.rsync {
            "rsync".into()
        } else {
            match mode {
                Mode::Sftp => "SFTP".into(),
                Mode::Fallback => "scp -O".into(),
                Mode::Local => "local".into(),
            }
        },
        ..Default::default()
    }
}

/// Title and detail lines of a file operation dialog, for the history.
fn op_text(dl: &Dialog, local: bool, name: &str, mode: u32) -> (String, String) {
    let at = |n: &str| join(local, &dl.dir, n);
    let names = |items: &[Entry]| {
        items
            .iter()
            .map(|e| at(&e.name))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match &dl.kind {
        DialogKind::NewFolder => (format!("New folder {}", name.trim()), at(name.trim())),
        DialogKind::NewFile => (format!("New file {}", name.trim()), at(name.trim())),
        DialogKind::Rename { from } => (
            format!("Rename {from} → {}", name.trim()),
            format!("{}\n→ {}", at(from), at(name.trim())),
        ),
        DialogKind::Delete { items, forever, .. } => {
            let place = if *forever {
                String::new()
            } else {
                format!(" to the {}", trash::NAME)
            };
            let title = match &items[..] {
                [e] => format!("Delete {}{place}", e.name),
                v => format!("Delete {} item(s){place}", v.len()),
            };
            (title, names(items))
        }
        DialogKind::Permissions { items } => (
            format!("Permissions {:o} on {} item(s)", mode, items.len()),
            names(items),
        ),
        DialogKind::BatchRename { items } => (
            format!("Rename {} items", items.len()),
            items
                .iter()
                .map(|e| at(&e.name))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        DialogKind::MoveToNew { items } => (
            format!("Move {} item(s) to new folder {}", items.len(), name.trim()),
            items.iter().map(|n| at(n)).collect::<Vec<_>>().join("\n"),
        ),
        DialogKind::Properties { .. }
        | DialogKind::MoveFolders(_)
        | DialogKind::Compress { .. }
        | DialogKind::ArchivePassword { .. }
        | DialogKind::ArchiveExisting { .. } => (String::new(), String::new()),
    }
}

/// The History tab's lines (#100) after its filters, oldest first.
pub fn history_shown<'a>(s: &'a FileSession, d: &FileDraft) -> Vec<&'a LogEntry> {
    s.history
        .iter()
        .filter(|e| {
            crate::state::matches_query(
                &format!("{} {} {}", e.title, e.detail, e.error),
                &d.history_filter,
            )
        })
        .filter(|e| match d.history_dir {
            None => true,
            Some(Direction::Upload) => e.kind == LogKind::Transfer && e.title.starts_with("Upload"),
            Some(Direction::Download) => {
                e.kind == LogKind::Transfer && e.title.starts_with("Download")
            }
        })
        .filter(|e| !d.history_failed || e.outcome != LogOutcome::Done)
        .collect()
}
