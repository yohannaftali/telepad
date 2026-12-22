//! Executes [`Effect`]s and turns their results into [`Msg`]s, for any
//! [`Window`] (#274: no GUI toolkit in here). Nothing else in the app touches the database, ssh, the network, files, the
//! clipboard or the OS. Slow work (collection, update check/download) runs on
//! background threads; the rest is quick and runs inline.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod vault;

use telepad_app::db::{DbEffect, DbId, DbJob, DbMsg};
use telepad_app::editor::{EdMsg, Load};
use telepad_app::files::{FileOp, FmEffect, FmId, FmMsg, Mode, Side};
use telepad_app::hostsync::{HsEffect, HsMsg};
use telepad_app::{Effect, Msg, PingJob, State};
use telepad_core::authorized_keys;
use telepad_core::collector::{self, Collector, Reach, SshSettings, reach};
use telepad_core::db::JobError;
use telepad_core::db::client::{CancelSlot, Session};
use telepad_core::db::{detect, tunnel};
use telepad_core::files::error::FileError;
use telepad_core::files::sftp::SftpError;
use telepad_core::history;
use telepad_core::prefs::{self, Prefs, WorkspacePrefs};
use telepad_core::store;
use telepad_core::strategy::{self, Strategy, UpdateDb};
use telepad_core::update::{self, Updater, relaunch};
use telepad_core::{Workspace, config, open_workspace, platform};

const WORKERS: usize = 12;

/// What the runtime needs from the window that shows Telepad. Called from any
/// thread, so none of it may wait for the window.
pub trait Window: Send + Sync {
    /// Something changed: call [`Runtime::frame`] and draw soon.
    fn repaint(&self);
    /// The window is the one in front.
    fn focused(&self) -> bool;
    fn copy_text(&self, text: String);
    /// Close the window; Telepad ends (its new version has started).
    fn close(&self);
    /// Font files a PDF export embeds (#153), in fallback order: those the
    /// window draws with.
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>>;
}

pub struct Runtime {
    win: Arc<dyn Window>,
    ws: Option<Workspace>,
    ssh: Option<SshSettings>,
    collector: Option<(Collector, Receiver<collector::Update>)>,
    /// Results of background threads other than the collector.
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// One worker thread per database window; dropping it closes the connection.
    db: HashMap<DbId, DbWorker>,
    /// File windows: browse worker (one SFTP connection) and transfer cancel flags.
    files: HashMap<FmId, FileWorker>,
    /// `preference.db` writer (#94): writes off the UI thread, latest first.
    prefs: Option<(Sender<WorkspacePrefs>, thread::JoinHandle<()>)>,
    /// `history.db` (#100): one thread writes and reads it, in order.
    history: Option<(Sender<HistCmd>, thread::JoinHandle<()>)>,
    /// `update.db` (#122): one thread writes it, in order.
    strategy: Option<(Sender<StrategyCmd>, thread::JoinHandle<()>)>,
    /// `preference.db` / `history.db` stay readable by others (#110).
    permission_notes: Vec<String>,
    /// Every configuration file (#226, Config page).
    paths: Option<telepad_core::config_bundle::Paths>,
    /// Security jobs (#235-#240): free slots (at most [`SEC_JOBS`] run at
    /// once) and hunts that were cancelled.
    sec_slots: Arc<(Mutex<usize>, std::sync::Condvar)>,
    sec_cancel: Arc<Mutex<std::collections::BTreeSet<u64>>>,
    /// Effects run so far: a tick that ran none changed nothing (#296).
    ran: u64,
    /// The OS password store, used only from worker threads (#299).
    vault: Arc<dyn vault::Vault>,
}

/// Security jobs running at once (#237, #238, #240).
const SEC_JOBS: usize = 4;

/// Work for the `update.db` thread (#122).
enum StrategyCmd {
    Save(Strategy),
    Facts(Box<strategy::Facts>),
    Prune(Vec<String>),
    HostPaused(String, bool),
    /// Security baseline approvals (#237), stamped when written.
    Approve(String, Vec<telepad_core::security::baseline::Item>),
    /// Last result of a daily security job: alias, kind, JSON.
    SecJob(String, String, String),
    /// A renamed host keeps its baseline: old, new.
    SecRename(String, String),
}

/// Work for the `history.db` thread (#100).
enum HistCmd {
    Add(Box<history::Entry>),
    Load(history::Scope, HistReply),
    Clear(history::Scope),
}

