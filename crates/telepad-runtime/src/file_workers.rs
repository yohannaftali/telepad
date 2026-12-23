//! Threads of a file window and what runs on them.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use telepad_app::Msg;
use telepad_app::editor::Load;
use telepad_app::files::{FileOp, FmId, FmMsg, Side};
use telepad_core::collector::SshSettings;

use crate::Window;

pub(crate) struct FileWorker {
    pub(crate) jobs: Sender<FileJob>,
    pub(crate) cancels: HashMap<u64, Arc<AtomicBool>>,
    /// Paused transfers wait between chunks (#256).
    pub(crate) pauses: HashMap<u64, Arc<AtomicBool>>,
    /// SFTP logins opened for small files, all transfers together.
    pub(crate) extra: Arc<std::sync::atomic::AtomicUsize>,
    /// Stops a running delete / permission change when the window closes.
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) host: telepad_core::config::HostEntry,
    /// Previews (#252), on their own thread and connection, so a long
    /// listing or copy never waits behind them, nor they behind it.
    pub(crate) preview: Option<PreviewWorker>,
    pub(crate) thumbs: Option<ThumbWorker>,
    /// Stops the search running in this window (#253).
    pub(crate) search: Option<Arc<AtomicBool>>,
    /// Stop the disk use scan, the folder sizes and the checksum (#259).
    pub(crate) usage: Option<Arc<AtomicBool>>,
    pub(crate) sizes: Option<Arc<AtomicBool>>,
    pub(crate) checksum: Option<Arc<AtomicBool>>,
    /// Stop the archive work of this window (#258).
    pub(crate) archive: Option<Arc<AtomicBool>>,
}

/// Archives copied from a host and files being packed, per window (#258);
/// removed when the window closes and when Telepad ends.
pub(crate) fn archive_dir(id: u64) -> std::path::PathBuf {
    std::env::temp_dir()
        .join(format!("telepad-archives-{}", std::process::id()))
        .join(id.to_string())
}

/// One end of archive work: this computer, or the host over SFTP.
pub(crate) fn archive_end(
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
pub(crate) fn restart(slot: &mut Option<Arc<AtomicBool>>) -> Arc<AtomicBool> {
    if let Some(old) = slot.take() {
        old.store(true, Ordering::Relaxed);
    }
    let c = Arc::new(AtomicBool::new(false));
    *slot = Some(c.clone());
    c
}

/// Disk use of a folder anywhere (#259): a host by its shell, else over SFTP.
pub(crate) fn scan_usage(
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
pub(crate) struct ThumbWorker {
    /// Still to do, and whether the window is gone.
    pub(crate) want: Arc<(std::sync::Mutex<ThumbQueue>, std::sync::Condvar)>,
}

#[derive(Default)]
pub(crate) struct ThumbQueue {
    pub(crate) items: std::collections::VecDeque<telepad_app::files::ThumbItem>,
    pub(crate) stop: bool,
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
    pub(crate) fn start(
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
                let made = telepad_core::caught(|| {
                    Ok::<_, String>((|| {
                        let mut bytes = Vec::new();
                        if local {
                            use std::io::Read;
                            std::fs::File::open(&item.path)
                                .and_then(|f| {
                                    f.take(view::thumb_limit(true)).read_to_end(&mut bytes)
                                })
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
                    })())
                });
                // A panic: the connection may be half way through an answer.
                let made = made.unwrap_or_else(|_| {
                    sftp = None;
                    None
                });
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

pub(crate) struct PreviewWorker {
    pub(crate) jobs: Sender<PreviewJob>,
    /// The preview wanted now; any other stops reading.
    pub(crate) latest: Arc<std::sync::atomic::AtomicU64>,
}

pub(crate) struct PreviewJob {
    pub(crate) seq: u64,
    pub(crate) local: bool,
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) is_dir: bool,
    pub(crate) limit: u64,
}

/// Read a preview; `None` when a newer one was asked for meanwhile.
pub(crate) fn preview_job(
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
pub(crate) enum FileJob {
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
pub(crate) fn run_file_op(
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
pub(crate) fn verify_copies(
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
pub(crate) const EXTRA_LOGINS: usize = 5;

/// Room for extra logins taken by one transfer, given back when it ends.
pub(crate) struct Extra {
    pub(crate) all: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) mine: std::sync::atomic::AtomicUsize,
}

impl Extra {
    pub(crate) fn take(&self) -> bool {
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
pub(crate) fn progress(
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
pub(crate) fn clipboard_paths(text: &str) -> Vec<String> {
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
pub(crate) fn open_remote(
    ssh: &SshSettings,
    host: &telepad_core::config::HostEntry,
) -> Result<Box<dyn telepad_core::files::transfer::Remote>, String> {
    use telepad_core::files::{sftp::Sftp, transfer::ThisComputer};
    if host.is_local() {
        return Ok(Box::new(ThisComputer));
    }
    Ok(Box::new(Sftp::connect(ssh, host)?))
}

pub(crate) type OpDoneResult = Result<(telepad_core::files::ops::Report, Option<String>), String>;

pub(crate) enum FmOpOut {
    Done(OpDoneResult),
    Undone(telepad_core::files::ops::Report),
    Measured(Result<Vec<telepad_core::files::ops::Measure>, String>),
}
