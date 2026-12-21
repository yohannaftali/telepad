//! Archives in a file window (#258): a pane shows a zip / tar / tar.gz as a
//! read-only folder, extracts it (here, to the other pane, to a folder of
//! this computer) and compresses a selection. The work runs in the
//! runtime; the pane it touches shows a loading screen meanwhile.

use std::sync::Arc;

use telepad_core::files::archive::{self, Decision, Format, NEED_PASSWORD, WRONG_PASSWORD};
use telepad_core::files::{Kind, ops::check_name};

use crate::files::{
    Busy, Dialog, DialogKind, ExtractJob, ExtractTo, Extraction, FileDraft, FileSession, FmEffect,
    FmMsg, InArchive, Mode, PARENT, Side, Status, join, other, parent,
};

/// Why archive work cannot be done on `side` now.
pub fn blocked(s: &FileSession, side: Side) -> Option<&'static str> {
    if s.status != Status::Ready {
        Some("Not connected")
    } else if !s.local_side(side) && s.mode == Mode::Fallback {
        Some("Needs SFTP on the host")
    } else if s.pane(side).busy.is_some() || s.extraction.as_ref().is_some_and(|x| x.running) {
        Some("Busy with an archive")
    } else {
        None
    }
}

fn busy(s: &mut FileSession, side: Side, what: String, total: Option<u64>) {
    s.pane_mut(side).busy = Some(Busy {
        what,
        done: 0,
        total,
    });
}

/// Show the folder `inside` of the archive open in `side`.
fn show(s: &mut FileSession, d: &mut FileDraft, side: Side, inside: String) {
    let p = s.pane_mut(side);
    let Some(a) = p.archive.as_mut() else {
        return;
    };
    p.entries = archive::entries_at(&a.index, &inside);
    p.rev += 1;
    a.inside = inside;
    d.clear_selection(side);
}