/// Which window gets the entries it asked for.
enum HistReply {
    Files(FmId),
    Db(DbId),
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

struct FileWorker {
    jobs: Sender<FileJob>,
    cancels: HashMap<u64, Arc<AtomicBool>>,
    /// Paused transfers wait between chunks (#256).
    pauses: HashMap<u64, Arc<AtomicBool>>,
    /// SFTP logins opened for small files, all transfers together.
    extra: Arc<std::sync::atomic::AtomicUsize>,
    /// Stops a running delete / permission change when the window closes.
    stop: Arc<AtomicBool>,
    host: telepad_core::config::HostEntry,
    /// Previews (#252), on their own thread and connection, so a long
    /// listing or copy never waits behind them, nor they behind it.
    preview: Option<PreviewWorker>,
    thumbs: Option<ThumbWorker>,
    /// Stops the search running in this window (#253).
    search: Option<Arc<AtomicBool>>,
    /// Stop the disk use scan, the folder sizes and the checksum (#259).
    usage: Option<Arc<AtomicBool>>,
    sizes: Option<Arc<AtomicBool>>,
    checksum: Option<Arc<AtomicBool>>,
    /// Stop the archive work of this window (#258).
    archive: Option<Arc<AtomicBool>>,
}

/// Archives copied from a host and files being packed, per window (#258);
/// removed when the window closes and when Telepad ends.
fn archive_dir(id: u64) -> std::path::PathBuf {
    std::env::temp_dir()
        .join(format!("telepad-archives-{}", std::process::id()))
        .join(id.to_string())
}

/// One end of archive work: this computer, or the host over SFTP.
fn archive_end(
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
    local: bool,
) -> Result<Box<dyn telepad_core::files::transfer::Remote>, String> {
    if local {
        return Ok(Box::new(telepad_core::files::transfer::ThisComputer));
    }
    open_remote(ssh, host)
}

/// A fresh stop flag in `slot`; the one there before is set.
fn restart(slot: &mut Option<Arc<AtomicBool>>) -> Arc<AtomicBool> {
    if let Some(old) = slot.take() {
        old.store(true, Ordering::Relaxed);
    }
    let c = Arc::new(AtomicBool::new(false));
    *slot = Some(c.clone());
    c
}

/// Disk use of a folder anywhere (#259): a host by its shell, else over SFTP.
fn scan_usage(
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
    local: bool,
    root: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<telepad_core::files::usage::Scan, String> {
    use telepad_core::files::{sftp::Sftp, usage};
    if local {
        return Ok(usage::local(root, cancel, progress));
    }
    if let Some(sc) = usage::remote(ssh, host, root, cancel, progress)? {
        return Ok(sc);
    }
    let mut c = Sftp::connect(ssh, host)
        .map_err(|e| format!("this host's stat cannot be used and SFTP failed: {e}"))?;
    Ok(usage::over_sftp(&mut c, root, cancel, progress))
}

/// Makes thumbnails in the background (#260), with an SFTP connection of its
/// own for a host.
struct ThumbWorker {
    /// Still to do, and whether the window is gone.
    want: Arc<(std::sync::Mutex<ThumbQueue>, std::sync::Condvar)>,
}

#[derive(Default)]
struct ThumbQueue {
    items: std::collections::VecDeque<telepad_app::files::ThumbItem>,
    stop: bool,
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        if let Ok(mut q) = self.want.0.lock() {
            q.stop = true;
            q.items.clear();
        }
        self.want.1.notify_all();
    }
}

impl ThumbWorker {
    fn start(
        id: FmId,
        ssh: SshSettings,
        host: telepad_core::config::HostEntry,
        tx: Sender<Msg>,
        win: Arc<dyn Window>,
    ) -> Self {
        use telepad_core::files::{sftp::Sftp, view};
        let want: Arc<(std::sync::Mutex<ThumbQueue>, std::sync::Condvar)> = Default::default();
        let w = want.clone();
        thread::spawn(move || {
            let mut sftp: Option<Sftp> = None;
            loop {
                let item = {
                    let Ok(mut q) = w.0.lock() else { return };
                    loop {
                        if q.stop {
                            return;
                        }
                        if let Some(i) = q.items.pop_front() {
                            break i;
                        }
                        q = match w.1.wait(q) {
                            Ok(q) => q,
                            Err(_) => return,
                        };
                    }
                };
                let local = item.side == Side::Local || host.is_local();
                let made = (|| {
                    let mut bytes = Vec::new();
                    if local {
                        use std::io::Read;
                        std::fs::File::open(&item.path)
                            .and_then(|f| f.take(view::thumb_limit(true)).read_to_end(&mut bytes))
                            .ok()?;
                    } else {
                        if sftp.is_none() {
                            sftp = Some(Sftp::connect(&ssh, &host).ok()?);
                        }
                        // A file that grew since it was listed stops here.
                        let (stop, mut n) = (AtomicBool::new(false), 0);
                        let c = sftp.as_mut()?;
                        let r = c.download(&item.path, &mut bytes, &stop, &mut |x| {
                            n += x;
                            stop.store(n > view::thumb_limit(false), Ordering::Relaxed);
                        });
                        if r.is_err() {
                            sftp = None;
                            return None;
                        }
                    }
                    view::thumb(&item.name, &bytes).ok().map(Arc::new)
                })();
                let _ = tx.send(Msg::Files(FmMsg::Thumb {
                    id,
                    item,
                    image: made,
                }));
                win.repaint();
            }
        });
        Self { want }
    }
}

struct PreviewWorker {
    jobs: Sender<PreviewJob>,
    /// The preview wanted now; any other stops reading.
    latest: Arc<std::sync::atomic::AtomicU64>,
}

struct PreviewJob {
    seq: u64,
    local: bool,
    path: String,
    name: String,
    is_dir: bool,
    limit: u64,
}

/// Read a preview; `None` when a newer one was asked for meanwhile.
fn preview_job(
    job: &PreviewJob,
    sftp: &mut Option<telepad_core::files::sftp::Sftp>,
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
    latest: &std::sync::atomic::AtomicU64,
) -> Option<Result<telepad_core::files::preview::Shown, String>> {
    use std::io::Read;
    use telepad_core::files::{self as cf, preview, sftp::Sftp};
    let gone = || latest.load(Ordering::Relaxed) != job.seq;
    if !job.local && sftp.is_none() {
        match Sftp::connect(ssh, host) {
            Ok(c) => *sftp = Some(c),
            Err(e) => return Some(Err(e.to_string())),
        }
    }
    if job.is_dir {
        let entries = match (job.local, sftp.as_mut()) {
            (true, _) => cf::list_local(&job.path),
            (false, Some(c)) => c.list(&job.path),
            (false, None) => Err("Not connected".into()),
        };
        return Some(entries.map(|e| preview::folder(&e)));
    }
    let mut bytes = Vec::new();
    if job.local {
        let read = std::fs::File::open(&job.path)
            .and_then(|f| f.take(job.limit + 1).read_to_end(&mut bytes));
        if let Err(e) = read {
            return Some(Err(e.to_string()));
        }
    } else if let Some(c) = sftp.as_mut() {
        let stop = AtomicBool::new(false);
        let mut n = 0u64;
        let r = c.download(&job.path, &mut bytes, &stop, &mut |x| {
            n += x;
            if n > job.limit || gone() {
                stop.store(true, Ordering::Relaxed);
            }
        });
        if gone() {
            return None;
        }
        if let Err(e) = r
            && !stop.load(Ordering::Relaxed)
        {
            // A session whose ssh ended is opened again next time (#300: by
            // the process, not by the message).
            if !c.alive() {
                *sftp = None;
            }
            return Some(Err(e));
        }
    }
    let part = bytes.len() as u64 > job.limit;
    bytes.truncate(job.limit as usize);
    Some(preview::build(&job.name, &bytes, part))
}

/// Work for a file window's worker thread (it holds the SFTP connection).
enum FileJob {
    List(Side, String),
    /// The editor's Open… dialog (#204): listed like a pane, answered to the editor.
    Browse(Side, String),
    Op(Side, FileOp),
    /// Editor (#64): read a file / write it back.
    Load {
        tab: u64,
        side: Side,
        path: String,
        load: Load,
        charset: Option<telepad_core::files::text::Charset>,
    },
    Save {
        tab: u64,
        side: Side,
        path: String,
        bytes: Vec<u8>,
        expect: Option<telepad_core::files::edit::Stamp>,
    },
}

/// Run one file operation on this computer or the host.
fn run_file_op(
    fs: &mut dyn telepad_core::files::ops::Fs,
    local: bool,
    op: FileOp,
    stop: &AtomicBool,
) -> Result<FmOpOut, String> {
    use telepad_core::files::ops::{self, Report};
    let one = |changes, select: String| {
        let done = Report {
            done: 1,
            changes,
            ..Default::default()
        };
        (done, Some(select))
    };
    Ok(match op {
        FileOp::NewFolder { dir, name } => {
            FmOpOut::Done(ops::new_folder(fs, &dir, &name, local).map(|c| one(c, name)))
        }
        FileOp::NewFile { dir, name } => {
            FmOpOut::Done(ops::new_file(fs, &dir, &name, local).map(|c| one(c, name)))
        }
        FileOp::Rename { dir, from, to } => {
            FmOpOut::Done(ops::rename(fs, &dir, &from, &to, local).map(|c| one(c, to)))
        }
        FileOp::Delete { dir, items } => {
            FmOpOut::Done(Ok((ops::delete(fs, &dir, &items, stop), None)))
        }
        FileOp::RenameMany { dir, pairs } => {
            FmOpOut::Done(ops::rename_many(fs, &dir, &pairs, local, stop).map(|r| (r, None)))
        }
        FileOp::Recycle { dir, items } if local => {
            FmOpOut::Done(Ok((ops::recycle(fs, &dir, &items, stop), None)))
        }
        FileOp::Recycle { .. } => return Err("A host has no Recycle Bin".into()),
        FileOp::Undo { changes, redo } => {
            FmOpOut::Undone(telepad_core::files::undo::apply(fs, &changes, redo, stop))
        }
        FileOp::Chmod {
            dir,
            items,
            mode,
            recursive,
        } => FmOpOut::Done(Ok((
            ops::chmod(fs, &dir, &items, mode, recursive, stop),
            None,
        ))),
        FileOp::MoveToNew { dir, name, items } => FmOpOut::Done(
            ops::move_into_new(fs, &dir, &name, &items, local).map(|r| (r, Some(name))),
        ),
        FileOp::Measure { dir, items } => {
            FmOpOut::Measured(Ok(ops::measure(fs, &dir, &items, stop)))
        }
    })
}

/// Verify (#256): SHA-256 of both sides of each file copied, the host's
/// with `sha256sum` when it has it, else read back over the connection.
/// Files copied as text are read back and compared with the source as it
/// was converted. Returns (files compared, (item, what is wrong)).
#[allow(clippy::too_many_arguments)]
fn verify_copies(
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
    other: &mut dyn telepad_core::files::transfer::Remote,
    direction: telepad_core::files::transfer::Direction,
    items: &[telepad_core::files::transfer::Item],
    copied: &std::collections::BTreeMap<usize, String>,
    opts: &telepad_core::files::transfer::Options,
    cancel: &AtomicBool,
) -> (usize, Vec<(usize, String)>) {
    use telepad_core::files::{checksum, transfer::Direction};
    let mut pairs: Vec<checksum::Pair> = Vec::new();
    let mut at = Vec::new();
    let mut problems = Vec::new();
    let mut checked = 0;
    for (&i, dst) in copied.iter().filter(|(i, _)| !items[**i].is_dir) {
        if cancel.load(Ordering::Relaxed) {
            return (checked, problems);
        }
        let it = &items[i];
        checked += 1;
        let name = it.src.rsplit(['/', '\\']).next().unwrap_or(&it.src);
        if opts.text_for(name, it.size) {
            match checksum::verify_text(direction, &it.src, dst, other, cancel) {
                Ok(true) => {}
                Ok(false) => problems.push((i, format!("{}: {}", it.label, checksum::DIFFERS))),
                Err(e) => problems.push((i, format!("{}: not verified, {e}", it.label))),
            }
            continue;
        }
        at.push(i);
        pairs.push(match direction {
            Direction::Upload => (it.label.clone(), it.src.clone(), dst.clone()),
            Direction::Download => (it.label.clone(), dst.clone(), it.src.clone()),
        });
    }
    let theirs: Vec<String> = pairs.iter().map(|p| p.2.clone()).collect();
    let sums = if host.is_local() || theirs.is_empty() {
        None
    } else {
        checksum::remote_many(ssh, host, &theirs, cancel)
            .ok()
            .flatten()
    };
    let bad = checksum::verify(&pairs, sums, other, cancel);
    problems.extend(bad.into_iter().map(|(k, why)| (at[k], why)));
    (checked, problems)
}

/// More SFTP logins for the small files of one window's transfers (#256),
/// all of them together: with the window's own ones this stays below
/// sshd's default of 10 sessions.
const EXTRA_LOGINS: usize = 5;

/// Room for extra logins taken by one transfer, given back when it ends.
struct Extra {
    all: Arc<std::sync::atomic::AtomicUsize>,
    mine: std::sync::atomic::AtomicUsize,
}

impl Extra {
    fn take(&self) -> bool {
        // Counted first, so two transfers cannot both take the last one.
        let ok = self.all.fetch_add(1, Ordering::Relaxed) < EXTRA_LOGINS;
        if ok {
            self.mine.fetch_add(1, Ordering::Relaxed);
        } else {
            self.all.fetch_sub(1, Ordering::Relaxed);
        }
        ok
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        let n = self.mine.load(Ordering::Relaxed);
        self.all.fetch_sub(n, Ordering::Relaxed);
    }
}

/// Sends a transfer's events; bytes are summed and sent a few times a second.
fn progress(
    id: FmId,
    transfer_id: u64,
    send: &dyn Fn(Msg),
) -> impl FnMut(telepad_core::files::transfer::Event) {
    use telepad_core::files::transfer;
    let tid = transfer_id;
    let mut pending = 0u64;
    let mut last = Instant::now();
    move |ev| {
        let event = match ev {
            transfer::Event::Bytes(n) => {
                pending += n;
                if last.elapsed() < Duration::from_millis(150) {
                    return;
                }
                last = Instant::now();
                transfer::Event::Bytes(std::mem::take(&mut pending))
            }
            other => {
                if pending > 0 {
                    send(Msg::Files(FmMsg::Progress {
                        id,
                        transfer: tid,
                        event: transfer::Event::Bytes(std::mem::take(&mut pending)),
                    }));
                }
                other
            }
        };
        send(Msg::Files(FmMsg::Progress {
            id,
            transfer: tid,
            event,
        }));
    }
}

/// Text that is nothing but paths of existing files of this computer ("Copy
/// as path" puts them in quotes); otherwise none.
fn clipboard_paths(text: &str) -> Vec<String> {
    let v: Vec<String> = text
        .lines()
        .map(|l| l.trim().trim_matches('"').to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let file = |p: &String| {
        let p = std::path::Path::new(p);
        p.is_absolute() && p.symlink_metadata().is_ok()
    };
    if v.len() <= 1000 && v.iter().all(file) {
        v
    } else {
        Vec::new()
    }
}

/// The right-hand pane of a transfer: the host over SFTP, or this computer
/// for My Computer (#129).
fn open_remote(
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
) -> Result<Box<dyn telepad_core::files::transfer::Remote>, String> {
    use telepad_core::files::{sftp::Sftp, transfer::ThisComputer};
    if host.is_local() {
        return Ok(Box::new(ThisComputer));
    }
    Ok(Box::new(Sftp::connect(ssh, host)?))
}

type OpDoneResult = Result<(telepad_core::files::ops::Report, Option<String>), String>;

enum FmOpOut {
    Done(OpDoneResult),
    Undone(telepad_core::files::ops::Report),
    Measured(Result<Vec<telepad_core::files::ops::Measure>, String>),
}

struct DbWorker {
    jobs: Sender<DbJob>,
    cancel: CancelSlot,
    /// Cancel of a dump / Run SQL file (#244): stop between statements.
    stop: Arc<AtomicBool>,
}

impl Runtime {
    /// Open the database and start the collector; reports through `state`.
    pub fn start(
        win: Arc<dyn Window>,
        state: &mut State,
        cli_config: Option<&str>,
        cli_db: Option<&str>,
        cli_prefs: Option<&str>,
        cli_history: Option<&str>,
        cli_update_db: Option<&str>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut rt = Self {
            win,
            ws: None,
            ssh: None,
            collector: None,
            tx,
            rx,
            db: HashMap::new(),
            files: HashMap::new(),
            prefs: None,
            history: None,
            strategy: None,
            permission_notes: Vec::new(),
            paths: None,
            sec_slots: Arc::new((Mutex::new(SEC_JOBS), std::sync::Condvar::new())),
            sec_cancel: Arc::new(Mutex::new(Default::default())),
            ran: 0,
            vault: Arc::new(vault::OsVault),
        };
        match open_workspace(cli_config, cli_db) {
            Ok(ws) => {
                let ssh = ws.settings();
                rt.paths = Some(telepad_core::config_bundle::Paths::for_db(
                    ws.store.path(),
                    &ws.ssh_config,
                    cli_config,
                    cli_prefs,
                    cli_history,
                    cli_update_db,
                ));
                let repaint = rt.win.clone();
                rt.collector = Some(Collector::start(
                    ssh.clone(),
                    WORKERS,
                    Arc::new(move || repaint.repaint()),
                ));
                let started = Msg::Started {
                    db_path: ws.store.path().to_path_buf(),
                    ssh_config_path: ws.ssh_config.clone(),
                    imported_from: ws.imported_from.clone(),
                    update_config: ws.store.update_config().map_err(|e| e.to_string()),
                    ui_prefs: ws.store.ui_prefs().unwrap_or_default(),
                    prefs: rt.open_prefs(ws.store.path(), cli_prefs, &ws.store),
                    strategy: rt.open_strategy(ws.store.path(), cli_update_db),
                };
                let newer_schema = ws.store.newer_schema();
                let history_error = rt.open_history(ws.store.path(), cli_history).err();
                // Database files others can read (#110): said once, not fatal.
                let mut notes: Vec<String> = ws
                    .store
                    .permission_warning()
                    .map(str::to_string)
                    .into_iter()
                    .collect();
                notes.append(&mut rt.permission_notes);
                rt.ssh = Some(ssh);
                rt.ws = Some(ws);
                rt.dispatch(state, started);
                if let Some(v) = newer_schema {
                    rt.dispatch(state, Msg::NewerDb(v));
                }
                if let Some(e) = history_error {
                    rt.dispatch(state, Msg::Notice(format!("History is not kept: {e}")));
                }
                for n in notes {
                    rt.dispatch(state, Msg::Notice(n));
                }
                if let Ok(alias) = std::env::var("TELEPAD_SELECT") {
                    rt.dispatch(state, Msg::SelectAlias(alias));
                }
            }
            Err(telepad_core::OpenError::NewerSchema(n)) => rt.dispatch(state, Msg::FatalNewer(n)),
            Err(telepad_core::OpenError::Other(e)) => rt.dispatch(state, Msg::Fatal(e)),
        }
        rt
    }

    /// Feed background results and the frame tick into `update`.
    ///
    /// Whether the model may have changed: something arrived, the number of
    /// hosts being read changed, or the tick started work. A tick that did
    /// none of these leaves the window as it was (#296).
    pub fn frame(&mut self, state: &mut State) -> bool {
        let mut incoming = Vec::new();
        if let Some((_, rx)) = &self.collector {
            incoming.extend(rx.try_iter().map(Msg::Collected));
        }
        incoming.extend(self.rx.try_iter());
        let arrived = !incoming.is_empty();
        for msg in incoming {
            self.dispatch(state, msg);
        }
        let busy = self.collector.as_ref().map_or(0, |(c, _)| c.busy());
        let (before, ran) = (state.model.busy, self.ran);
        self.dispatch(state, Msg::Tick { busy });
        arrived || before != busy || self.ran != ran
    }

    /// Run `msg` through `update`, then its effects, then the messages those
    /// produce, until nothing is left.
    pub fn dispatch(&mut self, state: &mut State, msg: Msg) {
        let mut queue = VecDeque::from([msg]);
        while let Some(msg) = queue.pop_front() {
            for effect in telepad_app::update(state, msg, Instant::now()) {
                if let Some(next) = self.run(effect) {
                    queue.push_back(next);
                }
            }
        }
    }

    fn run(&mut self, effect: Effect) -> Option<Msg> {
        self.ran += 1;
        match effect {
            Effect::LoadHosts => {
                let ws = self.ws.as_ref()?;
                let ssh_config_error = ws
                    .sync_ssh_config()
                    .err()
                    .map(|e| format!("Cannot write {}: {e}", ws.ssh_config.display()));
                // Groups and clusters come with the hosts (#144, #145).
                let sets = telepad_core::config::SetKind::ALL
                    .iter()
                    .map(|&k| ws.store.sets(k).map(|v| (k, v)))
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string());
                let _ = self
                    .tx
                    .send(Msg::Sets(telepad_app::sets::StMsg::Loaded(sets)));
                // Registered Portainers come with the hosts (#171).
                let _ = self
                    .tx
                    .send(Msg::Portainer(telepad_app::portainer::PtMsg::Loaded(
                        ws.store.portainers().map_err(|e| e.to_string()),
                    )));
                // Remote Desktop settings come with the hosts (#102).
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                Some(Msg::HostsLoaded {
                    hosts: ws.store.hosts().map_err(|e| e.to_string()),
                    ssh_config_error,
                })
            }
            Effect::Collect(hosts) => {
                if let Some((c, _)) = &self.collector {
                    c.enqueue(hosts);
                }
                None
            }
            Effect::SaveHost(entry) => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostSaved(
                    ws.store
                        .save_host(&entry)
                        .map(|id| (id, entry.alias.clone()))
                        .map_err(|e| e.to_string()),
                ))
            }
            Effect::DeleteHost { id, alias } => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostDeleted {
                    id,
                    alias,
                    result: ws.store.delete_host(id).map_err(|e| e.to_string()),
                })
            }
            Effect::PickImportFile => {
                let path = rfd::FileDialog::new()
                    .set_title("Import hosts (OpenSSH config or JSON host list)")
                    .add_filter("All files", &["*"])
                    .add_filter("JSON", &["json"])
                    .pick_file()?;
                Some(read_import(path))
            }
            Effect::Sets(e) => {
                use telepad_app::sets::{StEffect, StMsg};
                let ws = self.ws.as_mut()?;
                let r = match e {
                    StEffect::Save { kind, old, set } => {
                        ws.store.save_set(kind, old.as_deref(), &set)
                    }
                    StEffect::Delete { kind, name } => ws.store.delete_set(kind, &name),
                    StEffect::Order { kind, names } => ws.store.order_sets(kind, &names),
                    StEffect::Assign { kind, ids, name } => ws.store.assign_set(kind, &ids, &name),
                };
                // The generated ssh config carries the names as comments.
                let r = r
                    .map_err(|e| e.to_string())
                    .and_then(|()| ws.sync_ssh_config());
                Some(Msg::Sets(StMsg::Saved(r)))
            }
            Effect::Portainer(e) => self.run_portainer(e),
            Effect::Config(e) => self.run_config(e),
            Effect::Security(e) => self.run_security(e),
            Effect::SaveOrder(ids) => {
                let ws = self.ws.as_mut()?;
                let saved = ws.store.save_order(&ids).map_err(|e| e.to_string());
                Some(Msg::OrderSaved(saved.and_then(|()| ws.sync_ssh_config())))
            }
            Effect::ReadClipboard => Some(Msg::ClipboardRead(
                arboard::Clipboard::new()
                    .and_then(|mut c| c.get_text())
                    .map_err(|e| e.to_string()),
            )),
            Effect::ReadUserSshConfig => {
                Some(read_import(telepad_core::expand_home("~/.ssh/config")))
            }
            Effect::PreviewImport { inventory, mode } => Some(Msg::ImportPreviewed(
                self.with_store(|s| s.preview_import(&inventory, mode)),
            )),
            Effect::ApplyImport { inventory, mode } => {
                let ws = self.ws.as_mut()?;
                Some(Msg::Imported(
                    ws.store.import(&inventory, mode).map_err(|e| e.to_string()),
                ))
            }
            Effect::PickExportFile => {
                let ws = self.ws.as_ref()?;
                let path = rfd::FileDialog::new()
                    .set_title("Export hosts")
                    .set_file_name("telepad-hosts.json")
                    .add_filter("JSON (re-importable, keeps everything)", &["json"])
                    .add_filter("OpenSSH config", &["config", "conf", "txt"])
                    .save_file()?;
                Some(Msg::Exported(export(ws, &path).map(|n| (n, path))))
            }
            Effect::PickKeyFile(current) => {
                // Start where keys live: ~/.ssh is hidden on macOS/Linux, so a
                // dialog opened in the home folder would not show it.
                let current = telepad_core::expand_home(current.trim());
                let start = current
                    .parent()
                    .filter(|d| !current.as_os_str().is_empty() && d.is_dir())
                    .map(Path::to_path_buf)
                    .or_else(|| Some(telepad_core::expand_home("~/.ssh")).filter(|d| d.is_dir()));
                let mut dialog = rfd::FileDialog::new().set_title("Private key");
                if let Some(dir) = start {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_file().map(Msg::KeyPicked)
            }
            Effect::FindKeys => Some(Msg::KeysFound(telepad_core::find_ssh_keys())),
            Effect::OpenSsh(h) => {
                let s = self.ssh.as_ref()?;
                let text = match platform::open_terminal(&s.ssh_program, &s.args(&h, false)) {
                    Ok(()) => format!("Opened SSH session to {}", h.alias),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::OpenRdp(h) => {
                let host = if h.hostname.is_empty() {
                    &h.alias
                } else {
                    &h.hostname
                };
                // RDP-only hosts keep their RDP port in `port`.
                let port = if h.access == telepad_core::config::Access::Rdp {
                    h.port
                } else {
                    3389
                };
                let saved = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.rdp_all().ok())
                    .and_then(|mut m| m.remove(&h.alias));
                let text = match saved {
                    Some(r) => match platform::open_rdp_with(&r, host, port, &h.alias) {
                        Ok(not) if not.is_empty() => {
                            format!("Opened Remote Desktop to {} with its settings", h.alias)
                        }
                        Ok(not) => format!(
                            "Opened Remote Desktop to {}; not available in this client: {}",
                            h.alias,
                            not.join(", ")
                        ),
                        Err(e) => e,
                    },
                    None => match platform::open_rdp(host, port) {
                        Ok(()) => format!("Opened Remote Desktop to {}", h.alias),
                        Err(e) => e,
                    },
                };
                Some(Msg::Notice(text))
            }
            Effect::SaveRdp { alias, settings } => {
                let ws = self.ws.as_ref()?;
                let r = ws
                    .store
                    .set_rdp(&alias, settings.as_ref())
                    .map_err(|e| e.to_string());
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                Some(Msg::RdpSaved(r))
            }
            // Windows Credential Manager, off the UI thread (#299).
            Effect::RdpCredCheck { address } => {
                let v = self.vault.clone();
                self.background(move || Msg::RdpCredState {
                    saved: v.rdp_saved(&address),
                    address,
                    result: Ok(String::new()),
                });
                None
            }
            Effect::RdpCredSave {
                address,
                user,
                password,
            } => {
                let v = self.vault.clone();
                self.background(move || {
                    let r = v
                        .rdp_save(&address, &user, password.expose())
                        .map(|()| format!("Saved in Windows Credential Manager for {user}"));
                    Msg::RdpCredState {
                        saved: v.rdp_saved(&address),
                        address,
                        result: r,
                    }
                });
                None
            }
            Effect::RdpCredForget { address } => {
                let v = self.vault.clone();
                self.background(move || {
                    let r = v
                        .rdp_forget(&address)
                        .map(|()| "Removed from Windows Credential Manager".to_string());
                    Msg::RdpCredState {
                        saved: v.rdp_saved(&address),
                        address,
                        result: r,
                    }
                });
                None
            }
            Effect::PickRdpFile => {
                let path = rfd::FileDialog::new()
                    .set_title("Remote Desktop file")
                    .add_filter("Remote Desktop", &["rdp"])
                    .pick_file()?;
                let r = std::fs::metadata(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|m| {
                        if m.len() > 1 << 20 {
                            Err("too large for a .rdp file".to_string())
                        } else {
                            std::fs::read(&path).map_err(|e| e.to_string())
                        }
                    })
                    .map(|b| {
                        telepad_core::rdp::RdpSettings::parse(&telepad_core::rdp::decode_file(&b))
                    })
                    .map_err(|e| format!("Cannot read {}: {e}", path.display()));
                Some(Msg::RdpPicked(r))
            }
            Effect::ExportRdp { alias, text } => {
                let path = rfd::FileDialog::new()
                    .set_title("Save Remote Desktop file")
                    .set_file_name(format!("{alias}.rdp"))
                    .add_filter("Remote Desktop", &["rdp"])
                    .save_file()?;
                Some(Msg::Notice(
                    match std::fs::write(&path, telepad_core::rdp::encode_file(&text)) {
                        Ok(()) => format!("Saved {}", path.display()),
                        Err(e) => format!("Cannot write {}: {e}", path.display()),
                    },
                ))
            }
            Effect::OpenBmcSetup(h) => {
                let s = self.ssh.as_ref()?;
                let args = collector::bmc_setup_args(s, &h);
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened BMC setup for {}: press Enter there, type your sudo password, then Refresh",
                        h.alias
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::OpenDockerAction(h, plan) => {
                let s = self.ssh.as_ref()?;
                let args = collector::docker_action_args(s, &h, &plan);
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened a terminal on {}: {} — runs after you confirm there",
                        h.alias,
                        plan.display()
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::FetchRunInfo(h, c) => {
                let s = self.ssh.clone()?;
                self.background(move || Msg::RunInfoLoaded(collector::fetch_run_info(&s, &h, &c)));
                None
            }
            Effect::CopySshCommand(h) => {
                let s = self.ssh.as_ref()?;
                self.win
                    .copy_text(platform::command_line(&s.ssh_program, &s.args(&h, false)));
                Some(Msg::Notice("SSH command copied to clipboard".into()))
            }
            Effect::CheckUpdate(cfg) => {
                self.background(move || Msg::UpdateChecked(Updater::new(cfg).check()));
                None
            }
            Effect::InstallUpdate(check) => {
                self.background(move || Msg::UpdateInstalled(update::install(&check)));
                None
            }
            Effect::SaveUpdateConfig(cfg) => Some(Msg::UpdateSettingsSaved(
                self.with_store(|s| s.set_update_config(&cfg)).map(|()| cfg),
            )),
            Effect::SavePrefs(p) => match &self.prefs {
                Some((w, _)) if w.send(p).is_ok() => None,
                _ => Some(Msg::PrefsSaved(Err("preference.db is not open".into()))),
            },
            Effect::SaveStrategy(s) => self.strategy_send(StrategyCmd::Save(s)),
            Effect::SaveFacts(f) => self.strategy_send(StrategyCmd::Facts(Box::new(f))),
            Effect::PruneFacts(keep) => self.strategy_send(StrategyCmd::Prune(keep)),
            Effect::SaveHostPaused { alias, paused } => {
                self.strategy_send(StrategyCmd::HostPaused(alias, paused))
            }
            Effect::Ping(hosts) => {
                self.background(move || Msg::Pinged(ping_all(&hosts)));
                None
            }
            Effect::SaveUiPrefs(p) => {
                Some(Msg::UiPrefsSaved(self.with_store(|s| s.set_ui_prefs(&p))))
            }
            Effect::ListKeys(hosts) => {
                let s = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    authorized_keys::list_all(&s, &hosts, WORKERS, |alias, result| {
                        let _ = tx.send(Msg::AkListed { alias, result });
                        win.repaint();
                    });
                });
                None
            }
            Effect::ApplyKey {
                action,
                key,
                hosts,
                group,
            } => {
                let s = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    authorized_keys::apply_all(
                        &s,
                        &hosts,
                        action,
                        &key,
                        group.as_deref(),
                        WORKERS,
                        |alias, outcome| {
                            let _ = tx.send(Msg::KeyResult { alias, outcome });
                            win.repaint();
                        },
                    );
                });
                None
            }
            Effect::Db(e) => self.run_db(e),
            Effect::HostSync(e) => self.run_hostsync(e),
            Effect::MyKeys(e) => self.run_mykeys(e),
            Effect::Files(e) => self.run_files(e),
            Effect::Logins(e) => self.run_logins(e),
            Effect::CollectLocal { slow } => {
                self.background(move || {
                    let start = Instant::now();
                    let result = telepad_core::local::collect(slow).map(Box::new);
                    Msg::LocalCollected {
                        result,
                        elapsed: start.elapsed(),
                        slow,
                    }
                });
                None
            }
            Effect::OpenLocalTerminal => {
                Some(Msg::Notice(match telepad_core::local::open_terminal() {
                    Ok(()) => "Opened a terminal on this computer".into(),
                    Err(e) => e,
                }))
            }
            Effect::CopyText { text, notice } => {
                self.win.copy_text(text);
                Some(Msg::Notice(notice))
            }
            Effect::ExportTable { data, format } => {
                use telepad_core::table_export::{self as te};
                let now = unix_now();
                let path = rfd::FileDialog::new()
                    .set_title(format!("Export {} as {}", data.title, format.title()))
                    .set_file_name(te::file_name(&data.title, now, format))
                    .add_filter(format.title(), &[format.ext()])
                    .save_file()?;
                let fonts = self.win.pdf_fonts();
                self.background(move || {
                    let generated = format!("Telepad · {} UTC", history::format_utc(now));
                    let refs: Vec<&[u8]> = fonts.iter().map(|f| f.as_ref()).collect();
                    let r = te::render(&data, format, &refs, &generated)
                        .and_then(|b| te::write(&path, &b))
                        .map(|()| (data.rows.len(), path));
                    Msg::Table(telepad_app::grid::TableMsg::Exported(r))
                });
                None
            }
            Effect::OpenUrl(url) => platform::open_url(&url).err().map(Msg::Notice),
            Effect::OpenFolder(dir) => platform::open_folder(&dir).err().map(Msg::Notice),
            Effect::Relaunch => match relaunch() {
                Ok(()) => {
                    self.win.close();
                    None
                }
                Err(e) => Some(Msg::Notice(e)),
            },
        }
    }

    /// Close every database connection and its SSH tunnel (app exit).
    /// Open `preference.db`, bring in the old `ui_workspace` layout once,
    /// read the workspaces and start its writer thread.
    fn open_prefs(
        &mut self,
        db: &Path,
        cli: Option<&str>,
        store: &store::Store,
    ) -> Result<WorkspacePrefs, String> {
        let path = prefs::prefs_path(db, cli);
        let p = Prefs::open(&path).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(p.permission_warning().map(str::to_string));
        let legacy = store.ui_prefs().map(|u| u.workspace).unwrap_or_default();
        p.import_legacy(&legacy).map_err(|e| e.to_string())?;
        let loaded = p.load().map_err(|e| e.to_string())?;
        let (wtx, wrx) = mpsc::channel::<WorkspacePrefs>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            while let Ok(mut next) = wrx.recv() {
                // Only the newest state matters.
                while let Ok(newer) = wrx.try_recv() {
                    next = newer;
                }
                if let Err(e) = p.save(&next) {
                    let _ = tx.send(Msg::PrefsSaved(Err(e.to_string())));
                    win.repaint();
                }
            }
        });
        self.prefs = Some((wtx, handle));
        Ok(loaded)
    }

    /// Open `update.db` (#122), read the strategy and the last known facts,
    /// and start its writer thread.
    fn open_strategy(&mut self, db: &Path, cli: Option<&str>) -> Result<strategy::Loaded, String> {
        let path = strategy::strategy_path(db, cli);
        let u = UpdateDb::open(&path).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(u.permission_warning().map(str::to_string));
        let loaded = u.load(unix_now()).map_err(|e| e.to_string())?;
        let (stx, srx) = mpsc::channel::<StrategyCmd>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            let mut failed = false;
            while let Ok(cmd) = srx.recv() {
                let r = match cmd {
                    StrategyCmd::Save(s) => u.save_strategy(&s),
                    StrategyCmd::Facts(f) => u.save_facts(&f, unix_now()),
                    StrategyCmd::Prune(keep) => u.prune(&keep),
                    StrategyCmd::HostPaused(alias, paused) => u.set_host_paused(&alias, paused),
                    StrategyCmd::Approve(alias, items) => u.approve(&alias, &items, unix_now()),
                    StrategyCmd::SecJob(alias, kind, json) => {
                        u.save_job(&alias, &kind, &json, unix_now())
                    }
                    StrategyCmd::SecRename(old, new) => u.rename_security(&old, &new),
                };
                // Said once: the same problem would repeat on every collection.
                if let Err(e) = r
                    && !failed
                {
                    failed = true;
                    let _ = tx.send(Msg::Notice(format!("Cannot write update.db: {e}")));
                    win.repaint();
                }
            }
        });
        self.strategy = Some((stx, handle));
        Ok(loaded)
    }

    fn strategy_send(&self, cmd: StrategyCmd) -> Option<Msg> {
        let (tx, _) = self.strategy.as_ref()?;
        tx.send(cmd)
            .err()
            .map(|_| Msg::Notice("update.db is not open".into()))
    }

    /// On exit: wait until the `update.db` thread wrote everything sent to it.
    pub fn flush_strategy(&mut self) {
        if let Some((tx, handle)) = self.strategy.take() {
            drop(tx);
            let _ = handle.join();
        }
    }

    /// Open `history.db` (trimmed to 90 days / 50 000 entries) and start
    /// its thread.
    fn open_history(&mut self, db: &Path, cli: Option<&str>) -> Result<(), String> {
        let path = history::history_path(db, cli);
        let h = history::History::open(&path, unix_now()).map_err(|e| match e {
            store::StoreError::NewerSchema(n) => n.explanation(),
            other => format!("{}: {other}", path.display()),
        })?;
        self.permission_notes
            .extend(h.permission_warning().map(str::to_string));
        let (htx, hrx) = mpsc::channel::<HistCmd>();
        let (tx, win) = (self.tx.clone(), self.win.clone());
        let handle = thread::spawn(move || {
            let mut failed = false;
            while let Ok(cmd) = hrx.recv() {
                match cmd {
                    HistCmd::Add(e) => {
                        if let Err(e) = h.add(&e, unix_now())
                            && !failed
                        {
                            failed = true;
                            let _ = tx.send(Msg::Notice(format!("Cannot write the history: {e}")));
                            win.repaint();
                        }
                    }
                    HistCmd::Load(scope, reply) => {
                        let result = h
                            .list(&scope, history::LOAD_LIMIT)
                            .map_err(|e| e.to_string());
                        let msg = match reply {
                            HistReply::Files(id) => Msg::Files(FmMsg::HistoryLoaded { id, result }),
                            HistReply::Db(id) => Msg::Db(DbMsg::LogLoaded { id, result }),
                        };
                        let _ = tx.send(msg);
                        win.repaint();
                    }
                    HistCmd::Clear(scope) => {
                        if let Err(e) = h.clear(&scope) {
                            let _ = tx.send(Msg::Notice(format!("Cannot clear the history: {e}")));
                            win.repaint();
                        }
                    }
                }
            }
        });
        self.history = Some((htx, handle));
        Ok(())
    }

    fn history_send(&self, cmd: HistCmd) -> Option<Msg> {
        let (tx, _) = self.history.as_ref()?;
        let _ = tx.send(cmd);
        None
    }

    /// Ask for a window's history; without `history.db` the window says so.
    fn history_load(&self, scope: history::Scope, reply: HistReply) -> Option<Msg> {
        if self.history.is_some() {
            return self.history_send(HistCmd::Load(scope, reply));
        }
        let result = Err("history.db is not open".to_string());
        Some(match reply {
            HistReply::Files(id) => Msg::Files(FmMsg::HistoryLoaded { id, result }),
            HistReply::Db(id) => Msg::Db(DbMsg::LogLoaded { id, result }),
        })
    }

    /// Save history entries as CSV where the user says (native dialog).
    fn history_export(entries: &[history::Entry], name: &str) -> Option<Msg> {
        let path = rfd::FileDialog::new()
            .set_title("Export history")
            .set_file_name(name)
            .add_filter("CSV", &["csv"])
            .save_file()?;
        Some(Msg::Notice(
            match std::fs::write(&path, history::to_csv(entries)) {
                Ok(()) => format!("{} entries written to {}", entries.len(), path.display()),
                Err(e) => format!("Cannot write {}: {e}", path.display()),
            },
        ))
    }

    /// My keys tab (#101): scan, ssh-keygen and conversions run on a thread;
    /// the save / open dialogs here (modal by nature).
    fn run_mykeys(&mut self, e: telepad_app::mykeys::MkEffect) -> Option<Msg> {
        use telepad_app::mykeys::{MkEffect, MkMsg};
        use telepad_core::local_keys;
        let send = |tx: Sender<Msg>, win: Arc<dyn Window>, m: MkMsg| {
            let _ = tx.send(Msg::MyKeys(m));
            win.repaint();
        };
        match e {
            MkEffect::Scan { extra } => {
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let dir = telepad_core::expand_home("~/.ssh");
                    let extra: Vec<std::path::PathBuf> = extra
                        .iter()
                        .map(|f| telepad_core::expand_home(f.trim()))
                        .collect();
                    let keys = local_keys::scan(&dir, &extra);
                    send(
                        tx,
                        win,
                        MkMsg::Loaded {
                            dir,
                            user_host: telepad_core::platform::user_at_host(),
                            result: Ok(keys),
                        },
                    );
                });
                None
            }
            MkEffect::Generate {
                kind,
                path,
                comment,
                pass,
            } => {
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let r = local_keys::generate(kind, &path, &comment, pass.expose());
                    if let Ok((_, Some(w))) = &r {
                        let _ = tx.send(Msg::Notice(format!(
                            "Key created, but its permissions could not be narrowed: {w}"
                        )));
                    }
                    send(tx, win, MkMsg::Generated(r.map(|(p, _)| p)));
                });
                None
            }
            MkEffect::Convert {
                source,
                pass_in,
                target,
                pass_out,
                suggest,
                user_id,
            } => {
                let mut dialog =
                    rfd::FileDialog::new().set_title(format!("Save as {}", target.label()));
                if let Some(dir) = suggest.parent().filter(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(name) = suggest.file_name() {
                    dialog = dialog.set_file_name(name.to_string_lossy());
                }
                let Some(dest) = dialog.save_file() else {
                    return Some(Msg::MyKeys(MkMsg::Converted(Err("Not saved".into()))));
                };
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let r = local_keys::convert_file(
                        &source,
                        pass_in.expose(),
                        target,
                        pass_out.expose(),
                        &dest,
                        &user_id,
                    );
                    send(tx, win, MkMsg::Converted(r));
                });
                None
            }
            MkEffect::PickImport { dir } => {
                let mut dialog = rfd::FileDialog::new().set_title("Import a key file");
                if dir.is_dir() {
                    dialog = dialog.set_directory(&dir);
                }
                let path = dialog.pick_file()?;
                Some(Msg::MyKeys(MkMsg::Picked(Some(local_keys::inspect(&path)))))
            }
            MkEffect::CopyText(text) => {
                if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    return Some(Msg::Notice(format!("Could not copy: {e}")));
                }
                Some(Msg::Notice("Public key copied".into()))
            }
            MkEffect::OpenFolder(path) => telepad_core::platform::open_folder(&path)
                .err()
                .map(Msg::Notice),
        }
    }

    /// On exit: wait until the history thread wrote everything sent to it.
    pub fn flush_history(&mut self) {
        if let Some((tx, handle)) = self.history.take() {
            drop(tx);
            let _ = handle.join();
        }
    }

    /// On exit: write workspaces that are still waiting for the autosave,
    /// and wait for the writer.
    pub fn flush_prefs(&mut self, m: &telepad_app::Model) {
        if let Some((w, handle)) = self.prefs.take() {
            if m.prefs_dirty && m.prefs_ok {
                let _ = w.send(m.wss.clone());
            }
            drop(w);
            let _ = handle.join();
        }
    }

    pub fn shutdown(&mut self) {
        for (_, w) in self.db.drain() {
            cancel(&w.cancel);
        }
        for (_, w) in self.files.drain() {
            w.stop.store(true, Ordering::Relaxed);
            for c in w.cancels.values().chain(w.archive.iter()) {
                c.store(true, Ordering::Relaxed);
            }
        }
        // Archives copied from hosts (#258).
        if let Some(dir) = archive_dir(0).parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
        tunnel::close_all();
    }

    fn run_files(&mut self, e: FmEffect) -> Option<Msg> {
        use telepad_core::files::{
            self as cf, between, fallback, rsync as crsync, sftp::Sftp, transfer,
        };
        let fm = |m: FmMsg| Msg::Files(m);
        match e {
            FmEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            FmEffect::LoadHistory { id, alias } => {
                self.history_load(history::Scope::Files(alias), HistReply::Files(id))
            }
            FmEffect::ClearHistory { alias } => {
                self.history_send(HistCmd::Clear(history::Scope::Files(alias)))
            }
            FmEffect::ExportHistory(entries) => {
                Self::history_export(&entries, "telepad-file-history.csv")
            }
            FmEffect::Preview {
                id,
                seq,
                side,
                path,
                name,
                is_dir,
                limit,
            } => {
                let ssh = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let w = self.files.get_mut(&id)?;
                let local = side == Side::Local || w.host.is_local();
                let host = w.host.clone();
                let pw = w.preview.get_or_insert_with(|| {
                    let (jobs, inbox) = mpsc::channel::<PreviewJob>();
                    let latest = Arc::new(std::sync::atomic::AtomicU64::new(0));
                    let l2 = latest.clone();
                    thread::spawn(move || {
                        let mut sftp = None;
                        for job in inbox {
                            if l2.load(Ordering::Relaxed) != job.seq {
                                continue;
                            }
                            let Some(r) = preview_job(&job, &mut sftp, &ssh, &host, &l2) else {
                                continue;
                            };
                            if l2.load(Ordering::Relaxed) != job.seq {
                                continue;
                            }
                            let _ = tx.send(fm(FmMsg::Previewed {
                                id,
                                seq: job.seq,
                                result: r.map(Arc::new),
                            }));
                            win.repaint();
                        }
                    });
                    PreviewWorker { jobs, latest }
                });
                pw.latest.store(seq, Ordering::Relaxed);
                let job = PreviewJob {
                    seq,
                    local,
                    path,
                    name,
                    is_dir,
                    limit,
                };
                pw.jobs.send(job).err().map(|_| {
                    fm(FmMsg::Previewed {
                        id,
                        seq,
                        result: Err("Not connected — click Retry".into()),
                    })
                })
            }
            FmEffect::Search {
                id,
                seq,
                side,
                root,
                text,
            } => {
                use telepad_core::files::search::{self, Query};
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                if let Some(old) = w.search.take() {
                    old.store(true, Ordering::Relaxed);
                }
                let cancel = Arc::new(AtomicBool::new(false));
                w.search = Some(cancel.clone());
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let send = |m: FmMsg| {
                        let _ = tx.send(fm(m));
                        win.repaint();
                    };
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    let result = Query::parse(&text, now).and_then(|q| {
                        let mut found = |hits| send(FmMsg::SearchFound { id, seq, hits });
                        if local {
                            Ok(search::local(&root, &q, &cancel, &mut found))
                        } else {
                            search::remote(&ssh, &host, &root, &q, &cancel, &mut found)
                        }
                    });
                    send(FmMsg::SearchDone { id, seq, result });
                });
                None
            }
            FmEffect::Thumbs { id, items } => {
                let ssh = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let w = self.files.get_mut(&id)?;
                let host = w.host.clone();
                let t =
                    (w.thumbs).get_or_insert_with(|| ThumbWorker::start(id, ssh, host, tx, win));
                if let Ok(mut q) = t.want.0.lock() {
                    q.items = items.into();
                }
                t.want.1.notify_all();
                None
            }
            FmEffect::Sizes {
                id,
                side,
                dir,
                names,
            } => {
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.sizes);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    for name in names {
                        let path = telepad_app::files::join(local, &dir, &name);
                        let r = scan_usage(&ssh, &host, local, &path, &cancel, &mut |_| {});
                        let partial = r.as_ref().is_ok_and(|s| s.partial());
                        let result = r.map(|s| s.root.total());
                        let _ = tx.send(fm(FmMsg::SizeDone {
                            id,
                            side,
                            dir: dir.clone(),
                            name,
                            result,
                            partial,
                        }));
                        win.repaint();
                    }
                });
                None
            }
            FmEffect::Usage {
                id,
                seq,
                side,
                root,
            } => {
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.usage);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let mut progress = |items| {
                        let _ = tx.send(fm(FmMsg::UsageProgress { id, seq, items }));
                        win.repaint();
                    };
                    let result = scan_usage(&ssh, &host, local, &root, &cancel, &mut progress);
                    let _ = tx.send(fm(FmMsg::UsageDone { id, seq, result }));
                    win.repaint();
                });
                None
            }
            FmEffect::ArchiveOpen {
                id,
                side,
                path,
                size,
                then,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let send = |m: FmMsg| {
                        let _ = tx.send(fm(m));
                        win.repaint();
                    };
                    let result = (|| {
                        let copy = if local {
                            std::path::PathBuf::from(&path)
                        } else {
                            let dir = archive_dir(id);
                            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                            let n = std::fs::read_dir(&dir).map_or(0, |r| r.count());
                            let to = dir.join(format!("{n}.archive"));
                            let mut src = archive_end(&ssh, &host, false)?;
                            let mut f = std::fs::File::create(&to).map_err(|e| e.to_string())?;
                            let mut last = std::time::Instant::now();
                            src.get(&path, &mut f, &cancel, &mut |done| {
                                if last.elapsed().as_millis() > 200 {
                                    send(FmMsg::ArchiveProgress { id, side, done });
                                    last = std::time::Instant::now();
                                }
                            })?;
                            if cancel.load(Ordering::Relaxed) {
                                let _ = std::fs::remove_file(&to);
                                return Err("Cancelled".to_string());
                            }
                            let got = std::fs::metadata(&to).map_or(0, |m| m.len());
                            if got != size {
                                return Err(format!("read {got} of {size} bytes"));
                            }
                            to
                        };
                        let ix = archive::index(&copy, &cancel, &mut |_| {})?;
                        Ok((copy.display().to_string(), Arc::new(ix)))
                    })();
                    send(FmMsg::ArchiveOpened {
                        id,
                        side,
                        path,
                        then,
                        result,
                    });
                });
                None
            }
            FmEffect::ArchivePlan { id, job } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let _ = restart(&mut w.archive);
                let host = w.host.clone();
                let local = job.to == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let result = (|| {
                        let mut p = archive::plan(&job.index, &job.inside, &job.picked, local)?;
                        let mut dest = archive_end(&ssh, &host, local)?;
                        for f in &p.files {
                            let target = f
                                .rel
                                .split('/')
                                .fold(job.dest.clone(), |acc, x| dest.join(&acc, x));
                            if let Some((size, mtime)) = dest.exists(&target) {
                                p.existing.push((f.rel.clone(), size, mtime));
                            }
                        }
                        Ok(p)
                    })();
                    let _ = tx.send(fm(FmMsg::ArchivePlanned { id, result }));
                    win.repaint();
                });
                None
            }
            FmEffect::ArchiveExtract {
                id,
                job,
                plan,
                password,
                decision,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let side = job.to;
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let file = std::path::PathBuf::from(&job.local);
                    let pw = password.as_ref().map(|p| p.expose());
                    let result = (|| -> Result<_, FileError> {
                        if let Some(pw) = pw
                            && plan.encrypted
                            && !archive::password_ok(&file, &job.index, pw)?
                        {
                            return Err(FileError::WrongPassword);
                        }
                        let mut dest = archive_end(&ssh, &host, local)?;
                        let mut last = std::time::Instant::now();
                        archive::extract(
                            &file,
                            &job.index,
                            &plan,
                            pw,
                            dest.as_mut(),
                            &job.dest,
                            decision,
                            &cancel,
                            &mut |done| {
                                if last.elapsed().as_millis() > 200 {
                                    let _ = tx.send(fm(FmMsg::ArchiveProgress { id, side, done }));
                                    win.repaint();
                                    last = std::time::Instant::now();
                                }
                            },
                        )
                    })();
                    drop(password);
                    let _ = tx.send(fm(FmMsg::ArchiveDone { id, result }));
                    win.repaint();
                });
                None
            }
            FmEffect::Compress {
                id,
                side,
                dir,
                names,
                name,
                format,
            } => {
                use telepad_core::files::archive;
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.archive);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let result = (|| {
                        let mut src = archive_end(&ssh, &host, local)?;
                        let target = src.join(&dir, &name);
                        if src.exists(&target).is_some() {
                            return Err(format!("{name} already exists"));
                        }
                        let tmp = archive_dir(id);
                        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
                        let packed = tmp.join("packing.archive");
                        let out = std::fs::File::create(&packed).map_err(|e| e.to_string())?;
                        let mut last = std::time::Instant::now();
                        let mut progress = |done| {
                            if last.elapsed().as_millis() > 200 {
                                let _ = tx.send(fm(FmMsg::ArchiveProgress { id, side, done }));
                                win.repaint();
                                last = std::time::Instant::now();
                            }
                        };
                        let rep = archive::compress(
                            src.as_mut(),
                            &dir,
                            &names,
                            format,
                            out,
                            &tmp,
                            &cancel,
                            &mut progress,
                        );
                        let rep = match rep {
                            Ok(r) if !r.cancelled => r,
                            Ok(_) => {
                                let _ = std::fs::remove_file(&packed);
                                return Err("Cancelled".into());
                            }
                            Err(e) => {
                                let _ = std::fs::remove_file(&packed);
                                return Err(e);
                            }
                        };
                        // Into place through .telepad-part, never over a file.
                        let part = format!("{target}.telepad-part");
                        let mut f = std::fs::File::open(&packed).map_err(|e| e.to_string())?;
                        let put = src.put(&mut f, &part, None, &cancel, &mut |_| {});
                        drop(f);
                        let _ = std::fs::remove_file(&packed);
                        if let Err(e) = put {
                            let _ = src.remove(&part);
                            return Err(e);
                        }
                        if cancel.load(Ordering::Relaxed) || src.exists(&target).is_some() {
                            let _ = src.remove(&part);
                            return Err("Cancelled, or the name was taken meanwhile".into());
                        }
                        src.rename(&part, &target)?;
                        Ok(rep)
                    })();
                    let _ = tx.send(fm(FmMsg::Compressed {
                        id,
                        side,
                        name,
                        result,
                    }));
                    win.repaint();
                });
                None
            }
            FmEffect::ArchiveCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.archive.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::PickFolder { id, side } => {
                let dest = rfd::FileDialog::new()
                    .set_title("Extract to")
                    .pick_folder()
                    .map(|p| p.display().to_string());
                Some(fm(FmMsg::ArchivePicked { id, side, dest }))
            }
            FmEffect::UsageCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.usage.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Checksum { id, side, path } => {
                use telepad_core::files::{checksum, sftp::Sftp};
                let ssh = self.ssh.clone()?;
                let w = self.files.get_mut(&id)?;
                let cancel = restart(&mut w.checksum);
                let host = w.host.clone();
                let local = side == Side::Local || host.is_local();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let result = if local {
                        checksum::local(&path, &cancel, &mut |_| {})
                    } else {
                        checksum::remote(&ssh, &host, &path, &cancel).and_then(|r| match r {
                            Some(s) => Ok(s),
                            None => {
                                let mut c = Sftp::connect(&ssh, &host).map_err(|e| {
                                    format!(
                                        "no sha256sum / md5sum on the host and SFTP failed: {e}"
                                    )
                                })?;
                                let mut h = checksum::Hasher::default();
                                c.download(&path, &mut h, &cancel, &mut |_| {})?;
                                if cancel.load(Ordering::Relaxed) {
                                    return Err("Cancelled".into());
                                }
                                Ok(h.finish("read over SFTP"))
                            }
                        })
                    };
                    let _ = tx.send(fm(FmMsg::Checksummed { id, path, result }));
                    win.repaint();
                });
                None
            }
            FmEffect::ChecksumCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.checksum.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::SearchCancel(id) => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.search.as_ref()) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::PreviewCancel(id) => {
                if let Some(pw) = self.files.get(&id).and_then(|w| w.preview.as_ref()) {
                    pw.latest.store(0, Ordering::Relaxed);
                }
                None
            }
            FmEffect::OpenFile(path) => telepad_core::platform::open_file(Path::new(&path))
                .err()
                .map(Msg::Notice),
            FmEffect::Reveal(path) => telepad_core::platform::reveal(Path::new(&path))
                .err()
                .map(Msg::Notice),
            FmEffect::OpenFolder(path) => telepad_core::platform::open_folder(Path::new(&path))
                .err()
                .map(Msg::Notice),
            FmEffect::Connect { id, host } => {
                let ssh = self.ssh.clone()?;
                let remembered = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.files_paths(&host.alias).ok().flatten());
                // Favorites and visited folders of both sides (#249).
                for alias in [telepad_core::config::LOCAL_ALIAS, &host.alias] {
                    if let Ok(places) = self.with_store(|s| s.files_places(alias)) {
                        let _ = self.tx.send(fm(FmMsg::PlacesLoaded {
                            alias: alias.to_string(),
                            places,
                        }));
                    }
                }
                // Transfer settings of this host (#131).
                if let Some(o) = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.files_options(&host.alias).ok().flatten())
                {
                    let _ = self.tx.send(fm(FmMsg::OptionsLoaded {
                        id,
                        opts: telepad_core::files::transfer::Options::from_setting(&o),
                    }));
                }
                let (jobs, inbox) = mpsc::channel::<FileJob>();
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = self.files.insert(
                    id,
                    FileWorker {
                        jobs,
                        cancels: HashMap::new(),
                        pauses: HashMap::new(),
                        extra: Default::default(),
                        stop: stop.clone(),
                        host: host.clone(),
                        preview: None,
                        thumbs: None,
                        search: None,
                        usage: None,
                        sizes: None,
                        checksum: None,
                        archive: None,
                    },
                ) {
                    old.stop.store(true, Ordering::Relaxed);
                    for c in old.cancels.values() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
                let (tx, win) = (self.tx.clone(), self.win.clone());
                let (h2, s2) = (host.clone(), ssh.clone());
                let both_local = host.is_local();
                self.background(move || {
                    fm(FmMsg::RsyncChecked {
                        id,
                        result: if both_local {
                            Err("not used between two folders of this computer".into())
                        } else {
                            crsync::local_available()
                                .and_then(|()| crsync::remote_available(&s2, &h2))
                        },
                    })
                });
                thread::spawn(move || {
                    let send = |m: Msg| {
                        let _ = tx.send(m);
                        win.repaint();
                    };
                    let local_home = cf::local_home();
                    // SFTP first; hosts without an SFTP server get the sh / scp fallback.
                    let mut sftp = None;
                    let result = if both_local {
                        // My Computer (#129): this computer on both sides.
                        Ok((Mode::Local, local_home.clone(), remembered))
                    } else {
                        match Sftp::connect(&ssh, &host).and_then(|mut c| {
                            let home = c.realpath(".")?;
                            Ok((c, home))
                        }) {
                            Ok((c, home)) => {
                                sftp = Some(c);
                                Ok((Mode::Sftp, home, remembered))
                            }
                            Err(SftpError::NoServer) => fallback::list(&ssh, &host, "~")
                                .map(|(home, _)| (Mode::Fallback, home, remembered)),
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    let ok = result.is_ok();
                    send(fm(FmMsg::Connected {
                        id,
                        result,
                        local_home,
                    }));
                    if !ok {
                        return;
                    }
                    use telepad_core::files::{edit, text};
                    // Which computer a pane's job runs on: the right pane is
                    // this computer too for My Computer.
                    let on = |side: Side| if both_local { Side::Local } else { side };
                    for job in inbox {
                        let (side, path, browse) = match job {
                            FileJob::List(side, path) => (side, path, false),
                            FileJob::Browse(side, path) => (side, path, true),
                            FileJob::Load {
                                tab,
                                side,
                                path,
                                load,
                                charset,
                            } => {
                                let read = match (on(side), sftp.as_mut()) {
                                    (Side::Local, _) => edit::read_local(&path),
                                    (Side::Remote, Some(c)) => edit::read_remote(c, &path),
                                    (Side::Remote, None) => Err("Needs SFTP on the host".into()),
                                };
                                let result = read.and_then(|(bytes, stamp)| {
                                    text::decode_with(&bytes, charset).map(|doc| (doc, stamp))
                                });
                                send(fm(FmMsg::Editor {
                                    id,
                                    msg: EdMsg::Loaded { tab, load, result },
                                }));
                                continue;
                            }
                            FileJob::Save {
                                tab,
                                side,
                                path,
                                bytes,
                                expect,
                            } => {
                                let result = match (on(side), sftp.as_mut()) {
                                    (Side::Local, _) => edit::save_local(&path, &bytes, expect),
                                    (Side::Remote, Some(c)) => {
                                        edit::save_remote(c, &path, &bytes, expect)
                                    }
                                    (Side::Remote, None) => Err(edit::SaveError::Failed(
                                        "Needs SFTP on the host".into(),
                                    )),
                                };
                                send(fm(FmMsg::Editor {
                                    id,
                                    msg: EdMsg::Saved { tab, result },
                                }));
                                continue;
                            }
                            FileJob::Op(side, op) => {
                                let undo = matches!(op, FileOp::Undo { .. });
                                let out = match (on(side), sftp.as_mut()) {
                                    (Side::Local, _) => run_file_op(
                                        &mut telepad_core::files::ops::LocalFs,
                                        true,
                                        op,
                                        &stop,
                                    ),
                                    (Side::Remote, Some(c)) => run_file_op(c, false, op, &stop),
                                    (Side::Remote, None) => {
                                        Err("Needs SFTP on the host".to_string())
                                    }
                                };
                                send(fm(match out {
                                    Ok(FmOpOut::Measured(result)) => {
                                        FmMsg::Measured { id, side, result }
                                    }
                                    Ok(FmOpOut::Done(result)) => FmMsg::OpDone { id, side, result },
                                    Ok(FmOpOut::Undone(r)) => FmMsg::Undone { id, result: Ok(r) },
                                    Err(e) if undo => FmMsg::Undone { id, result: Err(e) },
                                    Err(e) => FmMsg::OpDone {
                                        id,
                                        side,
                                        result: Err(e),
                                    },
                                }));
                                continue;
                            }
                        };
                        let result = match on(side) {
                            Side::Local => {
                                let p =
                                    telepad_core::expand_home(path.trim()).display().to_string();
                                cf::list_local_at(&p)
                            }
                            Side::Remote => match sftp.as_mut() {
                                Some(c) => c
                                    .realpath(&path)
                                    .and_then(|abs| c.list(&abs).map(|v| (abs, v))),
                                None => fallback::list(&ssh, &host, &path),
                            },
                        };
                        if browse {
                            send(fm(FmMsg::Editor {
                                id,
                                msg: EdMsg::Browsed(result),
                            }));
                        } else {
                            let shown = result.as_ref().ok().map(|(p, _)| p.clone());
                            send(fm(FmMsg::Listed { id, side, result }));
                            // After the list, which never waits for it (#250).
                            if let Some(path) = shown {
                                let space = match (on(side), sftp.as_mut()) {
                                    (Side::Local, _) => cf::local_space(&path),
                                    (Side::Remote, c) => c.and_then(|c| c.space(&path)),
                                };
                                send(fm(FmMsg::Space {
                                    id,
                                    side,
                                    path,
                                    space,
                                }));
                            }
                        }
                    }
                });
                None
            }
            FmEffect::Browse { id, side, path } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::Browse(side, path)).err().map(|_| {
                    fm(FmMsg::Editor {
                        id,
                        msg: EdMsg::Browsed(Err("Not connected — click Retry".into())),
                    })
                }),
                None => None,
            },
            FmEffect::List { id, side, path } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::List(side, path)).err().map(|_| {
                    fm(FmMsg::Listed {
                        id,
                        side,
                        result: Err("Not connected — click Retry".into()),
                    })
                }),
                None => None,
            },
            FmEffect::Plan {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
                opts,
            } => {
                let (ssh, cancel, host) = self.transfer_setup(id, tid)?;
                self.background(move || {
                    let result = open_remote(&ssh, &host)
                        .map_err(|e| FileError::after(&cancel, e))
                        .and_then(|mut c| {
                            transfer::plan(c.as_mut(), direction, &sources, &dest, &opts, &cancel)
                        });
                    fm(FmMsg::Planned {
                        id,
                        transfer: tid,
                        result,
                    })
                });
                None
            }
            FmEffect::Run {
                id,
                transfer: tid,
                direction,
                items,
                decisions,
                opts,
            } => {
                let (ssh, cancel, host) = self.transfer_setup(id, tid)?;
                let pause = self.pause_flag(id, tid);
                let all = self.files.get(&id)?.extra.clone();
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let send = |m: Msg| {
                        let _ = tx.send(m);
                        win.repaint();
                    };
                    let mut c = match open_remote(&ssh, &host) {
                        Ok(c) => c,
                        Err(e) => {
                            send(fm(FmMsg::Finished {
                                id,
                                transfer: tid,
                                result: Err(FileError::after(&cancel, e)),
                            }));
                            return;
                        }
                    };
                    let extra = Extra {
                        all,
                        mine: Default::default(),
                    };
                    let open = || match extra.take() {
                        true => open_remote(&ssh, &host),
                        false => Err("enough connections are open".to_string()),
                    };
                    let ctl = transfer::Control {
                        cancel: &cancel,
                        pause: &pause,
                    };
                    // Copied files and the name each got (Keep both).
                    let mut copied = std::collections::BTreeMap::new();
                    let mut report = progress(id, tid, &send);
                    let counts = transfer::run_many(
                        c.as_mut(),
                        Some(&open),
                        direction,
                        &items,
                        &decisions,
                        &opts,
                        &ctl,
                        &mut |e| {
                            match &e {
                                transfer::Event::Done(i, Ok(true)) => {
                                    copied.entry(*i).or_insert_with(|| items[*i].dst.clone());
                                }
                                transfer::Event::Wrote(i, dst) => {
                                    copied.insert(*i, dst.clone());
                                }
                                _ => {}
                            }
                            report(e)
                        },
                    );
                    drop(report);
                    drop(extra);
                    if opts.verify && !cancel.load(Ordering::Relaxed) {
                        let (checked, problems) = verify_copies(
                            &ssh,
                            &host,
                            c.as_mut(),
                            direction,
                            &items,
                            &copied,
                            &opts,
                            &cancel,
                        );
                        send(fm(FmMsg::Verified {
                            id,
                            transfer: tid,
                            checked,
                            problems,
                        }));
                    }
                    let result = if cancel.load(Ordering::Relaxed) {
                        Err(FileError::Cancelled)
                    } else {
                        Ok(counts)
                    };
                    send(fm(FmMsg::Finished {
                        id,
                        transfer: tid,
                        result,
                    }));
                });
                None
            }
            FmEffect::PlanBetween {
                id,
                transfer: tid,
                from,
                to,
                job,
            } => {
                let (ssh, cancel, _) = self.transfer_setup(id, tid)?;
                self.background(move || {
                    let result = open_remote(&ssh, &from)
                        .and_then(|mut a| {
                            if job.same {
                                return between::plan(a.as_mut(), None, &job, &cancel);
                            }
                            let mut b = open_remote(&ssh, &to)?;
                            between::plan(a.as_mut(), Some(b.as_mut()), &job, &cancel)
                        })
                        .map_err(|e| FileError::after(&cancel, e));
                    fm(FmMsg::Planned {
                        id,
                        transfer: tid,
                        result,
                    })
                });
                None
            }
            FmEffect::RunBetween {
                id,
                transfer: tid,
                from,
                to,
                job,
                items,
                decisions,
            } => {
                let (ssh, cancel, _) = self.transfer_setup(id, tid)?;
                let pause = self.pause_flag(id, tid);
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let send = |m: Msg| {
                        let _ = tx.send(m);
                        win.repaint();
                    };
                    let result = open_remote(&ssh, &from)
                        .and_then(|a| open_remote(&ssh, &to).map(|b| (a, b)))
                        .map(|(mut a, mut b)| {
                            let mut report = progress(id, tid, &send);
                            between::run(
                                a.as_mut(),
                                b.as_mut(),
                                &job,
                                &items,
                                &decisions,
                                &cancel,
                                // Paused: waits here, between chunks (#256).
                                &mut |e| {
                                    report(e);
                                    while pause.load(Ordering::Relaxed)
                                        && !cancel.load(Ordering::Relaxed)
                                    {
                                        thread::sleep(Duration::from_millis(100));
                                    }
                                },
                            )
                        });
                    let result = result.and_then(|o| {
                        let counts = (o.copied, o.skipped, o.failed);
                        send(fm(FmMsg::Relocated {
                            id,
                            transfer: tid,
                            outcome: o,
                        }));
                        if cancel.load(Ordering::Relaxed) {
                            Err("Cancelled".to_string())
                        } else {
                            Ok(counts)
                        }
                    });
                    let result = result.map_err(|e| FileError::after(&cancel, e));
                    send(fm(FmMsg::Finished {
                        id,
                        transfer: tid,
                        result,
                    }));
                });
                None
            }
            FmEffect::ReadClipboard { id, side } => {
                let (mut files, mut text) = (Vec::new(), String::new());
                if let Ok(mut c) = arboard::Clipboard::new() {
                    files = c.get().file_list().unwrap_or_default();
                    text = c.get_text().unwrap_or_default();
                }
                let files: Vec<String> = if files.is_empty() {
                    clipboard_paths(&text)
                } else {
                    files.iter().map(|p| p.display().to_string()).collect()
                };
                Some(fm(FmMsg::Pasted {
                    id,
                    side,
                    files,
                    text,
                }))
            }
            FmEffect::Scp {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
            } => {
                let (ssh, cancel, host) = self.transfer_setup(id, tid)?;
                self.background(move || {
                    let (mut copied, mut failed, mut last_err) = (0, 0, None);
                    for (src, _) in &sources {
                        let r = match direction {
                            transfer::Direction::Upload => {
                                fallback::copy(&ssh, &host, true, src, &dest, &cancel)
                            }
                            transfer::Direction::Download => {
                                fallback::copy(&ssh, &host, false, &dest, src, &cancel)
                            }
                        };
                        match r {
                            Ok(()) => copied += 1,
                            Err(e) => {
                                failed += 1;
                                last_err = Some(e);
                            }
                        }
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                    let result = match (cancel.load(Ordering::Relaxed), copied, last_err) {
                        (true, _, _) => Err(FileError::Cancelled),
                        (false, 0, Some(e)) => Err(FileError::Other(e)),
                        _ => Ok((copied, 0, failed)),
                    };
                    fm(FmMsg::Finished {
                        id,
                        transfer: tid,
                        result,
                    })
                });
                None
            }
            FmEffect::Rsync {
                id,
                transfer: tid,
                direction,
                sources,
                dest,
                dry_run,
                opts,
            } => {
                let (ssh, _cancel, host) = self.transfer_setup(id, tid)?;
                self.background(move || {
                    let upload = direction == transfer::Direction::Upload;
                    let result = crsync::run(&crsync::args(
                        &ssh, &host, upload, &sources, &dest, dry_run, &opts,
                    ));
                    if dry_run {
                        fm(FmMsg::RsyncPreviewed {
                            id,
                            transfer: tid,
                            result,
                        })
                    } else {
                        fm(FmMsg::Finished {
                            id,
                            transfer: tid,
                            result: result
                                .map(|changed| (changed.len(), 0, 0))
                                .map_err(FileError::Other),
                        })
                    }
                });
                None
            }
            FmEffect::Cancel { id, transfer: tid } => {
                if let Some(c) = self.files.get(&id).and_then(|w| w.cancels.get(&tid)) {
                    c.store(true, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Pause {
                id,
                transfer: tid,
                on,
            } => {
                if let Some(p) = self.files.get(&id).and_then(|w| w.pauses.get(&tid)) {
                    p.store(on, Ordering::Relaxed);
                }
                None
            }
            FmEffect::Notify { title, body } => {
                // Only when Telepad is not the window in front.
                if !self.win.focused() {
                    thread::spawn(move || telepad_core::platform::notify(&title, &body));
                }
                None
            }
            FmEffect::Op { id, side, op } => match self.files.get(&id) {
                Some(w) => w.jobs.send(FileJob::Op(side, op)).err().map(|_| {
                    fm(FmMsg::OpDone {
                        id,
                        side,
                        result: Err("Not connected — click Retry".into()),
                    })
                }),
                None => None,
            },
            FmEffect::Load {
                id,
                tab,
                side,
                path,
                load,
                charset,
            } => self.files.get(&id).and_then(|w| {
                w.jobs
                        .send(FileJob::Load {
                            tab,
                            side,
                            path,
                            load,
                            charset,
                        })
                        .err()
                        .map(|_| {
                            fm(FmMsg::Editor {
                                id,
                                msg: EdMsg::Loaded {
                                    tab,
                                    load,
                                    result: Err(
                                        "Not connected — click Retry in the file window".into()
                                    ),
                                },
                            })
                        })
            }),
            FmEffect::Save {
                id,
                tab,
                side,
                path,
                bytes,
                expect,
            } => self.files.get(&id).and_then(|w| {
                w.jobs
                    .send(FileJob::Save {
                        tab,
                        side,
                        path,
                        bytes,
                        expect,
                    })
                    .err()
                    .map(|_| {
                        fm(FmMsg::Editor {
                            id,
                            msg: EdMsg::Saved {
                                tab,
                                result: Err(telepad_core::files::edit::SaveError::Failed(
                                    "Not connected — click Retry in the file window".into(),
                                )),
                            },
                        })
                    })
            }),
            FmEffect::CopyText(text) => {
                let n = text.lines().count();
                // Straight to the OS clipboard, whatever the window does.
                if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    return Some(Msg::Notice(format!("Could not copy: {e}")));
                }
                Some(Msg::Notice(if n > 1 {
                    format!("{n} paths copied to clipboard")
                } else {
                    "Path copied to clipboard".into()
                }))
            }
            FmEffect::Close(id) => {
                if let Some(w) = self.files.remove(&id) {
                    if let Some(c) = &w.archive {
                        c.store(true, Ordering::Relaxed);
                    }
                    let dir = archive_dir(id);
                    // After the worker saw the cancel.
                    thread::spawn(move || {
                        thread::sleep(std::time::Duration::from_secs(2));
                        let _ = std::fs::remove_dir_all(dir);
                    });
                    w.stop.store(true, Ordering::Relaxed);
                    for c in w.cancels.values() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
                None
            }
            FmEffect::SavePaths {
                alias,
                local,
                remote,
            } => self
                .with_store(|s| s.set_files_paths(&alias, &local, &remote))
                .err()
                .map(Msg::Notice),
            FmEffect::SavePlaces { alias, places } => self
                .with_store(|s| s.set_files_places(&alias, &places))
                .err()
                .map(Msg::Notice),
            FmEffect::SaveOptions { alias, opts } => self
                .with_store(|s| s.set_files_options(&alias, &opts.to_setting()))
                .err()
                .map(Msg::Notice),
            FmEffect::SyncPlan {
                id,
                left,
                right,
                req,
                opts,
            } => {
                let ssh = self.ssh.clone()?;
                let host = self.files.get(&id)?.host.clone();
                self.background(move || {
                    let never = AtomicBool::new(false);
                    let result = open_remote(&ssh, &host).and_then(|mut c| {
                        telepad_core::files::compare::sync_plan(
                            c.as_mut(),
                            &left,
                            &right,
                            req,
                            &opts,
                            &never,
                        )
                    });
                    fm(FmMsg::SyncPlanned { id, result })
                });
                None
            }
        }
    }

    /// ssh settings, a cancel flag and the host for one transfer.
    fn transfer_setup(
        &mut self,
        id: FmId,
        tid: u64,
    ) -> Option<(
        SshSettings,
        Arc<AtomicBool>,
        telepad_core::config::HostEntry,
    )> {
        let ssh = self.ssh.clone()?;
        let w = self.files.get_mut(&id)?;
        let flag = w
            .cancels
            .entry(tid)
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone();
        Some((ssh, flag, w.host.clone()))
    }

    /// The pause flag of a transfer (#256), clear when it starts.
    fn pause_flag(&mut self, id: FmId, tid: u64) -> Arc<AtomicBool> {
        let p = Arc::new(AtomicBool::new(false));
        if let Some(w) = self.files.get_mut(&id) {
            w.pauses.insert(tid, p.clone());
        }
        p
    }

    fn run_hostsync(&mut self, e: HsEffect) -> Option<Msg> {
        use telepad_core::hostsync;
        let msg = |m: HsMsg| Some(Msg::HostSync(m));
        match e {
            HsEffect::Load { path, remember } => {
                let ws = self.ws.as_ref()?;
                let raw = path
                    .or_else(|| ws.store.host_sync_path().ok().flatten())
                    .unwrap_or_else(|| "~/.ssh/config".into());
                let mut p = telepad_core::expand_home(raw.trim());
                if p.is_dir() {
                    p = p.join("config");
                }
                if remember {
                    let _ = ws.store.set_host_sync_path(&p.display().to_string());
                }
                msg(HsMsg::Loaded {
                    path: p.display().to_string(),
                    result: hostsync::read(&p),
                })
            }
            HsEffect::Pick { folder } => {
                let mut dialog = rfd::FileDialog::new().set_title(if folder {
                    "Folder with an OpenSSH config file"
                } else {
                    "OpenSSH config file"
                });
                let ssh = telepad_core::expand_home("~/.ssh");
                if ssh.is_dir() {
                    dialog = dialog.set_directory(ssh);
                }
                let picked = if folder {
                    dialog.pick_folder()
                } else {
                    dialog.pick_file()
                }?;
                msg(HsMsg::Picked(picked.display().to_string()))
            }
            HsEffect::Apply {
                path,
                expected,
                config_text,
                upserts,
                deletes,
            } => {
                let ws = self.ws.as_ref()?;
                let mut done = Vec::new();
                if let Some(text) = config_text {
                    match hostsync::write(Path::new(&path), &expected, &text) {
                        Ok(Some(b)) => done.push(format!("{path} saved (backup {})", b.display())),
                        Ok(None) => done.push(format!("{path} created")),
                        Err(e) => return msg(HsMsg::Applied(Err(e))),
                    }
                }
                if !upserts.is_empty() || !deletes.is_empty() {
                    if let Err(e) = ws.store.apply_host_changes(&upserts, &deletes) {
                        let e = if done.is_empty() {
                            format!("Telepad's hosts were not changed: {e}")
                        } else {
                            format!(
                                "{} — but Telepad's hosts were not changed: {e}",
                                done.join("; ")
                            )
                        };
                        return msg(HsMsg::Applied(Err(e)));
                    }
                    done.push(format!(
                        "{} Telepad change(s) saved",
                        upserts.len() + deletes.len()
                    ));
                }
                if done.is_empty() {
                    done.push("Nothing to change".into());
                }
                msg(HsMsg::Applied(Ok(done.join("; "))))
            }
        }
    }

    fn run_db(&mut self, e: DbEffect) -> Option<Msg> {
        match e {
            DbEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            DbEffect::LoadLog { id, key } => {
                self.history_load(history::Scope::Db(key), HistReply::Db(id))
            }
            DbEffect::ClearLog { key } => {
                self.history_send(HistCmd::Clear(history::Scope::Db(key)))
            }
            DbEffect::ExportLog(entries) => Self::history_export(&entries, "telepad-sql-log.csv"),
            DbEffect::LoadProfile { id, target, host } => {
                let key = target.key();
                let profile = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.db_profile(&key).ok().flatten());
                let want = profile.as_ref().is_some_and(|p| p.save_password);
                let v = self.vault.clone();
                self.background(move || {
                    let store = v.available();
                    let saved_password =
                        want && store.is_ok() && matches!(v.db_load(&key), Ok(Some(_)));
                    Msg::Db(DbMsg::Loaded {
                        id,
                        profile,
                        store,
                        saved_password,
                    })
                });
                if !target.container_id.is_empty()
                    && !host.is_local()
                    && let Some(s) = self.ssh.clone()
                {
                    self.background(move || {
                        Msg::Db(DbMsg::EnvUser {
                            id,
                            user: detect::fetch_env_user(&s, &host, &target.container_id),
                        })
                    });
                }
                None
            }
            DbEffect::Connect {
                id,
                target,
                host,
                mut login,
                use_saved_password,
                profile,
            } => {
                let ssh = self.ssh.clone()?;
                let (jobs, inbox) = mpsc::channel::<DbJob>();
                let slot: CancelSlot = Arc::new(Mutex::new(None));
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = self.db.insert(
                    id,
                    DbWorker {
                        jobs,
                        cancel: slot.clone(),
                        stop: stop.clone(),
                    },
                ) {
                    old.stop.store(true, Ordering::Relaxed);
                    cancel(&old.cancel);
                }
                let (tx, win, v) = (self.tx.clone(), self.win.clone(), self.vault.clone());
                thread::spawn(move || {
                    let send = |m: Msg| {
                        let _ = tx.send(m);
                        win.repaint();
                    };
                    if use_saved_password {
                        match v.db_load(&profile.key) {
                            Ok(Some(p)) => login.password = p,
                            Ok(None) => {}
                            Err(e) => {
                                send(Msg::Db(DbMsg::Connected {
                                    id,
                                    result: Err(format!("Cannot read the saved password: {e}")),
                                }));
                                return;
                            }
                        }
                    }
                    let password = login.password.clone();
                    let (session, info) =
                        match Session::connect(&ssh, &host, &target, login, profile.read_only) {
                            Ok(v) => v,
                            Err(e) => {
                                send(Msg::Db(DbMsg::Connected { id, result: Err(e) }));
                                return;
                            }
                        };
                    if profile.save_password {
                        if !password.is_empty()
                            && let Err(e) = v.db_save(&profile.key, &password)
                        {
                            send(Msg::Notice(format!("Password not saved: {e}")));
                        }
                    } else {
                        let _ = v.db_forget(&profile.key);
                    }
                    send(Msg::Db(DbMsg::Connected {
                        id,
                        result: Ok(info),
                    }));
                    let mut session = session.with_cancel_slot(slot);
                    for job in inbox {
                        stop.store(false, Ordering::Relaxed);
                        // Exports, dumps and SQL files report their progress (#139, #244).
                        let msg = match job {
                            DbJob::Export { .. } => export_job(&mut session, id, job, &send),
                            DbJob::Dump { spec, path } => {
                                dump_job(&mut session, id, spec, path, &stop, &send)
                            }
                            DbJob::RunFile {
                                database,
                                schema,
                                text,
                                plan,
                                opts,
                            } => {
                                let mut last = Instant::now();
                                let result = telepad_core::db::restore::run(
                                    &mut session,
                                    (&database, &schema),
                                    &text.0,
                                    &plan,
                                    opts,
                                    &mut |p| {
                                        if last.elapsed() >= Duration::from_millis(150) {
                                            last = Instant::now();
                                            send(Msg::Db(DbMsg::RunFileProgress {
                                                id,
                                                progress: *p,
                                            }));
                                        }
                                    },
                                    &stop,
                                );
                                DbMsg::RunFileDone { id, result }
                            }
                            job => db_job(&mut session, id, job),
                        };
                        send(Msg::Db(msg));
                    }
                });
                None
            }
            DbEffect::Export { id, name, mut job } => {
                let picked = rfd::FileDialog::new().set_file_name(&name).save_file();
                let Some(p) = picked else {
                    let cancelled = JobError::NoFile;
                    return Some(Msg::Db(match job {
                        DbJob::Dump { spec, .. } => DbMsg::Dumped {
                            id,
                            database: spec.database,
                            result: Err(cancelled),
                        },
                        _ => DbMsg::Exported {
                            id,
                            result: Err(JobError::NoFile),
                        },
                    }));
                };
                match &mut job {
                    DbJob::Export { path, .. } | DbJob::Dump { path, .. } => *path = p,
                    _ => {}
                }
                self.run_db(DbEffect::Job { id, job })
            }
            DbEffect::ExportRows {
                id,
                name,
                engine,
                grid,
                spec,
            } => {
                let Some(path) = rfd::FileDialog::new().set_file_name(&name).save_file() else {
                    return Some(Msg::Db(DbMsg::Exported {
                        id,
                        result: Err(JobError::NoFile),
                    }));
                };
                self.background(move || {
                    use telepad_core::db::{TableRef, io::Exporter};
                    let t = TableRef {
                        table: "query".into(),
                        ..Default::default()
                    };
                    let result = Exporter::create(&path, engine, &t, &grid.columns, spec).and_then(
                        |mut x| match x.rows(&grid.rows, &grid.columns) {
                            Ok(()) => x.finish(),
                            Err(e) => {
                                x.abort();
                                Err(e)
                            }
                        },
                    );
                    Msg::Db(DbMsg::Exported {
                        id,
                        result: result.map_err(JobError::Other),
                    })
                });
                None
            }
            DbEffect::PickImport {
                id,
                engine,
                table,
                path,
                entry,
            } => {
                let picked = match path {
                    Some(p) => p,
                    None => rfd::FileDialog::new()
                        .add_filter(
                            "Table data",
                            &[
                                "csv", "tsv", "txt", "sql", "gz", "zip", "xlsx", "xlsm", "xls",
                                "ods",
                            ],
                        )
                        .add_filter("All files", &["*"])
                        .pick_file()?,
                };
                self.background(move || {
                    use telepad_core::db::compress::OpenError;
                    let name = picked
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let read = telepad_core::db::io::read_import(
                        &picked,
                        entry.as_deref(),
                        engine,
                        &table,
                    );
                    Msg::Db(match read {
                        Err(OpenError::Choose(entries)) => DbMsg::ZipChoose {
                            id,
                            purpose: telepad_app::db_dump::ZipFor::Import,
                            path: picked,
                            entries,
                        },
                        Err(e) => DbMsg::ImportLoaded {
                            id,
                            result: Err(e.to_string()),
                        },
                        Ok(f) => {
                            let name = match &entry {
                                Some(e) => format!("{name} › {e}"),
                                None => name,
                            };
                            DbMsg::ImportLoaded {
                                id,
                                result: Ok((name, f)),
                            }
                        }
                    })
                });
                None
            }
            DbEffect::PickRunFile {
                id,
                engine,
                database,
                schema,
                path,
                entry,
            } => {
                let picked = match path {
                    Some(p) => p,
                    None => rfd::FileDialog::new()
                        .add_filter("SQL files", &["sql", "gz", "zip"])
                        .add_filter("All files", &["*"])
                        .pick_file()?,
                };
                self.background(move || {
                    Msg::Db(read_sql_file(id, engine, database, schema, picked, entry))
                });
                None
            }
            DbEffect::Job { id, job } => match self.db.get(&id) {
                Some(w) => match w.jobs.send(job) {
                    Ok(()) => None,
                    Err(mpsc::SendError(job)) => Some(Msg::Db(db_failed(id, job))),
                },
                None => Some(Msg::Db(db_failed(id, job))),
            },
            DbEffect::LoadHidden { id, key, table } => {
                let hidden = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.db_hidden(&key).ok().flatten())
                    .map(|v| {
                        v.split('\n')
                            .map(str::trim)
                            .filter(|c| !c.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Msg::Db(DbMsg::HiddenLoaded { id, table, hidden }))
            }
            DbEffect::SaveHidden { key, hidden } => {
                let v = hidden.into_iter().collect::<Vec<_>>().join("\n");
                self.with_store(|s| s.set_db_hidden(&key, &v))
                    .err()
                    .map(Msg::Notice)
            }
            DbEffect::Cancel(id) => {
                if let Some(w) = self.db.get(&id) {
                    w.stop.store(true, Ordering::Relaxed);
                    let slot = w.cancel.clone();
                    thread::spawn(move || cancel(&slot));
                }
                None
            }
            DbEffect::Close(id) => {
                if let Some(w) = self.db.remove(&id) {
                    w.stop.store(true, Ordering::Relaxed);
                    let slot = w.cancel;
                    thread::spawn(move || cancel(&slot));
                }
                None
            }
            DbEffect::SaveProfile(p) => self
                .with_store(|s| s.save_db_profile(&p))
                .err()
                .map(|e| Msg::Notice(format!("Cannot save the database connection: {e}"))),
            DbEffect::Forget { id, key } => {
                let removed = self.with_store(|s| s.delete_db_profile(&key));
                let v = self.vault.clone();
                self.background(move || {
                    let result = removed.and_then(|()| match v.available() {
                        Ok(()) => v.db_forget(&key),
                        Err(_) => Ok(()),
                    });
                    Msg::Db(DbMsg::Forgotten { id, result })
                });
                None
            }
        }
    }

    fn with_store<T>(
        &self,
        f: impl FnOnce(&store::Store) -> Result<T, store::StoreError>,
    ) -> Result<T, String> {
        match &self.ws {
            Some(ws) => f(&ws.store).map_err(|e| e.to_string()),
            None => Err("no database".into()),
        }
    }

    /// Log info pages (#126): read in the background; the access terminal
    /// opens at once.
    fn run_logins(&mut self, e: telepad_app::logins::LgEffect) -> Option<Msg> {
        use telepad_app::logins::{LgEffect, LgMsg};
        match e {
            LgEffect::Read { id, host } => {
                let s = self.ssh.clone()?;
                self.background(move || {
                    Msg::Logins(LgMsg::Loaded {
                        id,
                        result: Box::new(telepad_core::login_log::read(&s, &host)),
                    })
                });
                None
            }
            LgEffect::ReadEvents { id, host, days } => {
                let s = self.ssh.clone()?;
                self.background(move || {
                    Msg::Logins(LgMsg::EventsLoaded {
                        id,
                        result: Box::new(collector::run_security_job(
                            &s,
                            &host,
                            "logs",
                            &[format!("days|{days}")],
                        )),
                    })
                });
                None
            }
            LgEffect::Terminal { host, register } => {
                let s = self.ssh.as_ref()?;
                let args = telepad_core::login_log::terminal_args(s, &host, register);
                let what = if register { "Register" } else { "Unregister" };
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened {what} Systemd Journal on {}: press Enter there, type your sudo password, then Refresh",
                        host.alias
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
        }
    }

    /// Portainers (#171): store changes here, tokens and reads on a thread
    /// (the read opens an SSH tunnel and only sends GET requests).
    /// Config page (#226): read the files, export / import a zip, apply.
    fn run_config(&mut self, e: telepad_app::config::CfgEffect) -> Option<Msg> {
        use telepad_app::config::{Applied, CfgEffect, CfgMsg};
        use telepad_core::config_bundle as cb;
        let msg = |m: CfgMsg| Some(Msg::Config(m));
        let paths = self.paths.clone()?;
        match e {
            CfgEffect::Load {
                workspaces,
                strategy,
                paused,
            } => {
                let ws = self.ws.as_ref()?;
                let r = cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused)
                    .map(|c| Box::new((cb::files(&paths), c)));
                msg(CfgMsg::Loaded(r))
            }
            CfgEffect::Export {
                workspaces,
                strategy,
                paused,
                history,
            } => {
                let ws = self.ws.as_ref()?;
                let now = unix_now();
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Export all settings")
                    .set_file_name(cb::zip_name(now))
                    .add_filter("Telepad config (zip)", &["zip"])
                    .save_file()
                else {
                    return msg(CfgMsg::Exported(Ok(None)));
                };
                let c = match cb::collect(&ws.store, &paths, &workspaces, &strategy, &paused) {
                    Ok(c) => c,
                    Err(e) => return msg(CfgMsg::Exported(Err(e))),
                };
                // History can be large: read and zip off the UI thread.
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    let r = (|| {
                        let h = if history {
                            Some(
                                history::History::open(&paths.history, now)
                                    .and_then(|h| h.all(cb::HISTORY_MAX))
                                    .map_err(|e| e.to_string())?,
                            )
                        } else {
                            None
                        };
                        cb::export_zip(&path, &paths, &c, h.as_deref(), now)?;
                        Ok(Some(path))
                    })();
                    let _ = tx.send(Msg::Config(CfgMsg::Exported(r)));
                    win.repaint();
                });
                None
            }
            CfgEffect::PickImport => {
                let path = rfd::FileDialog::new()
                    .set_title("Import settings (Telepad config zip)")
                    .add_filter("Telepad config (zip)", &["zip"])
                    .pick_file();
                let r = match path {
                    None => Ok(None),
                    Some(p) => cb::read_zip(&p).map(|b| Some((p, Box::new(b)))),
                };
                msg(CfgMsg::ImportRead(r))
            }
            CfgEffect::Apply {
                config,
                mode,
                history: entries,
            } => {
                let now = unix_now();
                let r = (|| {
                    let backups = cb::backup(&paths, !entries.is_empty(), now)?;
                    let ws = self.ws.as_mut().ok_or("telepad.db is not open")?;
                    cb::apply_store(&mut ws.store, &paths, &config, mode)?;
                    ws.sync_ssh_config()?;
                    let mut added = 0;
                    if !entries.is_empty() {
                        let h = history::History::open(&paths.history, now)
                            .map_err(|e| e.to_string())?;
                        for e in &entries {
                            if !h.contains(e).map_err(|e| e.to_string())? {
                                h.add(e, now).map_err(|e| e.to_string())?;
                                added += 1;
                            }
                        }
                    }
                    Ok::<_, String>(Box::new(Applied {
                        backups,
                        ui_prefs: ws.store.ui_prefs().unwrap_or_default(),
                        update_config: ws.store.update_config().map_err(|e| e.to_string())?,
                        history_added: added,
                    }))
                })();
                msg(CfgMsg::Applied(r))
            }
        }
    }

    fn run_portainer(&mut self, e: telepad_app::portainer::PtEffect) -> Option<Msg> {
        use telepad_app::portainer::{PtEffect, PtMsg};
        use telepad_core::portainer as pc;
        match e {
            PtEffect::Save { old, p, token } => {
                let ws = self.ws.as_mut()?;
                let saved = ws
                    .store
                    .save_portainer(old.as_deref(), &p)
                    .map_err(|e| e.to_string());
                // The token moves in the password store off the UI thread (#299).
                let v = self.vault.clone();
                self.background(move || {
                    let r = saved.and_then(|()| {
                        let renamed = old.as_deref().filter(|o| !o.eq_ignore_ascii_case(&p.name));
                        vault::move_token(&*v, &p.name, token.as_ref(), renamed)
                            .map_err(|e| format!("Saved, but the token was not stored: {e}"))
                    });
                    Msg::Portainer(PtMsg::Saved(r))
                });
                None
            }
            PtEffect::Delete(name) => {
                let ws = self.ws.as_mut()?;
                let removed = ws.store.delete_portainer(&name).map_err(|e| e.to_string());
                let v = self.vault.clone();
                self.background(move || {
                    let r = removed.and_then(|()| v.token_forget(&name));
                    Msg::Portainer(PtMsg::Saved(r))
                });
                None
            }
            PtEffect::PickEnvFile { editor } => {
                // A native file dialog: the one blocking call allowed here.
                let path = rfd::FileDialog::new()
                    .set_title("Import variables from a .env file")
                    .add_filter("Environment files", &["env", "txt"])
                    .add_filter("All files", &["*"])
                    .pick_file()?;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let result = match std::fs::metadata(&path) {
                    Ok(md) if md.len() > 1024 * 1024 => {
                        Err("larger than 1 MiB: not a .env file?".to_string())
                    }
                    Ok(_) => std::fs::read(&path)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                Some(Msg::Portainer(PtMsg::VarsFile {
                    editor,
                    name,
                    result,
                }))
            }
            PtEffect::Pin { name, fingerprint } => {
                let ws = self.ws.as_mut()?;
                match ws.store.pin_portainer(&name, &fingerprint) {
                    Ok(()) => None,
                    Err(e) => Some(Msg::Notice(format!("Portainer {name}: {e}"))),
                }
            }
            PtEffect::Read { p, host, accept } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(move || {
                    let result = match v.token_load(&p.name) {
                        Ok(Some(t)) => pc::read(&s, &host, &p, &t, accept.as_deref()),
                        Ok(None) => Err(pc::ReadError::NoToken),
                        Err(e) => Err(pc::ReadError::Other(format!("password store: {e}"))),
                    };
                    Msg::Portainer(PtMsg::Read {
                        name: p.name,
                        result: Box::new(result),
                    })
                });
                None
            }
            PtEffect::Containers {
                p,
                host,
                editor,
                stack,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(move || {
                    let result = token_conn(&*v, &s, &host, &p)
                        .and_then(|c| c.stack_containers(&stack))
                        .map_err(|e| e.to_string());
                    Msg::Portainer(PtMsg::StackContainers { editor, result })
                });
                None
            }
            PtEffect::LoadStack {
                p,
                host,
                editor,
                stack,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(move || {
                    let result = token_conn(&*v, &s, &host, &p).and_then(|c| c.stack(stack));
                    Msg::Portainer(PtMsg::StackLoaded {
                        editor,
                        result: Box::new(result),
                    })
                });
                None
            }
            PtEffect::Act {
                p,
                host,
                origin,
                act,
                title,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                let log = self.history.as_ref().map(|(tx, _)| tx.clone());
                self.background(move || {
                    let started = std::time::Instant::now();
                    let result = token_conn(&*v, &s, &host, &p)
                        .and_then(|c| c.act(&act))
                        .map_err(|e| e.to_string());
                    let (method, path) = act.request();
                    log_portainer(
                        &log,
                        &p,
                        &title,
                        &format!("{method} {}", path_only(&path)),
                        &result,
                        started,
                    );
                    Msg::Portainer(PtMsg::Acted {
                        portainer: p.name,
                        origin,
                        act,
                        title,
                        result,
                    })
                });
                None
            }
            PtEffect::Update {
                p,
                host,
                editor,
                upd,
                expect,
                summary,
            } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                let log = self.history.as_ref().map(|(tx, _)| tx.clone());
                self.background(move || {
                    let started = std::time::Instant::now();
                    let result =
                        token_conn(&*v, &s, &host, &p).and_then(|c| c.update_stack(&upd, expect));
                    // A stack changed meanwhile sent nothing: not logged.
                    if !matches!(result, Err(pc::ReadError::Changed)) {
                        let r = result.clone().map_err(|e| e.to_string());
                        let title = format!(
                            "Update stack {} (environment {}{}{})",
                            upd.id,
                            upd.env,
                            if upd.repull { ", re-pull" } else { "" },
                            if upd.prune { ", prune" } else { "" }
                        );
                        log_portainer(&log, &p, &title, &summary, &r, started);
                    }
                    Msg::Portainer(PtMsg::StackUpdated { editor, result })
                });
                None
            }
            PtEffect::Test { p, host, token } => {
                let s = self.ssh.clone()?;
                let v = self.vault.clone();
                self.background(move || {
                    let token = match token {
                        Some(t) => Ok(Some(t)),
                        None => v.token_load(&p.name),
                    };
                    let r = match token {
                        Ok(Some(t)) => match pc::read(&s, &host, &p, &t, None) {
                            Ok((snap, _)) => Ok(format!(
                                "Portainer {} · {} environment(s) · {} stack(s)",
                                snap.version,
                                snap.environments.len(),
                                snap.stacks.len()
                            )),
                            // A changed certificate is the saved one's business: the test only asks whether it answers.
                            Err(e) => Err(e.to_string()),
                        },
                        Ok(None) => Err(pc::ReadError::NoToken.to_string()),
                        Err(e) => Err(format!("password store: {e}")),
                    };
                    Msg::Portainer(PtMsg::Tested(r))
                });
                None
            }
        }
    }

    /// Security page effects (#235-#240).
    fn run_security(&mut self, e: telepad_app::security::ScEffect) -> Option<Msg> {
        use telepad_app::security::{ScEffect, ScMsg};
        let saved = |r: Result<(), store::StoreError>| {
            Some(Msg::Security(ScMsg::Saved(r.map_err(|e| e.to_string()))))
        };
        match e {
            ScEffect::Load => {
                let ws = self.ws.as_ref()?;
                let stored = ws.store.security().map_err(|e| e.to_string());
                let path = ws.ssh_config.with_file_name("security_rules.toml");
                let local_rules = match std::fs::read_to_string(&path) {
                    Ok(t) => Some(Ok(t)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => Some(Err(format!("{}: {e}", path.display()))),
                };
                Some(Msg::Security(ScMsg::Loaded {
                    stored,
                    local_rules,
                    now: unix_now(),
                }))
            }
            ScEffect::Job {
                host,
                job,
                data,
                hunt,
            } => {
                let ssh = self.ssh.clone()?;
                let (slots, cancel) = (self.sec_slots.clone(), self.sec_cancel.clone());
                let (tx, win) = (self.tx.clone(), self.win.clone());
                thread::spawn(move || {
                    {
                        let (m, cv) = &*slots;
                        let mut free = m.lock().unwrap_or_else(|p| p.into_inner());
                        while *free == 0 {
                            free = cv.wait(free).unwrap_or_else(|p| p.into_inner());
                        }
                        *free -= 1;
                    }
                    let cancelled = hunt
                        .is_some_and(|id| cancel.lock().map(|c| c.contains(&id)).unwrap_or(false));
                    let result = (!cancelled)
                        .then(|| collector::run_security_job(&ssh, &host, job.mode(), &data));
                    {
                        let (m, cv) = &*slots;
                        *m.lock().unwrap_or_else(|p| p.into_inner()) += 1;
                        cv.notify_one();
                    }
                    if let Some(result) = result {
                        let _ = tx.send(Msg::Security(ScMsg::JobDone {
                            alias: host.alias.clone(),
                            job,
                            hunt,
                            result,
                            at: unix_now(),
                        }));
                        win.repaint();
                    }
                });
                None
            }
            ScEffect::CancelHunt(id) => {
                if let Ok(mut c) = self.sec_cancel.lock() {
                    c.insert(id);
                }
                None
            }
            ScEffect::SaveSettings(st) => {
                saved(self.ws.as_ref()?.store.save_security_settings(&st))
            }
            ScEffect::SaveAccept(mut a) => {
                a.who = std::env::var("USERNAME")
                    .or_else(|_| std::env::var("USER"))
                    .unwrap_or_default();
                a.at = unix_now();
                saved(self.ws.as_ref()?.store.save_accept(&a))
            }
            ScEffect::DeleteAccept { alias, check, key } => {
                saved(self.ws.as_ref()?.store.delete_accept(&alias, &check, &key))
            }
            ScEffect::SaveIocs(v) => {
                let st = &self.ws.as_ref()?.store;
                let r = st
                    .save_iocs(&v)
                    .and_then(|()| st.security())
                    .map(|s| s.iocs)
                    .map_err(|e| e.to_string());
                Some(Msg::Security(ScMsg::IocSaved(r)))
            }
            ScEffect::DeleteIocs(ids) => saved(self.ws.as_ref()?.store.delete_iocs(&ids)),
            ScEffect::SaveHostOpts { alias, opts } => {
                saved(self.ws.as_ref()?.store.save_sec_host(&alias, &opts))
            }
            ScEffect::PickIocFile => {
                let path = rfd::FileDialog::new()
                    .set_title("Import IOCs (CSV, plain text or STIX 2.1 JSON)")
                    .add_filter("IOC lists", &["csv", "txt", "json"])
                    .add_filter("All files", &["*"])
                    .pick_file()?;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let r = match std::fs::metadata(&path) {
                    Ok(md) if md.len() > 16 * 1024 * 1024 => {
                        Err(format!("{name} is larger than 16 MiB"))
                    }
                    _ => std::fs::read(&path)
                        .map(|b| (String::from_utf8_lossy(&b).into_owned(), name))
                        .map_err(|e| format!("{}: {e}", path.display())),
                };
                Some(Msg::Security(ScMsg::IocPicked(r)))
            }
            ScEffect::SaveText { name, ext, text } => {
                let path = rfd::FileDialog::new()
                    .set_title("Export IOCs")
                    .set_file_name(format!("{name}.{ext}"))
                    .add_filter(ext, &[ext])
                    .save_file()?;
                Some(Msg::Notice(
                    match telepad_core::table_export::write(&path, text.as_bytes()) {
                        Ok(()) => format!("Exported to {}", path.display()),
                        Err(e) => format!("Export failed: {e}"),
                    },
                ))
            }
            ScEffect::Approve { alias, items } => {
                self.strategy_send(StrategyCmd::Approve(alias, items))
            }
            ScEffect::SaveJob { alias, kind, json } => {
                self.strategy_send(StrategyCmd::SecJob(alias, kind, json))
            }
            ScEffect::RenameBaseline { old, new } => {
                self.strategy_send(StrategyCmd::SecRename(old, new))
            }
            ScEffect::Terminal { host, install } => {
                let s = self.ssh.as_ref()?;
                let args = collector::security_helper_args(s, &host, install);
                Some(Msg::Notice(
                    match platform::open_terminal(&s.ssh_program, &args) {
                        Ok(()) => format!(
                            "Opened {} security read access for {}: read it, press Enter, type your sudo password, then Refresh",
                            if install { "Set up" } else { "Remove" },
                            host.alias
                        ),
                        Err(e) => e,
                    },
                ))
            }
            ScEffect::Log(entry) => self.history_send(HistCmd::Add(Box::new(entry))),
            ScEffect::SaveCertSettings(st) => {
                saved(self.ws.as_ref()?.store.save_cert_settings(&st))
            }
            ScEffect::SaveCertHost { alias, opts } => {
                saved(self.ws.as_ref()?.store.save_cert_host(&alias, &opts))
            }
        }
    }

    fn background(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, win) = (self.tx.clone(), self.win.clone());
        thread::spawn(move || {
            let _ = tx.send(job());
            win.repaint();
        });
    }
}

