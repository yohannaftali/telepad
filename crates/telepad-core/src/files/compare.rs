//! Compare directories and Synchronize between the two panes of a file window
//! (#131). Comparing is by name, then modification time (with a little slack
//! for file systems that store whole or even seconds), then size. Links are
//! never followed and never synchronized.

pub use telepad_domain::files::compare::*;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use super::transfer::{Direction, Item, MAX_ITEMS, Options, Remote, plan_one};
use super::{Entry, Kind, list_local, local_join};

/// Plan Synchronize of the left folder `left` (this computer) with `right`
/// (the other pane, through `s`), honouring the transfer settings (`opts`:
/// excluded folders; "new and updated files only").
pub fn sync_plan(
    s: &mut dyn Remote,
    left: &str,
    right: &str,
    req: SyncRequest,
    opts: &Options,
    cancel: &AtomicBool,
) -> Result<SyncPlan, String> {
    let mut plan = SyncPlan::default();
    let req = SyncRequest {
        delete: req.delete && req.dir != SyncDir::Both,
        ..req
    };
    sync_dir(s, left, right, "", req, opts, &mut plan, cancel)?;
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
fn sync_dir(
    s: &mut dyn Remote,
    l_dir: &str,
    r_dir: &str,
    prefix: &str,
    req: SyncRequest,
    opts: &Options,
    plan: &mut SyncPlan,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if plan.upload.len() + plan.download.len() >= MAX_ITEMS {
        return Err(format!(
            "More than {MAX_ITEMS} files and folders; synchronize a smaller folder"
        ));
    }
    let keep = |e: &Entry| {
        e.kind != Kind::Link
            && e.kind != Kind::Other
            && !(e.is_dir() && opts.excluded(&e.name))
            && (req.recursive || !e.is_dir())
    };
    let left: Vec<Entry> = list_local(l_dir)?.into_iter().filter(keep).collect();
    let right: Vec<Entry> = s.list(r_dir)?.into_iter().filter(keep).collect();
    let ci = cfg!(windows) || s.crlf();
    let lmap: BTreeMap<String, &Entry> = left.iter().map(|e| (key(&e.name, ci), e)).collect();
    let rmap: BTreeMap<String, &Entry> = right.iter().map(|e| (key(&e.name, ci), e)).collect();
    let names: BTreeSet<&String> = lmap.keys().chain(rmap.keys()).collect();
    let to_right = req.dir != SyncDir::RightToLeft;
    let to_left = req.dir != SyncDir::LeftToRight;
    for k in names {
        let (l, r) = (lmap.get(k).copied(), rmap.get(k).copied());
        let name = l.or(r).map(|e| e.name.clone()).unwrap_or_default();
        let label = format!("{prefix}{name}");
        match (l, r) {
            (Some(l), None) => {
                let src = local_join(l_dir, &l.name);
                if to_right {
                    let dst = s.join(r_dir, &l.name);
                    let is_dir = l.is_dir();
                    plan_one(
                        s,
                        Direction::Upload,
                        &src,
                        &dst,
                        &label,
                        is_dir,
                        opts,
                        &mut plan.upload,
                        cancel,
                    )?;
                } else if req.delete {
                    plan.delete_left.push(Gone {
                        dir: l_dir.to_string(),
                        entry: l.clone(),
                        label: dir_label(&label, l),
                    });
                }
            }
            (None, Some(r)) => {
                let src = s.join(r_dir, &r.name);
                if to_left {
                    let dst = local_join(l_dir, &r.name);
                    plan_one(
                        s,
                        Direction::Download,
                        &src,
                        &dst,
                        &label,
                        r.is_dir(),
                        opts,
                        &mut plan.download,
                        cancel,
                    )?;
                } else if req.delete {
                    plan.delete_right.push(Gone {
                        dir: r_dir.to_string(),
                        entry: r.clone(),
                        label: dir_label(&label, r),
                    });
                }
            }
            (Some(l), Some(r)) if l.is_dir() && r.is_dir() => {
                let (ld, rd) = (local_join(l_dir, &l.name), s.join(r_dir, &r.name));
                sync_dir(s, &ld, &rd, &format!("{label}/"), req, opts, plan, cancel)?;
            }
            (Some(l), Some(r)) if !l.is_dir() && !r.is_dir() => {
                let d = file_diff(l, r);
                let wanted = |newer: Diff, one_way: bool| {
                    d == newer
                        || (one_way
                            && !opts.newer_only
                            && matches!(d, Diff::NewerLeft | Diff::NewerRight | Diff::Different))
                };
                if to_right && wanted(Diff::NewerLeft, req.dir == SyncDir::LeftToRight) {
                    plan.upload.push(Item {
                        src: local_join(l_dir, &l.name),
                        dst: s.join(r_dir, &r.name),
                        label,
                        is_dir: false,
                        size: l.size,
                        mtime: l.mtime,
                        perm: l.perm,
                        exists: Some((r.size, r.mtime)),
                        ..Default::default()
                    });
                } else if to_left && wanted(Diff::NewerRight, req.dir == SyncDir::RightToLeft) {
                    plan.download.push(Item {
                        src: s.join(r_dir, &r.name),
                        dst: local_join(l_dir, &l.name),
                        label,
                        is_dir: false,
                        size: r.size,
                        mtime: r.mtime,
                        perm: r.perm,
                        exists: Some((l.size, l.mtime)),
                        ..Default::default()
                    });
                }
            }
            // A file on one side and a folder on the other: left alone.
            _ => {}
        }
    }
    Ok(())
}

fn dir_label(label: &str, e: &Entry) -> String {
    if e.is_dir() {
        format!("{label}/")
    } else {
        label.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::transfer::ThisComputer;

    fn touch(p: &std::path::Path, text: &str, mtime: u64) {
        std::fs::write(p, text).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime))
            .unwrap();
    }

    #[test]
    fn synchronize_plans_copies_and_deletes_by_direction() {
        let root = std::env::temp_dir().join(format!("telepad-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (l, r) = (root.join("l"), root.join("r"));
        for d in [
            l.join("sub"),
            r.join("sub"),
            l.join("node_modules"),
            r.join("extra"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        touch(&l.join("new.txt"), "n", 1_700_000_000);
        touch(&l.join("changed.txt"), "new", 1_700_000_100);
        touch(&r.join("changed.txt"), "old", 1_700_000_000);
        touch(&l.join("older.txt"), "o", 1_700_000_000);
        touch(&r.join("older.txt"), "newer", 1_700_000_100);
        touch(&l.join("sub/deep.txt"), "d", 1_700_000_000);
        touch(&l.join("node_modules/x.js"), "x", 1_700_000_000);
        touch(&r.join("gone.txt"), "g", 1_700_000_000);
        let (ls, rs) = (l.display().to_string(), r.display().to_string());
        let no = AtomicBool::new(false);
        let opts = Options {
            exclude: vec!["node_*".into()],
            ..Default::default()
        };
        let labels = |v: &[Item]| v.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        let req = SyncRequest {
            dir: SyncDir::LeftToRight,
            recursive: true,
            delete: true,
        };
        let p = sync_plan(&mut ThisComputer, &ls, &rs, req, &opts, &no).unwrap();
        assert_eq!(
            labels(&p.upload),
            ["changed.txt", "new.txt", "older.txt", "sub/deep.txt"],
            "one way without 'newer only': the left wins, excluded folders stay out"
        );
        assert!(p.download.is_empty() && p.delete_left.is_empty());
        let gone: Vec<&str> = p.delete_right.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(gone, ["extra/", "gone.txt"]);
        // New and updated only: the right's newer file stays.
        let newer = Options {
            newer_only: true,
            ..opts.clone()
        };
        let p = sync_plan(&mut ThisComputer, &ls, &rs, req, &newer, &no).unwrap();
        assert_eq!(
            labels(&p.upload),
            ["changed.txt", "new.txt", "sub/deep.txt"]
        );
        // Both ways: newer wins, nothing deleted; not recursive: files only.
        let both = SyncRequest {
            dir: SyncDir::Both,
            recursive: false,
            delete: true,
        };
        let p = sync_plan(&mut ThisComputer, &ls, &rs, both, &opts, &no).unwrap();
        assert_eq!(labels(&p.upload), ["changed.txt", "new.txt"]);
        assert_eq!(labels(&p.download), ["gone.txt", "older.txt"]);
        assert!(p.delete_left.is_empty() && p.delete_right.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