/// Messages about archives, and pane messages while a pane shows one.
/// Returns the message when it is not about an archive.
pub fn route(
    s: &mut FileSession,
    d: &mut FileDraft,
    msg: FmMsg,
    fx: &mut Vec<FmEffect>,
) -> Option<FmMsg> {
    let id = s.id;
    let in_archive = |s: &FileSession, side: Side| s.pane(side).archive.is_some();
    match msg {
        FmMsg::Enter { side, ref name, .. } if in_archive(s, side) => {
            if name == PARENT {
                return route(s, d, FmMsg::Up { id, side }, fx);
            }
            let dir = s
                .pane(side)
                .entries
                .iter()
                .any(|e| &e.name == name && e.kind == Kind::Dir);
            if dir {
                let a = s.pane(side).archive.as_ref()?;
                let inside = if a.inside.is_empty() {
                    name.clone()
                } else {
                    format!("{}/{name}", a.inside)
                };
                show(s, d, side, inside);
            }
        }
        FmMsg::Up { side, .. } if in_archive(s, side) => {
            let a = s.pane(side).archive.as_ref()?;
            if a.inside.is_empty() {
                return route(s, d, FmMsg::ArchiveClose { id, side }, fx);
            }
            let up = a.inside.rsplit_once('/').map_or("", |x| x.0).to_string();
            let from = a.inside.rsplit('/').next().unwrap_or("").to_string();
            show(s, d, side, up);
            d.select_one(side, &from);
        }
        FmMsg::ArchiveClose { side, .. } => {
            let p = s.pane_mut(side);
            let a = p.archive.take()?;
            p.entries.clear();
            let name = a.name.clone();
            d.clear_selection(side);
            crate::files::list(fx, s, d, side, a.folder);
            d.select_after = Some((side, name));
        }
        // Read-only: what would change it or read its items as files.
        FmMsg::Clip { side, .. }
        | FmMsg::PreviewOpen { side, .. }
        | FmMsg::Duplicate { side, .. }
        | FmMsg::Paste { side, .. }
        | FmMsg::CalcSizes { side, .. }
            if in_archive(s, side) =>
        {
            s.notice = Some("Inside an archive: extract first".into());
        }
        FmMsg::Copy { from, names, .. } if in_archive(s, from) => {
            let to = other(from);
            let dest = s.pane(to).path.clone();
            start(s, d, from, names, ExtractTo::Folder(to, dest), fx);
        }
        FmMsg::Drop {
            from,
            names,
            to,
            into,
            ..
        } if in_archive(s, from) => {
            if in_archive(s, to) {
                return None;
            }
            let dir = s.pane(to).path.clone();
            let local = s.local_side(to);
            let dest = match into.as_deref() {
                None => Some(dir),
                Some(PARENT) => parent(local, &dir),
                Some(n) => Some(join(local, &dir, n)),
            }?;
            let names = names.into_iter().collect();
            start(s, d, from, names, ExtractTo::Folder(to, dest), fx);
        }
        FmMsg::ArchiveOpen { side, name, .. } => {
            if let Some(why) = blocked(s, side) {
                s.notice = Some(why.into());
                return None;
            }
            let p = s.pane(side);
            let e = p
                .entries
                .iter()
                .find(|e| e.name == name && e.kind == Kind::File)?;
            let size = e.size;
            let path = join(s.local_side(side), &p.path, &name);
            let what = if s.local_side(side) {
                format!("Opening {name}")
            } else {
                format!(
                    "Reading {name} ({}) over SFTP to this computer",
                    telepad_core::db::human_size(size)
                )
            };
            busy(s, side, what, (!s.local_side(side)).then_some(size));
            fx.push(FmEffect::ArchiveOpen {
                id,
                side,
                path,
                size,
                then: None,
            });
        }
        FmMsg::ArchiveOpened {
            side,
            path,
            then,
            result,
            ..
        } => {
            let p = s.pane_mut(side);
            p.busy = None;
            let folder = p.path.clone();
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
            match result {
                Err(e) => s.op_errors.push(format!("{name}: {e}")),
                Ok((local, index)) => match then {
                    None => {
                        p.archive = Some(InArchive {
                            name,
                            path,
                            local,
                            index,
                            inside: String::new(),
                            folder,
                        });
                        show(s, d, side, String::new());
                    }
                    Some(to) => {
                        let job = ExtractJob {
                            name,
                            local,
                            index,
                            inside: String::new(),
                            picked: vec![],
                            to: to_side(&to, side),
                            dest: dest_of(s, &to, side),
                        };
                        plan(s, job, fx);
                    }
                },
            }
        }
        FmMsg::ArchiveExtract { side, to, .. } => {
            if let Some(why) = blocked(s, side) {
                s.notice = Some(why.into());
                return None;
            }
            if to == ExtractTo::Pick {
                fx.push(FmEffect::PickFolder { id, side });
                return None;
            }
            let names: Vec<String> = d.selected(side).iter().cloned().collect();
            start(s, d, side, names, to, fx);
        }
        FmMsg::ArchivePicked { side, dest, .. } => {
            if let Some(dest) = dest {
                let names: Vec<String> = d.selected(side).iter().cloned().collect();
                let local = Side::Local;
                // A folder of this computer, also in This computer files.
                start(s, d, side, names, ExtractTo::Folder(local, dest), fx);
            }
        }
        FmMsg::ArchivePlanned { result, .. } => {
            let side = s.extraction.as_ref().map(|x| x.job.to)?;
            s.pane_mut(side).busy = None;
            let x = s.extraction.as_mut()?;
            match result {
                Err(e) => {
                    s.op_errors.push(format!("{}: {e}", x.job.name));
                    s.extraction = None;
                }
                Ok(p) => {
                    let needs_pw = p.encrypted && x.password.is_none();
                    let existing: Vec<String> = p.existing.iter().map(|e| e.0.clone()).collect();
                    let (files, bytes) = (p.files.len(), p.bytes);
                    x.plan = Some(p);
                    if needs_pw {
                        ask_password(s, d, None);
                    } else if !existing.is_empty() {
                        ask_existing(s, existing, files, bytes);
                    } else {
                        run(s, Decision::Skip, fx);
                    }
                }
            }
        }
        FmMsg::ArchiveDecide { decision, .. } => {
            s.dialog = None;
            match decision {
                Some(dec) => run(s, dec, fx),
                None => s.extraction = None,
            }
        }
        FmMsg::ArchiveProgress { side, done, .. } => {
            if let Some(b) = s.pane_mut(side).busy.as_mut() {
                b.done = done;
            }
        }
        FmMsg::ArchiveCancel { .. } => fx.push(FmEffect::ArchiveCancel(id)),
        FmMsg::ArchiveDone { result, .. } => {
            let mut x = s.extraction.take()?;
            let to = x.job.to;
            s.pane_mut(to).busy = None;
            match result {
                Err(e) if e == WRONG_PASSWORD || e == NEED_PASSWORD => {
                    x.running = false;
                    x.password = None;
                    s.extraction = Some(x);
                    ask_password(s, d, Some(e));
                }
                Err(e) => s.op_errors.push(format!("{}: {e}", x.job.name)),
                Ok(rep) => {
                    for (n, why) in rep.skipped.iter().filter(|(_, w)| w != "exists") {
                        s.op_errors.push(format!("{n}: not extracted, {why}"));
                    }
                    for (n, e) in &rep.errors {
                        s.op_errors.push(format!("{n}: {e}"));
                    }
                    if rep.cancelled {
                        s.op_errors.push(format!(
                            "{}: cancelled after {} file(s)",
                            x.job.name, rep.files
                        ));
                    }
                    s.notice = Some(format!(
                        "{} file(s) extracted from {}",
                        rep.files, x.job.name
                    ));
                    refresh(s, d, to, &x.job.dest, fx);
                }
            }
        }
        FmMsg::Compressed {
            side, name, result, ..
        } => {
            s.pane_mut(side).busy = None;
            match result {
                Err(e) => s.op_errors.push(format!("{name}: {e}")),
                Ok(rep) => {
                    for (n, why) in &rep.skipped {
                        s.op_errors.push(format!("{n}: not in {name}, {why}"));
                    }
                    for (n, e) in &rep.errors {
                        s.op_errors.push(format!("{n}: {e}"));
                    }
                    s.notice = Some(format!("{} file(s) packed into {name}", rep.files));
                    let dir = s.pane(side).path.clone();
                    refresh(s, d, side, &dir, fx);
                    d.select_after = Some((side, name));
                }
            }
        }
        other_msg => return Some(other_msg),
    }
    None
}