/// Ping every host (no SSH), [`WORKERS`] at a time; (alias, ms or no reply).
/// Ping round (#122); hosts marked `port` (down at the last look) also get the
/// TCP check of their SSH port when ping stays silent (#125).
fn ping_all(hosts: &[PingJob]) -> Vec<(String, Reach)> {
    let mut out = Vec::with_capacity(hosts.len());
    for chunk in hosts.chunks(WORKERS) {
        thread::scope(|s| {
            let running: Vec<_> = chunk
                .iter()
                .map(|j| {
                    (
                        j.host.alias.clone(),
                        s.spawn(move || reach(&j.host, j.port, Duration::from_secs(3))),
                    )
                })
                .collect();
            for (alias, t) in running {
                out.push((alias, t.join().unwrap_or(Reach::Silent)));
            }
        });
    }
    out
}

/// Stop whatever statement the connection is running (no-op when idle).
fn cancel(slot: &CancelSlot) {
    if let Ok(guard) = slot.lock()
        && let Some(c) = guard.as_ref()
    {
        let _ = c.cancel();
    }
}

/// Run one database job on the worker thread and report it.
fn db_job(s: &mut Session, id: DbId, job: DbJob) -> DbMsg {
    match job {
        DbJob::Databases => DbMsg::DatabasesLoaded {
            id,
            result: s.databases(),
        },
        DbJob::Schemas { database } => DbMsg::SchemasLoaded {
            id,
            result: s.schemas(&database),
            database,
        },
        DbJob::Tables { database, schema } => DbMsg::TablesLoaded {
            id,
            result: s.tables(&database, &schema),
            database,
            schema,
        },
        DbJob::Info(table) => DbMsg::InfoLoaded {
            id,
            result: s.table_info(&table),
            table,
        },
        DbJob::Page {
            table,
            filter,
            cols,
            sort,
            offset,
            limit,
        } => {
            let result = s.page(&table, &filter, &cols, &sort, offset, limit);
            // "of N" for the pager (#138); a failed count shows "of many".
            let total = result
                .as_ref()
                .ok()
                .and_then(|_| s.count(&table, &filter, &cols).ok());
            DbMsg::PageLoaded {
                id,
                result,
                table,
                offset,
                total,
            }
        }
        DbJob::Run {
            tab,
            database,
            schema,
            statements,
        } => DbMsg::QueryDone {
            id,
            tab,
            results: s.run(&database, &schema, &statements),
        },
        DbJob::Apply {
            database,
            statements,
        } => DbMsg::Posted {
            id,
            result: s.apply(&database, &statements),
        },
        DbJob::Import {
            database,
            statements,
        } => DbMsg::Imported {
            id,
            result: s.import(&database, &statements),
        },
        DbJob::Export { .. } => DbMsg::Exported {
            id,
            result: Err(JobError::Other("export runs on its own path".into())),
        },
        DbJob::Dump { spec, .. } => DbMsg::Dumped {
            id,
            database: spec.database,
            result: Err(JobError::Other("a dump runs on its own path".into())),
        },
        DbJob::RunFile { .. } => DbMsg::RunFileDone {
            id,
            result: Err("a SQL file runs on its own path".into()),
        },
        DbJob::Ddl {
            database,
            statements,
            after,
        } => DbMsg::DdlDone {
            id,
            result: s.ddl(&database, &statements),
            after,
        },
        DbJob::ReadOnly(on) => DbMsg::ReadOnlySet {
            id,
            on,
            result: s.set_read_only(on),
        },
    }
}

/// The answer to a job when the connection is gone.
fn db_failed(id: DbId, job: DbJob) -> DbMsg {
    const GONE: &str = "Not connected — click Reconnect";
    match job {
        DbJob::Databases => DbMsg::DatabasesLoaded {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Schemas { database } => DbMsg::SchemasLoaded {
            id,
            database,
            result: Err(GONE.into()),
        },
        DbJob::Tables { database, schema } => DbMsg::TablesLoaded {
            id,
            database,
            schema,
            result: Err(GONE.into()),
        },
        DbJob::Info(table) => DbMsg::InfoLoaded {
            id,
            table,
            result: Err(GONE.into()),
        },
        DbJob::Page { table, offset, .. } => DbMsg::PageLoaded {
            id,
            table,
            offset,
            result: Err(GONE.into()),
            total: None,
        },
        DbJob::Run { tab, .. } => DbMsg::QueryDone {
            id,
            tab,
            results: vec![telepad_core::db::ResultSet {
                error: Some(GONE.into()),
                ..Default::default()
            }],
        },
        DbJob::Apply { .. } => DbMsg::Posted {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Import { .. } => DbMsg::Imported {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Export { .. } => DbMsg::Exported {
            id,
            result: Err(JobError::Other(GONE.into())),
        },
        DbJob::Dump { spec, .. } => DbMsg::Dumped {
            id,
            database: spec.database,
            result: Err(JobError::Other(GONE.into())),
        },
        DbJob::RunFile { .. } => DbMsg::RunFileDone {
            id,
            result: Err(GONE.into()),
        },
        DbJob::Ddl { after, .. } => DbMsg::DdlDone {
            id,
            result: Err(GONE.into()),
            after,
        },
        DbJob::ReadOnly(on) => DbMsg::ReadOnlySet {
            id,
            on,
            result: Err(GONE.into()),
        },
    }
}

/// Export a table page by page into its file (#139), reporting the rows
/// written; a cancelled query (Cancel) stops it and removes the part file.
fn export_job(s: &mut Session, id: DbId, job: DbJob, send: &dyn Fn(Msg)) -> DbMsg {
    use telepad_core::db::io::Exporter;
    let DbJob::Export {
        table,
        filter,
        cols,
        sort,
        page,
        spec,
        path,
    } = job
    else {
        return DbMsg::Exported {
            id,
            result: Err(JobError::Other("not an export".into())),
        };
    };
    const BATCH: u64 = 1000;
    let engine = s.engine();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let result = (|| {
        let (mut offset, end) = match page {
            Some((o, l)) => (o, Some(o + l)),
            None => (0, None),
        };
        let mut ex: Option<Exporter> = None;
        loop {
            let limit = end.map_or(BATCH, |e| BATCH.min(e.saturating_sub(offset)));
            if limit == 0 {
                break;
            }
            let g = match s.page(&table, &filter, &cols, &sort, offset, limit) {
                Ok(g) => g,
                Err(e) => {
                    if let Some(x) = ex.take() {
                        x.abort();
                    }
                    return Err(e);
                }
            };
            if ex.is_none() {
                ex = Some(Exporter::create(
                    &path,
                    engine,
                    &table,
                    &g.columns,
                    spec.clone(),
                )?);
            }
            let Some(x) = ex.as_mut() else { break };
            if let Err(e) = x.rows(&g.rows, &g.columns) {
                if let Some(x) = ex.take() {
                    x.abort();
                }
                return Err(e);
            }
            send(Msg::Db(DbMsg::ExportProgress { id, rows: x.rows }));
            if (g.rows.len() as u64) < limit {
                break;
            }
            offset += limit;
        }
        match ex {
            Some(x) => x.finish(),
            None => Ok(telepad_core::db::io::ExportDone {
                file: name.clone(),
                ..Default::default()
            }),
        }
    })();
    DbMsg::Exported {
        id,
        result: result.map_err(JobError::Other),
    }
}

/// Whole-database dump (#244), its progress sent at most every 150 ms.
fn dump_job(
    s: &mut Session,
    id: DbId,
    spec: telepad_core::db::dump::DumpSpec,
    path: std::path::PathBuf,
    stop: &AtomicBool,
    send: &dyn Fn(Msg),
) -> DbMsg {
    let mut last = Instant::now();
    let result = telepad_core::db::dump::run(
        s,
        &spec,
        &path,
        &mut |p| {
            if last.elapsed() >= Duration::from_millis(150) {
                last = Instant::now();
                send(Msg::Db(DbMsg::DumpProgress {
                    id,
                    progress: p.clone(),
                }));
            }
        },
        stop,
    );
    DbMsg::Dumped {
        id,
        database: spec.database,
        result,
    }
}

/// Read and plan a SQL file for Run SQL file (#244); nothing runs.
fn read_sql_file(
    id: DbId,
    engine: telepad_core::db::Engine,
    database: String,
    schema: String,
    path: std::path::PathBuf,
    entry: Option<String>,
) -> DbMsg {
    use telepad_app::db_dump::{SqlFile, SqlText, ZipFor};
    use telepad_core::db::compress::{self, OpenError};
    use telepad_core::db::restore;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = compress::read(&path, entry.as_deref(), &[".sql"], restore::MAX_FILE_BYTES);
    let result = match read {
        Err(OpenError::Choose(entries)) => {
            return DbMsg::ZipChoose {
                id,
                purpose: ZipFor::RunFile { database, schema },
                path,
                entries,
            };
        }
        Err(e) => Err(e.to_string()),
        Ok(o) => compress::text(o.bytes).map(|text| {
            let plan = restore::plan(engine, &text);
            SqlFile {
                name,
                inner: o.inner,
                packing: o.packing.map(|p| p.title()).unwrap_or("plain").into(),
                stored: o.stored,
                text: SqlText(Arc::from(text)),
                plan: Arc::new(plan),
            }
        }),
    };
    DbMsg::RunFileLoaded {
        id,
        database,
        schema,
        result,
    }
}

/// Read and parse an import file; errors keep the path for the message.
fn read_import(path: std::path::PathBuf) -> Msg {
    let parsed = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| store::parse_import(&t).map_err(|e| e.to_string()));
    Msg::ImportOpened(match parsed {
        Ok(inv) => Ok((path, inv)),
        Err(e) => Err((path, e)),
    })
}

fn export(ws: &Workspace, path: &Path) -> Result<usize, String> {
    let inv = ws.store.inventory().map_err(|e| e.to_string())?;
    let json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let text = if json {
        store::export_json(&inv).map_err(|e| e.to_string())?
    } else {
        config::to_ssh_config(&inv)
    };
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(inv.hosts.len())
}

/// A connection to a Portainer with its saved token (#173).
fn token_conn(
    v: &dyn vault::Vault,
    s: &telepad_core::collector::SshSettings,
    host: &telepad_core::config::HostEntry,
    p: &telepad_core::portainer::Portainer,
) -> Result<telepad_core::portainer::Conn, telepad_core::portainer::ReadError> {
    use telepad_core::portainer as pc;
    let token = match v.token_load(&p.name) {
        Ok(Some(t)) => t,
        Ok(None) => return Err(pc::ReadError::NoToken),
        Err(e) => return Err(pc::ReadError::Other(format!("password store: {e}"))),
    };
    pc::Conn::open(s, host, p, &token, None)
}

/// The path of a request without its query.
fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

/// A Portainer change in `history.db` (#173): never a token or a value.
fn log_portainer(
    log: &Option<Sender<HistCmd>>,
    p: &telepad_core::portainer::Portainer,
    title: &str,
    detail: &str,
    result: &Result<(), String>,
    started: std::time::Instant,
) {
    let Some(tx) = log else { return };
    let (outcome, error) = match result {
        Ok(()) => (history::Outcome::Done, String::new()),
        Err(e) => (history::Outcome::Failed, e.clone()),
    };
    let _ = tx.send(HistCmd::Add(Box::new(history::Entry {
        kind: history::Kind::Portainer,
        host: p.alias.clone(),
        target: format!("portainer:{}", p.name),
        title: title.to_string(),
        detail: detail.to_string(),
        outcome,
        error,
        duration_ms: Some(started.elapsed().as_millis() as u64),
        method: "Portainer API".into(),
        ..Default::default()
    })));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoWindow;

    impl Window for NoWindow {
        fn repaint(&self) {}
        fn focused(&self) -> bool {
            true
        }
        fn copy_text(&self, _: String) {}
        fn close(&self) {}
        fn pdf_fonts(&self) -> Vec<Arc<[u8]>> {
            vec![]
        }
    }

    /// The real runtime without a window, on throwaway files.
    struct Rig {
        rt: Runtime,
        st: State,
        dir: std::path::PathBuf,
        /// One live test at a time: together they pass the 10 logins sshd
        /// allows to be under way (MaxStartups).
        _turn: std::sync::MutexGuard<'static, ()>,
    }

    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    impl Rig {
        fn new(config: &str, name: &str) -> Self {
            let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
            let dir =
                std::env::temp_dir().join(format!("telepad-rig-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let p = |n: &str| Some(dir.join(n).display().to_string());
            let mut st = State::default();
            let rt = Runtime::start(
                Arc::new(NoWindow),
                &mut st,
                Some(config),
                p("t.db").as_deref(),
                p("p.db").as_deref(),
                p("h.db").as_deref(),
                p("u.db").as_deref(),
            );
            Rig {
                rt,
                st,
                dir,
                _turn: turn,
            }
        }

        fn send(&mut self, m: FmMsg) {
            self.rt.dispatch(&mut self.st, Msg::Files(m));
        }

        fn wait(&mut self, what: &str, done: impl Fn(&State) -> bool) {
            let t = Instant::now();
            while !done(&self.st) {
                assert!(
                    t.elapsed() < Duration::from_secs(20),
                    "waiting for {what}: {:?}",
                    self.st
                        .model
                        .files
                        .iter()
                        .map(|f| (&f.error, &f.notice, &f.op_errors))
                        .collect::<Vec<_>>()
                );
                std::thread::sleep(Duration::from_millis(20));
                self.rt.frame(&mut self.st);
            }
        }

        /// Open a host's file window and wait for both lists.
        fn open(&mut self, alias: &str) -> FmId {
            self.send(FmMsg::Open(alias.into()));
            let n = self.st.model.files.len() - 1;
            self.wait("the lists", |s| {
                let f = &s.model.files[n];
                [&f.local, &f.remote]
                    .iter()
                    .all(|p| !p.path.is_empty() && !p.loading)
            });
            self.st.model.files[n].id
        }

        fn go(&mut self, id: FmId, side: Side, path: &str) {
            let p = path.to_string();
            self.send(FmMsg::Navigate {
                id,
                side,
                path: p.clone(),
            });
            self.wait(path, |s| {
                let f = s.model.files.iter().find(|f| f.id == id).unwrap();
                f.pane(side).path == p && !f.pane(side).loading
            });
        }

        fn select(&mut self, id: FmId, side: Side, names: &[&str]) {
            let d = self.st.drafts.files.get_mut(&id).unwrap();
            *d.selected_mut(side) = names.iter().map(|n| n.to_string()).collect();
        }

        /// The last transfer of a window has ended; its state.
        fn finished(&mut self, id: FmId) -> telepad_app::files::TState {
            let at = |s: &State| s.model.files.iter().position(|f| f.id == id).unwrap();
            self.wait("the transfer", |s| {
                let f = &s.model.files[at(s)];
                f.transfers.last().is_some_and(|t| t.state.finished())
                    && !f.local.loading
                    && !f.remote.loading
            });
            let f = &self.st.model.files[at(&self.st)];
            f.transfers.last().unwrap().state.clone()
        }

        fn names(&self, id: FmId, side: Side) -> Vec<&str> {
            let f = self.st.model.files.iter().find(|f| f.id == id).unwrap();
            let v = f.pane(side).sorted(true, "");
            v.iter().map(|e| e.name.as_str()).collect()
        }
    }

    /// A password store that answers slowly (a locked keyring) and notes the
    /// thread each call came from.
    struct SlowVault {
        threads: std::sync::Mutex<Vec<thread::ThreadId>>,
    }

    impl SlowVault {
        fn wait(&self) {
            if let Ok(mut t) = self.threads.lock() {
                t.push(thread::current().id());
            }
            thread::sleep(Duration::from_millis(400));
        }
    }

    impl vault::Vault for SlowVault {
        fn available(&self) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn db_load(&self, _: &str) -> Result<Option<telepad_core::secret::Secret>, String> {
            self.wait();
            Ok(None)
        }
        fn db_save(&self, _: &str, _: &telepad_core::secret::Secret) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn db_forget(&self, _: &str) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn token_load(&self, _: &str) -> Result<Option<telepad_core::secret::Secret>, String> {
            self.wait();
            Ok(None)
        }
        fn token_save(&self, _: &str, _: &telepad_core::secret::Secret) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn token_forget(&self, _: &str) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn rdp_saved(&self, _: &str) -> bool {
            self.wait();
            true
        }
        fn rdp_save(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            self.wait();
            Ok(())
        }
        fn rdp_forget(&self, _: &str) -> Result<(), String> {
            self.wait();
            Ok(())
        }
    }

    /// #299: the password store is never asked on the UI thread; the answers
    /// come back as messages.
    #[test]
    fn the_password_store_is_asked_off_the_ui_thread() {
        use telepad_app::portainer::{PtEffect, PtMsg};
        let config = std::env::temp_dir().join(format!("telepad-vault-{}", std::process::id()));
        std::fs::write(&config, "").unwrap();
        let mut rig = Rig::new(&config.display().to_string(), "vault");
        let slow = Arc::new(SlowVault {
            threads: Default::default(),
        });
        rig.rt.vault = slow.clone();
        let effects = [
            Effect::RdpCredCheck {
                address: "192.0.2.10".into(),
            },
            Effect::RdpCredSave {
                address: "192.0.2.10".into(),
                user: "admin".into(),
                password: telepad_core::secret::Secret::new("x"),
            },
            Effect::RdpCredForget {
                address: "192.0.2.10".into(),
            },
            Effect::Db(DbEffect::Forget {
                id: 1,
                key: "made-up".into(),
            }),
            Effect::Portainer(PtEffect::Delete("made-up".into())),
        ];
        let start = Instant::now();
        for e in effects {
            assert!(rig.rt.run(e).is_none(), "answered later, not at once");
        }
        assert!(
            start.elapsed() < Duration::from_millis(300),
            "the UI thread waited {:?}",
            start.elapsed()
        );
        let mut answers = Vec::new();
        while answers.len() < 5 {
            match rig.rt.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(
                    m @ (Msg::RdpCredState { .. }
                    | Msg::Db(DbMsg::Forgotten { .. })
                    | Msg::Portainer(PtMsg::Saved(_))),
                ) => answers.push(m),
                Ok(_) => {}
                Err(e) => panic!("only {} answers: {e}", answers.len()),
            }
        }
        let me = thread::current().id();
        let threads = slow.threads.lock().unwrap();
        assert!(!threads.is_empty());
        assert!(threads.iter().all(|t| *t != me), "asked on the UI thread");
        drop(threads);
        let _ = std::fs::remove_file(&config);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// Against the lab hosts of `TELEPAD_TEST_SSH` / `TELEPAD_TEST_SSH2`
    /// (see telepad-core `files/live_tests.rs`).
    #[test]
    fn live_file_windows_copy_and_move() {
        use telepad_app::files::TState;
        let (Ok(v), Ok(two)) = (
            std::env::var("TELEPAD_TEST_SSH"),
            std::env::var("TELEPAD_TEST_SSH2"),
        ) else {
            eprintln!("TELEPAD_TEST_SSH / TELEPAD_TEST_SSH2 not set: skipped");
            return;
        };
        let mut it = v.split('|');
        let (config, one) = (it.next().unwrap(), it.next().unwrap());
        let mut r = Rig::new(config, "move");
        let (l, h) = (Side::Local, Side::Remote);
        let work = r.dir.join("work");
        std::fs::create_dir_all(work.join("site/sub")).unwrap();
        std::fs::write(work.join("site/sub/a.txt"), "hello").unwrap();
        std::fs::write(work.join("one.txt"), "1").unwrap();
        let work_s = work.display().to_string();
        let done = |n| TState::Done {
            copied: n,
            skipped: 0,
            failed: 0,
        };

        let a = r.open(one);
        let home = r.st.model.files[0].remote_home.clone();
        let name = "rig 254".to_string();
        let op = telepad_app::files::OpKind::NewFolder;
        r.send(FmMsg::Ask { id: a, side: h, op });
        r.st.drafts.files.get_mut(&a).unwrap().name = name.clone();
        r.send(FmMsg::Confirm(a));
        r.wait("the new folder", |s| {
            s.model.files[0].dialog.is_none() && !s.model.files[0].remote.loading
        });
        let there = format!("{home}/{name}");
        r.go(a, h, &there);
        r.go(a, l, &work_s);

        // A folder moved to the host: asked first, then gone here.
        r.select(a, l, &["site", "one.txt"]);
        r.send(FmMsg::MoveOver { id: a, side: l });
        assert!(r.st.model.files[0].dialog.is_some());
        r.send(FmMsg::Confirm(a));
        assert_eq!(r.finished(a), done(4));
        assert_eq!(r.names(a, h), ["site", "one.txt"]);
        assert!(r.names(a, l).is_empty() && std::fs::read_dir(&work).unwrap().count() == 0);

        // Duplicate on the host, then one file into a folder of it.
        r.select(a, h, &["one.txt"]);
        r.send(FmMsg::Duplicate { id: a, side: h });
        assert_eq!(r.finished(a), done(1));
        assert_eq!(r.names(a, h), ["site", "one - Copy.txt", "one.txt"]);
        r.send(FmMsg::Drop {
            id: a,
            from: h,
            names: vec!["one.txt".into()],
            to: h,
            into: Some("site".into()),
            mv: true,
        });
        assert_eq!(r.finished(a), done(1));
        assert_eq!(r.names(a, h), ["site", "one - Copy.txt"]);

        // Cut there, pasted into the window of another host.
        let b = r.open(&two);
        let home2 = r.st.model.files[1].remote_home.clone();
        r.go(b, h, &home2);
        r.st.model.file_clip = Some(telepad_app::files::Clip {
            alias: one.to_string(),
            sources: vec![(format!("{there}/one - Copy.txt"), false)],
            cut: true,
            text: "x".into(),
        });
        r.send(FmMsg::Pasted {
            id: b,
            side: h,
            files: vec![],
            text: "x".into(),
        });
        assert_eq!(r.finished(b), done(1));
        assert!(r.names(b, h).contains(&"one - Copy.txt"));
        r.wait("the first window", |s| !s.model.files[0].remote.loading);
        assert_eq!(r.names(a, h), ["site"], "listed again without asking");

        // Clean up the lab.
        for (id, names) in [(b, "one - Copy.txt"), (a, "rig 254")] {
            if id == a {
                r.go(a, h, &home);
            }
            r.select(id, h, &[names]);
            let op = telepad_app::files::OpKind::Delete;
            r.send(FmMsg::Ask { id, side: h, op });
            r.send(FmMsg::Confirm(id));
            r.wait("the delete", |s| {
                s.model
                    .files
                    .iter()
                    .all(|f| f.dialog.is_none() && !f.remote.loading)
            });
            assert!(!r.names(id, h).contains(&names));
        }
        let dir = r.dir.clone();
        drop(r);
        let _ = std::fs::remove_dir_all(dir);
    }

    impl Rig {
        fn op(&mut self, id: FmId, side: Side, op: telepad_app::files::OpKind, name: &str) {
            self.send(FmMsg::Ask { id, side, op });
            self.st.drafts.files.get_mut(&id).unwrap().name = name.into();
            self.send(FmMsg::Confirm(id));
            self.settle();
        }

        fn undo(&mut self, id: FmId, redo: bool) -> Vec<String> {
            self.send(if redo {
                FmMsg::Redo(id)
            } else {
                FmMsg::Undo(id)
            });
            self.settle();
            let f = self.st.model.files.iter().find(|f| f.id == id).unwrap();
            f.op_errors.clone()
        }

        fn settle(&mut self) {
            self.wait("the operation", |s| {
                s.model.files.iter().all(|f| {
                    f.undoing.is_none()
                        && f.dialog.as_ref().is_none_or(|d| !d.busy)
                        && !f.local.loading
                        && !f.remote.loading
                })
            });
        }
    }

    #[test]
    fn live_file_windows_undo() {
        use telepad_app::files::OpKind;
        let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
            eprintln!("TELEPAD_TEST_SSH not set: skipped");
            return;
        };
        let mut it = v.split('|');
        let (config, one) = (it.next().unwrap(), it.next().unwrap());
        let mut r = Rig::new(config, "undo");
        let h = Side::Remote;
        let a = r.open(one);
        let home = r.st.model.files[0].remote_home.clone();
        r.op(a, h, OpKind::NewFolder, "rig 255");
        r.go(a, h, &format!("{home}/rig 255"));
        for n in ["a", "b"] {
            r.op(a, h, OpKind::NewFile, n);
        }
        // Rename, permissions, and two files into a new folder.
        r.select(a, h, &["a"]);
        r.op(a, h, OpKind::Rename, "c");
        r.select(a, h, &["b"]);
        r.send(FmMsg::Ask {
            id: a,
            side: h,
            op: OpKind::Permissions,
        });
        r.st.drafts.files.get_mut(&a).unwrap().mode_text = "600".into();
        r.send(FmMsg::Confirm(a));
        r.settle();
        r.select(a, h, &["b", "c"]);
        r.op(a, h, OpKind::MoveToNew, "box");
        assert_eq!(r.names(a, h), ["box"]);
        let mode = |r: &Rig| {
            let v = &r.st.model.files[0].remote.entries;
            v.iter().find(|e| e.name == "b").unwrap().perm.unwrap() & 0o777
        };
        assert!(r.undo(a, false).is_empty());
        assert_eq!((r.names(a, h), mode(&r)), (vec!["b", "c"], 0o600));
        assert!(r.undo(a, false).is_empty());
        assert_ne!(mode(&r), 0o600);
        assert!(r.undo(a, false).is_empty());
        assert_eq!(r.names(a, h), ["a", "b"]);
        // Forward again, all of it.
        for _ in 0..3 {
            assert!(r.undo(a, true).is_empty());
        }
        assert_eq!(r.names(a, h), ["box"]);
        for _ in 0..3 {
            assert!(r.undo(a, false).is_empty());
        }
        // Batch rename by rule.
        r.select(a, h, &["a", "b"]);
        r.send(FmMsg::Ask {
            id: a,
            side: h,
            op: OpKind::Rename,
        });
        let rules = &mut r.st.drafts.files.get_mut(&a).unwrap().batch;
        rules.prefix = "n".into();
        r.send(FmMsg::Confirm(a));
        r.settle();
        assert_eq!(r.names(a, h), ["na", "nb"]);
        assert!(r.undo(a, false).is_empty());
        assert_eq!(r.names(a, h), ["a", "b"]);
        // The new files, then their folder: gone as they came.
        for _ in 0..2 {
            assert!(r.undo(a, false).is_empty());
        }
        assert!(r.names(a, h).is_empty());
        r.go(a, h, &home);
        assert!(r.undo(a, false).is_empty());
        assert!(!r.names(a, h).contains(&"rig 255"));
        assert!(r.st.model.files[0].undo.is_empty());
        let dir = r.dir.clone();
        drop(r);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Thumbnails of a host's pictures (#260), a broken one among them.
    #[test]
    fn live_thumbnails() {
        let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
            eprintln!("TELEPAD_TEST_SSH not set: skipped");
            return;
        };
        let mut it = v.split('|');
        let (config, one) = (it.next().unwrap(), it.next().unwrap());
        let mut r = Rig::new(config, "thumbs");
        let program = r.rt.ssh.clone().unwrap().ssh_program;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="80"/>"#;
        let st = std::process::Command::new(&program)
            .args(["-F", config, "-n", "-o", "BatchMode=yes", one])
            .arg(format!("rm -rf ~/t260; mkdir ~/t260 && cd ~/t260 && echo '{svg}' > a.svg && echo no > b.png"))
            .status()
            .unwrap();
        assert!(st.success());
        let id = r.open(one);
        let side = Side::Remote;
        let dir = format!("{}/t260", r.st.model.files[0].remote_home);
        r.go(id, side, &dir);
        r.send(FmMsg::ThumbsOn { id, side, on: true });
        let names = ["a.svg", "b.png"].map(String::from).into();
        r.send(FmMsg::ThumbsWant { id, side, names });
        r.wait("both", |s| s.model.files[0].thumbs.asked[&side].is_empty());
        let f = &r.st.model.files[0];
        let get = |n: &str| {
            let e = f.remote.entries.iter().find(|e| e.name == n).unwrap();
            f.thumbs.get(side, &format!("{dir}/{n}"), e).unwrap()
        };
        assert_eq!(get("a.svg").map(|t| (t.width, t.height)), Some((160, 40)));
        assert!(
            get("b.png").is_none(),
            "broken: no picture, not asked again"
        );
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    /// #256 through the runtime: pause in the middle of a file, Verify of
    /// text and binary copies, Retry after a failure.
    #[test]
    fn live_transfer_queue() {
        let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
            eprintln!("TELEPAD_TEST_SSH not set: skipped");
            return;
        };
        let mut it = v.split('|');
        let (config, one) = (it.next().unwrap(), it.next().unwrap());
        let mut r = Rig::new(config, "queue");
        let program = r.rt.ssh.clone().unwrap().ssh_program;
        let sh = |cmd: &str| {
            let st = std::process::Command::new(&program)
                .args(["-F", config, "-n", "-o", "BatchMode=yes", one, cmd])
                .status()
                .unwrap();
            assert!(st.success(), "{cmd}");
        };
        sh("rm -rf ~/rq256; mkdir ~/rq256");
        let src = r.dir.join("up");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        let size = 120_000_000usize;
        std::fs::write(src.join("big.bin"), vec![7u8; size]).unwrap();
        std::fs::write(src.join("sub/a.conf"), b"a\r\nb\r\n").unwrap();
        std::fs::write(src.join("sub/b.bin"), b"a\r\nb\r\n").unwrap();
        let id = r.open(one);
        let home = r.st.model.files[0].remote_home.clone();
        r.go(id, Side::Local, &src.display().to_string());
        r.go(id, Side::Remote, &format!("{home}/rq256"));
        r.st.model.files[0].opts.verify = true;
        let copy = |r: &mut Rig, name: &str| {
            let names = vec![name.to_string()];
            let from = Side::Local;
            r.send(FmMsg::Copy { id, from, names });
        };
        copy(&mut r, "big.bin");
        let bytes = |s: &State| s.model.files[0].transfers[0].bytes_done;
        r.wait("some bytes", |s| bytes(s) > 0);
        let transfer = r.st.model.files[0].transfers[0].id;
        r.send(FmMsg::Pause {
            id,
            transfer,
            on: true,
        });
        let still = |r: &mut Rig| {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(25));
                r.rt.frame(&mut r.st);
            }
            bytes(&r.st)
        };
        let held = still(&mut r);
        assert!(held < size as u64, "paused before the end");
        assert_eq!(still(&mut r), held, "nothing moves while paused");
        r.send(FmMsg::Pause {
            id,
            transfer,
            on: false,
        });
        let ok = |copied| telepad_app::files::TState::Done {
            copied,
            skipped: 0,
            failed: 0,
        };
        assert_eq!(r.finished(id), ok(1));
        assert_eq!(r.st.model.files[0].transfers[0].verified, Some(1));
        copy(&mut r, "sub");
        assert_eq!(r.finished(id), ok(3));
        let t = r.st.model.files[0].transfers.last().unwrap();
        assert_eq!(
            (t.verified, t.errors.len()),
            (Some(2), 0),
            "text and binary"
        );
        // A folder that cannot be written, then can: Retry.
        sh("cd ~/rq256 && rm sub/a.conf sub/b.bin && chmod 555 sub");
        copy(&mut r, "sub");
        let s = r.finished(id);
        assert!(
            matches!(s, telepad_app::files::TState::Done { failed: 2, .. }),
            "{s:?}"
        );
        sh("chmod 755 ~/rq256/sub");
        let transfer = r.st.model.files[0].transfers.last().unwrap().id;
        r.send(FmMsg::RetryTransfer { id, transfer });
        let s = r.finished(id);
        assert!(
            matches!(
                s,
                telepad_app::files::TState::Done {
                    copied: 2,
                    failed: 0,
                    ..
                }
            ),
            "{s:?}"
        );
        sh(
            "cd ~/rq256/sub && [ $(wc -c < b.bin) = 6 ] && [ $(wc -c < a.conf) = 4 ] && rm -rf ~/rq256",
        );
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn live_file_windows_preview() {
        use telepad_app::files::PvState;
        use telepad_core::files::preview::Shown;
        let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
            eprintln!("TELEPAD_TEST_SSH not set: skipped");
            return;
        };
        let mut it = v.split('|');
        let (config, one) = (it.next().unwrap(), it.next().unwrap());
        let mut r = Rig::new(config, "preview");
        let h = Side::Remote;
        let a = r.open(one);
        let home = r.st.model.files[0].remote_home.clone();
        let made = std::process::Command::new(&r.rt.ssh.clone().unwrap().ssh_program)
            .args(["-F", config, "-n", "-o", "BatchMode=yes", one])
            .arg("rm -rf ~/pv252; mkdir ~/pv252 && cd ~/pv252 && i=0; while [ $i -lt 40000 ]; do echo \"line $i of a long log\"; i=$((i+1)); done > big.log && printf '# Hi\\n' > a.md && printf 'x' > small.txt")
            .status()
            .unwrap();
        assert!(made.success());
        r.go(a, h, &format!("{home}/pv252"));
        let show = |r: &mut Rig, name: &str| {
            r.send(FmMsg::PreviewOpen {
                id: a,
                side: h,
                name: name.into(),
                quick: true,
            });
            r.wait(name, |s| {
                !matches!(
                    s.model.files[0].preview.as_ref().map(|p| &p.state),
                    Some(PvState::Loading)
                )
            });
            r.st.model.files[0].preview.clone().unwrap().state
        };
        // Only the start of a long file, then the same connection again.
        let PvState::Ready(v) = show(&mut r, "big.log") else {
            panic!("{:?}", r.st.model.files[0].preview)
        };
        let Shown::Text { text, part, .. } = &*v else {
            panic!()
        };
        assert!(*part && text.starts_with("line 0 ") && text.ends_with('\n'));
        assert!(text.len() <= 256 * 1024);
        let PvState::Ready(v) = show(&mut r, "small.txt") else {
            panic!()
        };
        assert!(matches!(&*v, Shown::Text { text, part: false, .. } if text == "x"));
        // Load anyway: all of it.
        r.send(FmMsg::PreviewClose(a));
        show(&mut r, "big.log");
        r.send(FmMsg::PreviewFull(a));
        r.wait("all of it", |s| {
            matches!(
                s.model.files[0].preview.as_ref().map(|p| &p.state),
                Some(PvState::Ready(_))
            )
        });
        let st = r.st.model.files[0].preview.clone().unwrap().state;
        let PvState::Ready(v) = st else { panic!() };
        assert!(
            matches!(&*v, Shown::Text { part: false, text, .. } if text.contains("line 39999 "))
        );
        let PvState::Ready(v) = show(&mut r, "a.md") else {
            panic!()
        };
        assert!(matches!(&*v, Shown::Markdown { .. }));
        let _ = std::process::Command::new(&r.rt.ssh.clone().unwrap().ssh_program)
            .args([
                "-F",
                config,
                "-n",
                "-o",
                "BatchMode=yes",
                one,
                "rm -rf ~/pv252",
            ])
            .status();
        let dir = r.dir.clone();
        drop(r);
        let _ = std::fs::remove_dir_all(dir);
    }
}