fn to_side(to: &ExtractTo, from: Side) -> Side {
    match to {
        ExtractTo::Here | ExtractTo::Pick => from,
        ExtractTo::Folder(side, _) => *side,
    }
}

/// "Here": the folder the archive is in.
fn dest_of(s: &FileSession, to: &ExtractTo, from: Side) -> String {
    match to {
        ExtractTo::Folder(_, dest) => dest.clone(),
        _ => match &s.pane(from).archive {
            Some(a) => a.folder.clone(),
            None => s.pane(from).path.clone(),
        },
    }
}

/// Extract the selection of an open archive, or a whole selected archive.
fn start(
    s: &mut FileSession,
    d: &mut FileDraft,
    side: Side,
    names: Vec<String>,
    to: ExtractTo,
    fx: &mut Vec<FmEffect>,
) {
    let id = s.id;
    let to_side = to_side(&to, side);
    if let Some(why) = blocked(s, side).or(blocked(s, to_side)) {
        s.notice = Some(why.into());
        return;
    }
    let dest = dest_of(s, &to, side);
    if let Some(a) = s.pane(side).archive.as_ref() {
        let job = ExtractJob {
            name: a.name.clone(),
            local: a.local.clone(),
            index: a.index.clone(),
            inside: a.inside.clone(),
            picked: names.into_iter().filter(|n| n != PARENT).collect(),
            to: to_side,
            dest,
        };
        plan(s, job, fx);
        return;
    }
    // A closed archive: the one selected file, opened first.
    let [name] = &names[..] else {
        s.notice = Some("Select one archive".into());
        return;
    };
    let p = s.pane(side);
    let Some(e) = p
        .entries
        .iter()
        .find(|e| &e.name == name && e.kind == Kind::File)
    else {
        return;
    };
    let size = e.size;
    let path = join(s.local_side(side), &p.path, name);
    busy(
        s,
        side,
        format!("Opening {name}"),
        (!s.local_side(side)).then_some(size),
    );
    d.clear_selection(side);
    fx.push(FmEffect::ArchiveOpen {
        id,
        side,
        path,
        size,
        then: Some(ExtractTo::Folder(to_side, dest)),
    });
}

fn plan(s: &mut FileSession, job: ExtractJob, fx: &mut Vec<FmEffect>) {
    let id = s.id;
    let side = job.to;
    busy(s, side, format!("Checking what {} holds", job.name), None);
    fx.push(FmEffect::ArchivePlan {
        id,
        job: job.clone(),
    });
    s.extraction = Some(Extraction {
        job,
        plan: None,
        password: None,
        running: false,
    });
}

fn ask_password(s: &mut FileSession, d: &mut FileDraft, error: Option<String>) {
    let Some(x) = &s.extraction else {
        return;
    };
    *d.archive_password.expose_mut() = String::new();
    s.dialog = Some(Dialog {
        side: x.job.to,
        dir: x.job.dest.clone(),
        kind: DialogKind::ArchivePassword {
            name: x.job.name.clone(),
        },
        error,
        busy: false,
    });
}

fn ask_existing(s: &mut FileSession, existing: Vec<String>, files: usize, bytes: u64) {
    let Some(x) = &s.extraction else {
        return;
    };
    s.dialog = Some(Dialog {
        side: x.job.to,
        dir: x.job.dest.clone(),
        kind: DialogKind::ArchiveExisting {
            existing,
            files,
            bytes,
        },
        error: None,
        busy: false,
    });
}

fn run(s: &mut FileSession, decision: Decision, fx: &mut Vec<FmEffect>) {
    let id = s.id;
    let Some(x) = s.extraction.as_mut() else {
        return;
    };
    let Some(plan) = x.plan.clone() else {
        return;
    };
    x.running = true;
    let (job, password) = (x.job.clone(), x.password.clone());
    let side = job.to;
    busy(
        s,
        side,
        format!("Extracting {}", job.name),
        Some(plan.bytes),
    );
    fx.push(FmEffect::ArchiveExtract {
        id,
        job,
        plan: Arc::new(plan),
        password,
        decision,
    });
}

fn refresh(s: &mut FileSession, d: &mut FileDraft, side: Side, dir: &str, fx: &mut Vec<FmEffect>) {
    if s.pane(side).path == dir && s.pane(side).archive.is_none() {
        crate::files::list(fx, s, d, side, dir.to_string());
    }
}

/// OK in an archive dialog: the password, or Compress.
pub fn confirm(s: &mut FileSession, d: &mut FileDraft, fx: &mut Vec<FmEffect>) {
    let id = s.id;
    let Some(kind) = s.dialog.as_ref().map(|dl| dl.kind.clone()) else {
        return;
    };
    let fail = |s: &mut FileSession, e: String| {
        if let Some(dl) = s.dialog.as_mut() {
            dl.error = Some(e);
        }
    };
    match &kind {
        DialogKind::ArchivePassword { .. } => {
            if d.archive_password.is_empty() {
                fail(s, "Type the password".into());
                return;
            }
            let pw = std::mem::take(&mut d.archive_password);
            s.dialog = None;
            let Some(x) = s.extraction.as_mut() else {
                return;
            };
            x.password = Some(pw);
            let existing: Vec<String> = x
                .plan
                .as_ref()
                .map(|p| p.existing.iter().map(|e| e.0.clone()).collect())
                .unwrap_or_default();
            let (files, bytes) = x.plan.as_ref().map_or((0, 0), |p| (p.files.len(), p.bytes));
            if existing.is_empty() {
                run(s, Decision::Skip, fx);
            } else {
                ask_existing(s, existing, files, bytes);
            }
        }
        DialogKind::Compress { items } => {
            let Some((side, dir)) = s.dialog.as_ref().map(|dl| (dl.side, dl.dir.clone())) else {
                return;
            };
            let local = s.local_side(side);
            let format = if d.compress_tar {
                Format::TarGz
            } else {
                Format::Zip
            };
            let mut name = d.name.trim().to_string();
            let ext = if format == Format::Zip {
                ".zip"
            } else {
                ".tar.gz"
            };
            if !name.to_ascii_lowercase().ends_with(ext) {
                name.push_str(ext);
            }
            if let Err(e) = check_name(&name, local) {
                fail(s, e);
                return;
            }
            if s.pane(side).entries.iter().any(|e| e.name == name) {
                fail(s, format!("{name} already exists"));
                return;
            }
            let items = items.clone();
            s.dialog = None;
            busy(s, side, format!("Compressing into {name}"), None);
            fx.push(FmEffect::Compress {
                id,
                side,
                dir,
                names: items,
                name,
                format,
            });
        }
        _ => {}
    }
}

/// Ask for the name of an archive of the selection.
pub fn ask_compress(s: &mut FileSession, d: &mut FileDraft, side: Side) {
    if let Some(why) = blocked(s, side) {
        s.notice = Some(why.into());
        return;
    }
    if s.pane(side).archive.is_some() {
        s.notice = Some("Inside an archive: extract first".into());
        return;
    }
    let items: Vec<String> = d
        .selected(side)
        .iter()
        .filter(|n| *n != PARENT)
        .cloned()
        .collect();
    if items.is_empty() {
        s.notice = Some("Select what to compress".into());
        return;
    }
    d.name = match &items[..] {
        [one] => one
            .strip_suffix(".tar.gz")
            .unwrap_or(
                one.rsplit_once('.')
                    .filter(|x| !x.0.is_empty())
                    .map_or(one, |x| x.0),
            )
            .to_string(),
        _ => s
            .pane(side)
            .path
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("archive")
            .to_string(),
    };
    s.dialog = Some(Dialog {
        side,
        dir: s.pane(side).path.clone(),
        kind: DialogKind::Compress { items },
        error: None,
        busy: false,
    });
}
