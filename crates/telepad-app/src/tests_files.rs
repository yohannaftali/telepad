//! Behaviour tests for the file windows (#62).

use std::collections::BTreeSet;
use std::time::Instant;

use telepad_domain::config::HostEntry;
use telepad_domain::files::error::FileError;
use telepad_domain::files::transfer::{Decision, Direction, Event, Item};
use telepad_domain::files::{Entry, Kind, local_join};

use crate::files::*;
use crate::{Effect, Msg, State, update};

fn state() -> State {
    let mut s = State::default();
    update(
        &mut s,
        Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(vec![HostEntry {
                id: Some(1),
                hostname: "192.0.2.10".into(),
                ..HostEntry::new("web1".parse().unwrap())
            }]),
            ssh_config_error: None,
        },
        Instant::now(),
    );
    s
}

/// Effects of one message, without the history's (tested in `tests_history`).
fn send(s: &mut State, m: FmMsg) -> Vec<FmEffect> {
    update(s, Msg::Files(m), Instant::now())
        .into_iter()
        .filter_map(|e| match e {
            Effect::Files(FmEffect::Log(_) | FmEffect::LoadHistory { .. }) => None,
            Effect::Files(f) => Some(f),
            _ => None,
        })
        .collect()
}

fn fs(s: &State) -> &FileSession {
    &s.model.files[0]
}

fn draft(s: &mut State) -> &mut FileDraft {
    let id = s.model.files[0].id;
    s.drafts.files.get_mut(&id).unwrap()
}

fn entry(name: &str, dir: bool, size: u64, mtime: i64) -> Entry {
    Entry {
        name: name.into(),
        kind: if dir { Kind::Dir } else { Kind::File },
        size,
        mtime: Some(mtime),
        hidden: name.starts_with('.'),
        ..Default::default()
    }
}

/// Window open and both panes listed.
fn opened(mode: Mode) -> (State, FmId) {
    let mut s = state();
    let fx = send(&mut s, FmMsg::Open("web1".into()));
    assert!(matches!(&fx[..], [FmEffect::Connect { host, .. }] if host.alias == "web1"));
    assert!(
        send(&mut s, FmMsg::Open("web1".into())).is_empty(),
        "one window per host"
    );
    let id = fs(&s).id;
    let fx = send(
        &mut s,
        FmMsg::Connected {
            id,
            result: Ok((mode, "/home/ops".into(), None)),
            local_home: "/home/me".into(),
        },
    );
    let lists: Vec<(Side, String)> = fx
        .iter()
        .filter_map(|e| match e {
            FmEffect::List { side, path, .. } => Some((*side, path.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        lists,
        vec![
            (Side::Local, "/home/me".into()),
            (Side::Remote, "/home/ops".into())
        ]
    );
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Local,
            result: Ok((
                "/home/me".into(),
                vec![
                    entry("site", true, 0, 1),
                    entry("notes.txt", false, 5, 100),
                    entry(".bashrc", false, 1, 1),
                ],
            )),
        },
    );
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Remote,
            result: Ok((
                "/home/ops".into(),
                vec![entry("notes.txt", false, 9, 50), entry("logs", true, 0, 1)],
            )),
        },
    );
    (s, id)
}

fn item(label: &str, dir: bool, size: u64, exists: bool) -> Item {
    Item {
        src: format!("/home/me/{label}"),
        dst: format!("/home/ops/{label}"),
        label: label.into(),
        is_dir: dir,
        size,
        mtime: Some(10),
        perm: None,
        exists: exists.then_some((1, Some(5))),
        ..Default::default()
    }
}

#[test]
fn opens_lists_navigates_and_remembers_folders() {
    let (mut s, id) = opened(Mode::Sftp);
    let local = fs(&s).local.sorted(false, "");
    assert_eq!(
        local.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        vec!["site", "notes.txt"]
    );
    assert_eq!(
        fs(&s).local.sorted(true, "").len(),
        3,
        "hidden files on request"
    );
    assert_eq!(
        fs(&s).local.sorted(true, "NOTE").len(),
        1,
        "filter ignores case"
    );
    send(
        &mut s,
        FmMsg::Sort {
            id,
            side: Side::Local,
            col: SortCol::Size,
        },
    );
    send(
        &mut s,
        FmMsg::Sort {
            id,
            side: Side::Local,
            col: SortCol::Size,
        },
    );
    assert!(fs(&s).local.look.descending);
    assert_eq!(
        fs(&s).local.sorted(false, "")[0].name,
        "site",
        "folders stay first"
    );

    let path = |fx: &[FmEffect]| match fx {
        [FmEffect::List { path, .. }] => path.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        path(&send(
            &mut s,
            FmMsg::Enter {
                id,
                side: Side::Remote,
                name: "logs".into()
            }
        )),
        "/home/ops/logs"
    );
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Remote,
            result: Ok(("/home/ops/logs".into(), vec![])),
        },
    );
    assert_eq!(
        path(&send(
            &mut s,
            FmMsg::Up {
                id,
                side: Side::Remote
            }
        )),
        "/home/ops"
    );
    assert_eq!(
        path(&send(
            &mut s,
            FmMsg::Home {
                id,
                side: Side::Remote
            }
        )),
        "/home/ops"
    );
    // A folder that cannot be opened keeps the last good one.
    send(
        &mut s,
        FmMsg::Navigate {
            id,
            side: Side::Remote,
            path: " /root ".into(),
        },
    );
    assert_eq!(draft(&mut s).remote_path, "/root");
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Remote,
            result: Err("Permission denied".into()),
        },
    );
    assert_eq!(fs(&s).remote.path, "/home/ops/logs");
    assert_eq!(draft(&mut s).remote_path, "/home/ops/logs");
    assert!(fs(&s).remote.error.is_some());

    let fx = send(&mut s, FmMsg::Close(id));
    assert!(
        matches!(&fx[0], FmEffect::SavePaths { alias, remote, .. } if alias == "web1" && remote == "/home/ops/logs")
    );
    assert!(matches!(fx.last(), Some(FmEffect::Close(_))));
    assert!(s.model.files.is_empty() && s.drafts.files.is_empty());
}

#[test]
fn upload_asks_about_existing_files_then_copies() {
    let (mut s, id) = opened(Mode::Sftp);
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["site".into(), "notes.txt".into()],
        },
    );
    let tid = match &fx[..] {
        [
            FmEffect::Plan {
                transfer,
                direction: Direction::Upload,
                sources,
                dest,
                ..
            },
        ] => {
            assert_eq!(dest, "/home/ops");
            assert_eq!(
                sources,
                &vec![
                    (local_join("/home/me", "site"), true),
                    (local_join("/home/me", "notes.txt"), false)
                ]
            );
            *transfer
        }
        other => panic!("{other:?}"),
    };
    let items = vec![
        item("site/", true, 0, false),
        item("site/a.txt", false, 100, true),
        item("site/b.txt", false, 200, true),
        item("notes.txt", false, 5, true),
    ];
    send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer: tid,
            result: Ok(items),
        },
    );
    assert_eq!(fs(&s).transfer(tid).unwrap().state, TState::Asking);
    assert_eq!(fs(&s).ask.as_ref().unwrap().conflicts, vec![1, 2, 3]);
    let answers = |s: &State| fs(s).transfer(tid).unwrap().decisions.clone();
    assert!(
        answers(&s).values().all(|d| *d == Decision::Skip),
        "safe until chosen"
    );
    let decision = Decision::Overwrite;
    assert!(send(&mut s, FmMsg::AskAll { id, decision }).is_empty());
    let decision = Decision::Skip;
    assert!(
        send(
            &mut s,
            FmMsg::AskRow {
                id,
                item: 1,
                decision
            }
        )
        .is_empty()
    );
    let decision = Decision::Overwrite;
    send(
        &mut s,
        FmMsg::AskRow {
            id,
            item: 0,
            decision,
        },
    );
    assert_eq!(answers(&s).len(), 3, "item 0 was not asked about");
    let fx = send(&mut s, FmMsg::AskStart(id));
    match &fx[..] {
        [
            FmEffect::Run {
                decisions, items, ..
            },
        ] => {
            assert_eq!(decisions.get(&1), Some(&Decision::Skip));
            assert_eq!(decisions.get(&2), Some(&Decision::Overwrite));
            assert_eq!(decisions.get(&3), Some(&Decision::Overwrite));
            assert_eq!(items.len(), 4);
        }
        other => panic!("{other:?}"),
    }
    assert!(fs(&s).ask.is_none());
    let t = fs(&s).transfer(tid).unwrap();
    assert_eq!(
        (t.state.clone(), t.bytes_total),
        (TState::Running, 205),
        "skipped file not counted"
    );

    send(
        &mut s,
        FmMsg::Progress {
            id,
            transfer: tid,
            event: Event::Start(2),
        },
    );
    send(
        &mut s,
        FmMsg::Progress {
            id,
            transfer: tid,
            event: Event::Bytes(200),
        },
    );
    send(
        &mut s,
        FmMsg::Progress {
            id,
            transfer: tid,
            event: Event::Done(3, Err(FileError::Other("Permission denied".into()))),
        },
    );
    assert_eq!(fs(&s).transfer(tid).unwrap().current, "site/b.txt");
    assert_eq!(
        fs(&s).transfer(tid).unwrap().errors,
        vec!["notes.txt: Permission denied".to_string()]
    );
    let fx = send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer: tid,
            result: Ok((2, 1, 1)),
        },
    );
    assert!(
        matches!(
            &fx[..],
            [FmEffect::List {
                side: Side::Remote,
                ..
            }]
        ),
        "target pane refreshed"
    );
    assert_eq!(
        fs(&s).transfer(tid).unwrap().state,
        TState::Done {
            copied: 2,
            skipped: 1,
            failed: 1
        }
    );
    send(&mut s, FmMsg::ClearFinished(id));
    assert!(fs(&s).transfers.is_empty());
}

#[test]
fn download_without_conflicts_runs_and_can_be_cancelled() {
    let (mut s, id) = opened(Mode::Sftp);
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Remote,
            names: vec!["logs".into()],
        },
    );
    let tid = match &fx[..] {
        [
            FmEffect::Plan {
                transfer,
                direction: Direction::Download,
                dest,
                ..
            },
        ] => {
            assert_eq!(dest, "/home/me");
            *transfer
        }
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        &send(&mut s, FmMsg::Cancel { id, transfer: tid })[..],
        [FmEffect::Cancel { .. }]
    ));
    let fx = send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer: tid,
            result: Ok(vec![item("logs/", true, 0, false)]),
        },
    );
    assert!(matches!(
        &fx[..],
        [FmEffect::Run {
            direction: Direction::Download,
            ..
        }]
    ));
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer: tid,
            result: Err(FileError::Cancelled),
        },
    );
    assert_eq!(fs(&s).transfer(tid).unwrap().state, TState::Cancelled);
    assert!(
        send(
            &mut s,
            FmMsg::Copy {
                id,
                from: Side::Remote,
                names: vec![]
            }
        )
        .is_empty()
    );
    // Asking can be cancelled without the runtime.
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["notes.txt".into()],
        },
    );
    let FmEffect::Plan { transfer, .. } = &fx[0] else {
        panic!()
    };
    let t2 = *transfer;
    send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer: t2,
            result: Ok(vec![item("notes.txt", false, 5, true)]),
        },
    );
    send(&mut s, FmMsg::AskCancel(id));
    assert_eq!(fs(&s).transfer(t2).unwrap().state, TState::Cancelled);
    assert!(fs(&s).ask.is_none());
}

#[test]
fn hosts_without_sftp_copy_with_scp_after_a_name_check() {
    let (mut s, id) = opened(Mode::Fallback);
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["notes.txt".into(), "site".into()],
        },
    );
    assert!(fx.is_empty(), "notes.txt exists on the host: ask first");
    let tid = fs(&s).transfers[0].id;
    assert_eq!(fs(&s).ask.as_ref().unwrap().conflicts, vec![0]);
    let decision = Decision::NewerOnly;
    send(&mut s, FmMsg::AskAll { id, decision });
    let fx = send(&mut s, FmMsg::AskStart(id));
    match &fx[..] {
        [
            FmEffect::Scp {
                sources,
                dest,
                direction: Direction::Upload,
                ..
            },
        ] => {
            // notes.txt (local 100) is newer than the host's (50): copied.
            assert_eq!(
                sources,
                &vec![
                    (local_join("/home/me", "notes.txt"), false),
                    (local_join("/home/me", "site"), true)
                ]
            );
            assert_eq!(dest, "/home/ops");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fs(&s).transfer(tid).unwrap().state, TState::Running);
}

#[test]
fn rsync_previews_before_it_runs() {
    let (mut s, id) = opened(Mode::Sftp);
    send(&mut s, FmMsg::RsyncChecked { id, result: Ok(()) });
    draft(&mut s).use_rsync = true;
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["site".into()],
        },
    );
    let tid = match &fx[..] {
        [
            FmEffect::Rsync {
                transfer,
                dry_run: true,
                sources,
                dest,
                ..
            },
        ] => {
            assert_eq!(
                (sources.clone(), dest.as_str()),
                (vec![local_join("/home/me", "site")], "/home/ops")
            );
            *transfer
        }
        other => panic!("{other:?}"),
    };
    send(
        &mut s,
        FmMsg::RsyncPreviewed {
            id,
            transfer: tid,
            result: Ok(vec!["site/index.html".into()]),
        },
    );
    assert_eq!(
        fs(&s).transfer(tid).unwrap().state,
        TState::Previewed(vec!["site/index.html".into()])
    );
    let fx = send(&mut s, FmMsg::RsyncRun { id, transfer: tid });
    assert!(matches!(&fx[..], [FmEffect::Rsync { dry_run: false, .. }]));
    assert!(
        send(&mut s, FmMsg::RsyncRun { id, transfer: tid }).is_empty(),
        "runs once"
    );

    // Cancel (#314): asked of the running program, then shown and logged as
    // cancelled, not failed; Retry previews again.
    let fx = send(&mut s, FmMsg::Cancel { id, transfer: tid });
    assert!(matches!(&fx[..], [FmEffect::Cancel { .. }]), "{fx:?}");
    let end = FmMsg::Finished {
        id,
        transfer: tid,
        result: Err(FileError::Cancelled),
    };
    let fx = update(&mut s, Msg::Files(end), Instant::now());
    assert_eq!(fs(&s).transfer(tid).unwrap().state, TState::Cancelled);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Files(FmEffect::Log(l))
            if l.outcome == telepad_domain::history::Outcome::Cancelled)),
        "{fx:?}"
    );
    let fx = send(&mut s, FmMsg::RetryTransfer { id, transfer: tid });
    assert!(matches!(&fx[..], [FmEffect::Rsync { dry_run: true, .. }]));
    send(
        &mut s,
        FmMsg::RsyncPreviewed {
            id,
            transfer: tid,
            result: Err(FileError::Cancelled),
        },
    );
    assert_eq!(fs(&s).transfer(tid).unwrap().state, TState::Cancelled);

    // Not available: the switch has no effect.
    send(
        &mut s,
        FmMsg::RsyncChecked {
            id,
            result: Err("rsync is not installed on this computer".into()),
        },
    );
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["site".into()],
        },
    );
    assert!(matches!(&fx[..], [FmEffect::Plan { .. }]));
}

#[test]
fn connection_errors_can_be_retried() {
    let mut s = state();
    send(&mut s, FmMsg::Open("web1".into()));
    let id = fs(&s).id;
    send(
        &mut s,
        FmMsg::Connected {
            id,
            result: Err("Permission denied (publickey)".into()),
            local_home: "/home/me".into(),
        },
    );
    assert!(fs(&s).error.is_some());
    let fx = send(&mut s, FmMsg::Retry(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Close(_), FmEffect::Connect { .. }]
    ));
    assert!(
        send(
            &mut s,
            FmMsg::Copy {
                id,
                from: Side::Local,
                names: vec!["x".into()]
            }
        )
        .is_empty()
    );
    let fx = send(&mut s, FmMsg::Close(id));
    assert!(
        matches!(&fx[..], [FmEffect::Close(_)]),
        "nothing to remember before it connected"
    );
}

// --- File operations (#63) ---

fn select(s: &mut State, side: Side, names: &[&str]) {
    let sel = draft(s).selected_mut(side);
    sel.clear();
    sel.extend(names.iter().map(|n| n.to_string()));
}

fn ops_of(fx: &[FmEffect]) -> Vec<(Side, FileOp)> {
    fx.iter()
        .filter_map(|e| match e {
            FmEffect::Op { side, op, .. } => Some((*side, op.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn new_folder_checks_the_name_then_creates_and_selects_it() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::NewFolder,
        },
    );
    assert_eq!(fs(&s).dialog.as_ref().unwrap().kind, DialogKind::NewFolder);
    // A second dialog cannot open on top.
    assert!(op_blocked(fs(&s), 0, Side::Local, OpKind::NewFile).is_some());

    for bad in ["", "..", "a/b"] {
        draft(&mut s).name = bad.into();
        assert!(
            ops_of(&send(&mut s, FmMsg::Confirm(id))).is_empty(),
            "{bad:?}"
        );
        assert!(fs(&s).dialog.as_ref().unwrap().error.is_some());
    }
    draft(&mut s).name = "new 'dir' ü".into();
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert_eq!(
        ops_of(&fx),
        vec![(
            side,
            FileOp::NewFolder {
                dir: "/home/ops".into(),
                name: "new 'dir' ü".into()
            }
        )]
    );
    assert!(fs(&s).dialog.as_ref().unwrap().busy);
    assert!(
        ops_of(&send(&mut s, FmMsg::Confirm(id))).is_empty(),
        "no double submit"
    );

    // The host says no: the dialog stays with the reason.
    send(
        &mut s,
        FmMsg::OpDone {
            id,
            side,
            result: Err("new 'dir' ü already exists".into()),
        },
    );
    let dl = fs(&s).dialog.as_ref().unwrap();
    assert!(!dl.busy && dl.error.as_deref().unwrap().contains("exists"));

    send(&mut s, FmMsg::Confirm(id));
    let fx = send(
        &mut s,
        FmMsg::OpDone {
            id,
            side,
            result: Ok((Default::default(), Some("new 'dir' ü".into()))),
        },
    );
    assert!(fs(&s).dialog.is_none());
    assert!(fx.iter().any(|e| matches!(
        e,
        FmEffect::List {
            side: Side::Remote,
            ..
        }
    )));
    assert!(draft(&mut s).selected_remote.contains("new 'dir' ü"));
}

#[test]
fn rename_of_one_item_keeps_an_unchanged_name() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Local;
    select(&mut s, side, &["site", "notes.txt"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Rename,
        },
    );
    let kind = &fs(&s).dialog.as_ref().unwrap().kind;
    assert!(
        matches!(kind, DialogKind::BatchRename { .. }),
        "two: by rule"
    );
    send(&mut s, FmMsg::CloseDialog(id));
    select(&mut s, side, &["notes.txt"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Rename,
        },
    );
    assert_eq!(draft(&mut s).name, "notes.txt");
    assert!(ops_of(&send(&mut s, FmMsg::Confirm(id))).is_empty());
    assert!(fs(&s).dialog.is_none(), "same name: nothing to do");

    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Rename,
        },
    );
    draft(&mut s).name = "notes 2.txt".into();
    assert_eq!(
        ops_of(&send(&mut s, FmMsg::Confirm(id))),
        vec![(
            side,
            FileOp::Rename {
                dir: "/home/me".into(),
                from: "notes.txt".into(),
                to: "notes 2.txt".into()
            }
        )]
    );
}

#[test]
fn delete_counts_folders_first_and_reports_per_item_errors() {
    use telepad_domain::files::ops::{Measure, Report};
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Local;
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Delete,
        },
    );
    assert!(fs(&s).dialog.is_none(), "nothing selected");

    select(&mut s, side, &["site", "notes.txt"]);
    let fx = send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Delete,
        },
    );
    assert!(
        matches!(&ops_of(&fx)[..], [(Side::Local, FileOp::Measure { items, .. })] if items.len() == 2)
    );
    let counted = vec![
        Measure {
            files: 12,
            dirs: 3,
            bytes: 4096,
            partial: false,
        },
        Measure {
            files: 1,
            bytes: 5,
            ..Default::default()
        },
    ];
    send(
        &mut s,
        FmMsg::Measured {
            id,
            side,
            result: Ok(counted.clone()),
        },
    );
    match &fs(&s).dialog.as_ref().unwrap().kind {
        DialogKind::Delete { items, measure, .. } => {
            assert_eq!(items.len(), 2);
            assert_eq!(measure, &Some(Ok(counted)));
        }
        k => panic!("{k:?}"),
    }
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(
        &ops_of(&fx)[..],
        [(Side::Local, FileOp::Recycle { dir, items })] if dir == "/home/me" && items.len() == 2
    ));

    let fx = send(
        &mut s,
        FmMsg::OpDone {
            id,
            side,
            result: Ok((
                Report {
                    done: 1,
                    errors: vec!["/home/me/site/x: Permission denied".into()],
                    ..Default::default()
                },
                None,
            )),
        },
    );
    assert!(fs(&s).dialog.is_none());
    assert_eq!(fs(&s).op_errors.len(), 1);
    assert!(draft(&mut s).selected_local.is_empty());
    assert!(fx.iter().any(|e| matches!(
        e,
        FmEffect::List {
            side: Side::Local,
            ..
        }
    )));
    send(&mut s, FmMsg::DismissErrors(id));
    assert!(fs(&s).op_errors.is_empty());
}

#[test]
fn files_only_delete_needs_no_counting() {
    let (mut s, id) = opened(Mode::Sftp);
    select(&mut s, Side::Remote, &["notes.txt"]);
    let fx = send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Remote,
            op: OpKind::Delete,
        },
    );
    assert!(ops_of(&fx).is_empty());
    assert!(matches!(
        &fs(&s).dialog.as_ref().unwrap().kind,
        DialogKind::Delete { measure: Some(Ok(m)), .. } if m[0].bytes == 9
    ));
}

#[test]
fn permissions_are_host_side_octal_and_optionally_recursive() {
    let (mut s, id) = opened(Mode::Sftp);
    select(&mut s, Side::Local, &["notes.txt"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Local,
            op: OpKind::Permissions,
        },
    );
    assert!(
        fs(&s).dialog.is_none(),
        "this computer has no permissions dialog"
    );

    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Remote,
            result: Ok((
                "/home/ops".into(),
                vec![Entry {
                    perm: Some(0o755),
                    ..entry("logs", true, 0, 1)
                }],
            )),
        },
    );
    select(&mut s, Side::Remote, &["logs"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Remote,
            op: OpKind::Permissions,
        },
    );
    assert_eq!(draft(&mut s).mode_text, "755");
    draft(&mut s).mode_text = "abc".into();
    assert!(ops_of(&send(&mut s, FmMsg::Confirm(id))).is_empty());
    assert!(fs(&s).dialog.as_ref().unwrap().error.is_some());
    draft(&mut s).mode_text = "0750".into();
    draft(&mut s).recursive = true;
    assert!(matches!(
        &ops_of(&send(&mut s, FmMsg::Confirm(id)))[..],
        [(Side::Remote, FileOp::Chmod { mode: 0o750, recursive: true, items, .. })]
            if items[0].name == "logs"
    ));
    assert_eq!(parse_mode("644"), Some(0o644));
    assert_eq!(parse_mode("2775"), Some(0o2775));
    assert_eq!(parse_mode("8"), None);
    assert_eq!(parse_mode("17777"), None);
}

#[test]
fn hosts_without_sftp_keep_their_side_read_only() {
    let (mut s, id) = opened(Mode::Fallback);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Remote,
            op: OpKind::NewFolder,
        },
    );
    assert!(fs(&s).dialog.is_none());
    assert_eq!(
        op_blocked(fs(&s), 0, Side::Remote, OpKind::NewFolder),
        Some("Needs SFTP on the host")
    );
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Local,
            op: OpKind::NewFolder,
        },
    );
    assert!(fs(&s).dialog.is_some(), "this computer still works");
}

#[test]
fn copy_path_and_properties() {
    let (mut s, id) = opened(Mode::Sftp);
    let fx = send(
        &mut s,
        FmMsg::CopyPath {
            id,
            side: Side::Remote,
        },
    );
    assert!(matches!(&fx[..], [FmEffect::CopyText(t)] if t == "/home/ops"));
    select(&mut s, Side::Remote, &["logs", "notes.txt"]);
    let fx = send(
        &mut s,
        FmMsg::CopyPath {
            id,
            side: Side::Remote,
        },
    );
    assert!(
        matches!(&fx[..], [FmEffect::CopyText(t)] if t == "/home/ops/logs\n/home/ops/notes.txt")
    );

    select(&mut s, Side::Remote, &["notes.txt"]);
    let fx = send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Remote,
            op: OpKind::Properties,
        },
    );
    assert!(ops_of(&fx).is_empty());
    assert!(matches!(
        &fs(&s).dialog.as_ref().unwrap().kind,
        DialogKind::Properties { path, measure: Some(Ok(_)), .. } if path == "/home/ops/notes.txt"
    ));
    send(&mut s, FmMsg::Confirm(id));
    assert!(fs(&s).dialog.is_none());

    select(&mut s, Side::Remote, &["logs"]);
    let fx = send(
        &mut s,
        FmMsg::Ask {
            id,
            side: Side::Remote,
            op: OpKind::Properties,
        },
    );
    assert!(matches!(
        &ops_of(&fx)[..],
        [(Side::Remote, FileOp::Measure { .. })]
    ));
    send(&mut s, FmMsg::CloseDialog(id));
    // A late count for a closed dialog changes nothing.
    send(
        &mut s,
        FmMsg::Measured {
            id,
            side: Side::Remote,
            result: Ok(vec![]),
        },
    );
    assert!(fs(&s).dialog.is_none());
}

#[test]
fn row_clicks_select_like_a_file_manager() {
    // #130: plain click, Ctrl toggles, Shift selects a range from the last
    // clicked row; the `..` row is highlighted alone and leaves on navigation.
    let mut d = FileDraft::default();
    let order = ["a", "b", "c", "d"];
    let sel = |d: &FileDraft| d.selected(Side::Local).iter().cloned().collect::<Vec<_>>();
    d.click_row(Side::Local, "b", &order, false, false);
    assert_eq!(sel(&d), ["b"]);
    d.click_row(Side::Local, "d", &order, false, true);
    assert_eq!(sel(&d), ["b", "c", "d"]);
    d.click_row(Side::Local, "c", &order, true, false);
    assert_eq!(sel(&d), ["b", "d"]);
    d.click_row(Side::Local, "a", &order, true, true);
    assert_eq!(sel(&d), ["a", "b", "c", "d"]);
    d.click_parent(Side::Local);
    assert!(sel(&d).is_empty());
    assert!(d.parent_selected.contains(&Side::Local));
    d.click_row(Side::Local, "a", &order, false, false);
    assert!(!d.parent_selected.contains(&Side::Local));
    // Shift without an earlier click selects just the row.
    d.click_row(Side::Remote, "c", &order, false, true);
    assert_eq!(d.selected(Side::Remote).len(), 1);

    let (mut s, id) = opened(Mode::Sftp);
    draft(&mut s).click_parent(Side::Local);
    send(
        &mut s,
        FmMsg::Up {
            id,
            side: Side::Local,
        },
    );
    assert!(draft(&mut s).parent_selected.is_empty());
}

#[test]
fn transfer_settings_are_saved_and_used_by_copies() {
    // #131: mode, new and updated only, excluded folders.
    use telepad_domain::files::transfer::{Options, TransferMode};
    let (mut s, id) = opened(Mode::Sftp);
    send(
        &mut s,
        FmMsg::OptionsLoaded {
            id,
            opts: Options {
                mode: TransferMode::Binary,
                ..Default::default()
            },
        },
    );
    send(&mut s, FmMsg::OptionsOpen(id));
    assert!(draft(&mut s).show_opts);
    assert_eq!(draft(&mut s).opts_form.mode, TransferMode::Binary);
    draft(&mut s).opts_form.mode = TransferMode::Text;
    draft(&mut s).opts_form.newer_only = true;
    draft(&mut s).opts_exclude = "site; node_modules".into();
    let fx = send(&mut s, FmMsg::OptionsSave(id));
    let want = Options {
        mode: TransferMode::Text,
        newer_only: true,
        exclude: vec!["site".into(), "node_modules".into()],
        ..Default::default()
    };
    assert!(
        matches!(&fx[..], [FmEffect::SaveOptions { alias, opts }] if alias == "web1" && *opts == want)
    );
    assert!(!draft(&mut s).show_opts);
    // An excluded folder is not copied, even when picked.
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["site".into(), "notes.txt".into()],
        },
    );
    match &fx[..] {
        [FmEffect::Plan { sources, opts, .. }] => {
            assert_eq!(sources.len(), 1, "{sources:?}");
            assert!(sources[0].0.ends_with("notes.txt"));
            assert_eq!(*opts, want);
        }
        other => panic!("{other:?}"),
    }
    // New and updated only: existing files are decided, no question.
    let tid = fs(&s).transfers[0].id;
    let fx = send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer: tid,
            result: Ok(vec![item("notes.txt", false, 5, true)]),
        },
    );
    assert!(fs(&s).ask.is_none());
    match &fx[..] {
        [
            FmEffect::Run {
                decisions, opts, ..
            },
        ] => {
            assert_eq!(decisions.get(&0), Some(&Decision::NewerOnly));
            assert_eq!(opts.mode, TransferMode::Text);
        }
        other => panic!("{other:?}"),
    }
    // Everything excluded: nothing starts, the window says why.
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names: vec!["site".into()],
        },
    );
    assert!(fx.is_empty() && fs(&s).notice.is_some());
}

#[test]
fn synchronize_previews_then_copies_both_ways_and_deletes() {
    use telepad_domain::files::compare::{Gone, SyncDir, SyncPlan, SyncRequest};
    let (mut s, id) = opened(Mode::Sftp);
    send(&mut s, FmMsg::SyncOpen(id));
    let v = fs(&s).sync.clone().unwrap();
    assert_eq!(
        (v.left.as_str(), v.right.as_str()),
        ("/home/me", "/home/ops")
    );
    let req = SyncRequest {
        dir: SyncDir::LeftToRight,
        recursive: true,
        delete: true,
    };
    draft(&mut s).sync = req;
    let fx = send(&mut s, FmMsg::SyncPreview(id));
    assert!(
        matches!(&fx[..], [FmEffect::SyncPlan { req: r, left, right, .. }]
        if *r == req && left == "/home/me" && right == "/home/ops")
    );
    assert!(fs(&s).sync.as_ref().unwrap().busy);
    assert!(
        send(&mut s, FmMsg::SyncRun(id)).is_empty(),
        "nothing runs before the preview"
    );
    assert!(fs(&s).sync.is_some());
    let plan = SyncPlan {
        upload: vec![
            item("site/", true, 0, false),
            item("site/a.txt", false, 3, true),
        ],
        download: vec![],
        delete_left: vec![],
        delete_right: vec![Gone {
            dir: "/home/ops".into(),
            entry: entry("logs", true, 0, 1),
            label: "logs/".into(),
        }],
    };
    send(
        &mut s,
        FmMsg::SyncPlanned {
            id,
            result: Ok(plan),
        },
    );
    let fx = update(&mut s, Msg::Files(FmMsg::SyncRun(id)), Instant::now());
    let files: Vec<&FmEffect> = fx
        .iter()
        .filter_map(|e| match e {
            Effect::Files(f) => Some(f),
            _ => None,
        })
        .collect();
    assert!(
        files
            .iter()
            .any(|e| matches!(e, FmEffect::Run { items, decisions, .. }
        if items.len() == 2 && decisions.get(&1) == Some(&Decision::Overwrite)))
    );
    assert!(files.iter().any(
        |e| matches!(e, FmEffect::Op { side: Side::Remote, op: FileOp::Delete { dir, items }, .. }
        if dir == "/home/ops" && items[0].name == "logs")
    ));
    assert!(
        files
            .iter()
            .any(|e| matches!(e, FmEffect::Log(l) if l.title.contains("Synchronize: delete"))),
        "the delete is in the history"
    );
    assert!(fs(&s).sync.is_none());
    assert_eq!(fs(&s).transfers.len(), 1);
    assert_eq!(fs(&s).transfers[0].state, TState::Running);
}

#[test]
fn synchronize_needs_sftp() {
    let (mut s, id) = opened(Mode::Fallback);
    send(&mut s, FmMsg::SyncOpen(id));
    assert!(fs(&s).sync.is_none());
    assert!(fs(&s).notice.as_deref().unwrap().contains("SFTP"));
}

#[test]
fn diff_opens_both_files_side_by_side_in_the_editor() {
    let (mut s, id) = opened(Mode::Sftp);
    // One file selected, the same name in the other pane.
    select(&mut s, Side::Local, &["notes.txt"]);
    let fx = send(&mut s, FmMsg::Diff(id));
    let loads: Vec<(Side, String)> = fx
        .iter()
        .filter_map(|e| match e {
            FmEffect::Load { side, path, .. } => Some((*side, path.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        loads,
        [
            (Side::Local, local_join("/home/me", "notes.txt")),
            (Side::Remote, "/home/ops/notes.txt".into())
        ]
    );
    let (a, b) = fs(&s).editor.compare.unwrap();
    assert_eq!(fs(&s).editor.active, Some(a));
    // Closing one of them leaves the compare; the other tab stays.
    send(
        &mut s,
        FmMsg::Editor {
            id,
            msg: crate::editor::EdMsg::Close(b),
        },
    );
    assert!(fs(&s).editor.compare.is_none());
    // A folder, or nothing to pair with: say how to use it.
    select(&mut s, Side::Local, &["site"]);
    send(&mut s, FmMsg::Diff(id));
    assert!(
        fs(&s)
            .notice
            .as_deref()
            .unwrap()
            .contains("select one file")
    );
}

#[test]
fn a_folder_link_shows_the_folder_it_opened() {
    // #134: the runtime lists a junction at its target; the pane shows that path.
    let (mut s, id) = opened(Mode::Sftp);
    let fx = send(
        &mut s,
        FmMsg::Enter {
            id,
            side: Side::Local,
            name: "site".into(),
        },
    );
    assert!(matches!(&fx[..], [FmEffect::List { .. }]));
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Local,
            result: Ok(("/home/me/real-site".into(), vec![])),
        },
    );
    assert_eq!(fs(&s).local.path, "/home/me/real-site");
    assert_eq!(draft(&mut s).local_path, "/home/me/real-site");
}

/// Rows of the pane, as the view gives them to the keys (#250).
const ROWS: [&str; 6] = ["..", "alpha", "beta", "Bravo", "carl", "delta"];

fn picked(d: &FileDraft) -> Vec<&str> {
    d.selected(Side::Local).iter().map(String::as_str).collect()
}

fn at(d: &FileDraft) -> &str {
    d.cursor.get(&Side::Local).map_or("", |(n, _)| n)
}

#[test]
fn keys_move_the_cursor_and_select() {
    let l = Side::Local;
    let mut d = FileDraft::default();
    // The first key goes to the first row; `..` is highlighted, not selected.
    d.move_cursor(l, &ROWS, Move::Down, false, false);
    assert_eq!((at(&d), picked(&d)), ("..", vec![]));
    assert!(d.parent_selected.contains(&l));
    d.move_cursor(l, &ROWS, Move::Down, false, false);
    assert_eq!((at(&d), picked(&d)), ("alpha", vec!["alpha"]));
    assert!(d.parent_selected.is_empty());
    assert_eq!(d.scroll_to, Some(l));
    // Shift extends from there and shrinks again.
    d.move_cursor(l, &ROWS, Move::Down, false, true);
    d.move_cursor(l, &ROWS, Move::Down, false, true);
    assert_eq!(picked(&d), ["Bravo", "alpha", "beta"]);
    d.move_cursor(l, &ROWS, Move::Up, false, true);
    assert_eq!(picked(&d), ["alpha", "beta"]);
    // Up over the anchor to `..`: never part of the selection.
    d.move_cursor(l, &ROWS, Move::Home, false, true);
    assert_eq!((at(&d), picked(&d)), ("..", vec!["alpha"]));
    // Ctrl moves only the cursor; Ctrl+Space takes rows in and out.
    d.move_cursor(l, &ROWS, Move::End, true, false);
    assert_eq!((at(&d), picked(&d)), ("delta", vec!["alpha"]));
    d.toggle_cursor(l);
    assert_eq!(picked(&d), ["alpha", "delta"]);
    d.toggle_cursor(l);
    assert_eq!(picked(&d), ["alpha"]);
    d.invert(l, &ROWS);
    assert_eq!(picked(&d), ["Bravo", "beta", "carl", "delta"]);
    d.select_all(l, &ROWS);
    assert_eq!(picked(&d).len(), 5);
    // Pages, and the ends.
    d.page_rows.insert(l, 3);
    d.move_cursor(l, &ROWS, Move::Home, false, false);
    d.move_cursor(l, &ROWS, Move::PageDown, false, false);
    assert_eq!(at(&d), "Bravo");
    d.move_cursor(l, &ROWS, Move::PageDown, false, false);
    d.move_cursor(l, &ROWS, Move::Down, false, false);
    assert_eq!(at(&d), "delta");
    d.move_cursor(l, &ROWS, Move::PageUp, false, false);
    assert_eq!(at(&d), "beta");
    // The row is gone (deleted): Down takes the one in its place.
    let left = ["..", "alpha", "Bravo", "carl"];
    d.move_cursor(l, &left, Move::Down, false, false);
    assert_eq!(at(&d), "Bravo");
    // Nothing shown: nothing happens.
    d.move_cursor(l, &[], Move::Down, false, false);
    assert_eq!(at(&d), "Bravo");
}

#[test]
fn typing_letters_jumps_to_the_name() {
    let l = Side::Local;
    let mut d = FileDraft::default();
    let t0 = Instant::now();
    let ms = |n| t0 + std::time::Duration::from_millis(n);
    d.type_to(l, &ROWS, "b", t0);
    assert_eq!(picked(&d), ["beta"]);
    // The same letter again: the next one; and round to the first.
    d.type_to(l, &ROWS, "b", ms(200));
    assert_eq!(at(&d), "Bravo");
    d.type_to(l, &ROWS, "b", ms(400));
    assert_eq!(at(&d), "beta");
    // More letters narrow it down; after a pause a new name starts.
    d.type_to(l, &ROWS, "B", ms(2000));
    d.type_to(l, &ROWS, "r", ms(2200));
    assert_eq!(at(&d), "Bravo");
    d.type_to(l, &ROWS, "d", ms(4000));
    assert_eq!(at(&d), "delta");
    // No such name, a space alone, or a dot (never `..`): it stays.
    for (n, x) in [(6000, "z"), (8000, " "), (10_000, ".")] {
        d.type_to(l, &ROWS, x, ms(n));
        assert_eq!(at(&d), "delta");
    }
    let spaced = ["my file", "myfile"];
    d.type_to(l, &spaced, "my", ms(12_000));
    d.type_to(l, &spaced, " ", ms(12_100));
    assert_eq!(at(&d), "my file");
}

#[test]
fn up_puts_the_cursor_on_the_folder_left() {
    let (mut s, id) = opened(Mode::Sftp);
    assert_eq!(draft(&mut s).active, Some(Side::Local), "keys work at once");
    let side = Side::Remote;
    send(&mut s, FmMsg::Up { id, side });
    let home = vec![entry("ann", true, 0, 1), entry("ops", true, 0, 1)];
    let result = Ok(("/home".to_string(), home));
    send(&mut s, FmMsg::Listed { id, side, result });
    let d = draft(&mut s);
    assert_eq!(d.selected(side).iter().collect::<Vec<_>>(), ["ops"]);
    assert_eq!(d.open_target(side).as_deref(), Some("ops"));
    // Another folder: no cursor, nothing selected.
    let name = "ann".to_string();
    send(&mut s, FmMsg::Enter { id, side, name });
    let d = draft(&mut s);
    assert_eq!((d.open_target(side), d.selected(side).len()), (None, 0));
}

#[test]
fn status_row_counts_and_keeps_the_space_of_its_folder() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Local;
    let text = |s: &State, sel: &[&str]| {
        let sel = sel.iter().map(|n| n.to_string()).collect();
        fs(s).local.status_text(2, &sel)
    };
    assert_eq!(text(&s, &[]), "2 of 3 items");
    assert_eq!(text(&s, &["notes.txt"]), "2 of 3 items · 1 selected, 5 B");
    assert_eq!(
        text(&s, &["notes.txt", "site"]),
        "2 of 3 items · 2 selected, 5 B (1 folder not counted)"
    );
    assert_eq!(
        text(&s, &["site"]),
        "2 of 3 items · 1 selected (1 folder not counted)"
    );
    let space = Some(telepad_domain::files::Space { free: 1, total: 2 });
    let msg = |path: &str| FmMsg::Space {
        id,
        side,
        path: path.into(),
        space,
    };
    send(&mut s, msg("/elsewhere"));
    assert_eq!(fs(&s).local.space, None, "an answer for a folder left");
    send(&mut s, msg("/home/me"));
    assert_eq!(fs(&s).local.space, space);
    let result = Ok(("/mnt".to_string(), vec![]));
    send(&mut s, FmMsg::Listed { id, side, result });
    assert_eq!(fs(&s).local.space, None, "another folder: not known yet");
}

/// Answer the last listing of a pane (#249).
fn listed(s: &mut State, id: FmId, side: Side, path: &str, names: &[&str]) -> Vec<FmEffect> {
    let v = names.iter().map(|n| entry(n, true, 0, 1)).collect();
    let result = Ok((path.to_string(), v));
    send(s, FmMsg::Listed { id, side, result })
}

fn lists(fx: &[FmEffect]) -> Vec<&str> {
    fx.iter()
        .filter_map(|e| match e {
            FmEffect::List { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn back_and_forward_follow_the_folders_shown() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let go = |back| FmMsg::Go { id, side, back };
    let nav = |path: &str| FmMsg::Navigate {
        id,
        side,
        path: path.into(),
    };
    assert!(send(&mut s, go(true)).is_empty(), "nothing before");
    send(&mut s, nav("/srv"));
    listed(&mut s, id, side, "/srv", &["www"]);
    send(&mut s, nav("/srv/www"));
    // Not while the folder is still being listed.
    assert!(send(&mut s, go(true)).is_empty());
    listed(&mut s, id, side, "/srv/www", &[]);
    assert_eq!(fs(&s).remote.back, ["/home/ops", "/srv"]);
    // Refresh is no step.
    send(&mut s, FmMsg::Refresh { id, side });
    listed(&mut s, id, side, "/srv/www", &[]);
    assert_eq!(fs(&s).remote.back.len(), 2);

    assert_eq!(lists(&send(&mut s, go(true))), ["/srv"]);
    listed(&mut s, id, side, "/srv", &["www"]);
    assert_eq!(fs(&s).remote.forward, ["/srv/www"]);
    // Back to the parent: the cursor is on the folder come from.
    assert_eq!(draft(&mut s).open_target(side).as_deref(), Some("www"));
    send(&mut s, go(true));
    listed(&mut s, id, side, "/home/ops", &[]);
    assert_eq!(lists(&send(&mut s, go(false))), ["/srv"]);
    listed(&mut s, id, side, "/srv", &["www"]);
    assert_eq!(fs(&s).remote.back, ["/home/ops"]);
    assert_eq!(fs(&s).remote.forward, ["/srv/www"]);
    // The other pane has its own; a new folder ends Forward.
    assert!(fs(&s).local.back.is_empty());
    send(&mut s, nav("/etc"));
    listed(&mut s, id, side, "/etc", &[]);
    assert!(fs(&s).remote.forward.is_empty());

    // A folder that is gone stays an error and is not tried again.
    send(&mut s, go(true));
    let result = Err("No such file or folder".to_string());
    send(&mut s, FmMsg::Listed { id, side, result });
    let p = &fs(&s).remote;
    assert_eq!((p.path.as_str(), p.error.is_some()), ("/etc", true));
    assert_eq!(p.back, ["/home/ops"]);
}

#[test]
fn a_path_is_split_into_its_folders() {
    let parts = |local, p: &str| -> Vec<String> {
        crumbs(local, p)
            .into_iter()
            .map(|(n, full)| format!("{n}={full}"))
            .collect()
    };
    assert_eq!(parts(false, "/"), ["/=/"]);
    assert_eq!(
        parts(false, "/srv/my app"),
        ["/=/", "srv=/srv", "my app=/srv/my app"]
    );
    // A backslash is part of a name on a host.
    assert_eq!(parts(false, r"/a\b"), ["/=/", r"a\b=/a\b"]);
    if cfg!(windows) {
        assert_eq!(
            parts(true, r"C:\Users\me"),
            [r"C:\=C:\", r"Users=C:\Users", r"me=C:\Users\me"]
        );
        let unc = parts(true, r"\\nas\share\x");
        assert_eq!(unc.last().unwrap(), r"x=\\nas\share\x");
        assert_eq!(unc.len(), 2, "{unc:?}");
    } else {
        assert_eq!(parts(true, "/srv/www"), ["/=/", "srv=/srv", "www=/srv/www"]);
    }
}

#[test]
fn favorites_and_visited_folders_are_kept_per_computer() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let saved = |fx: &[FmEffect]| -> Vec<(String, telepad_domain::files::places::Places)> {
        fx.iter()
            .filter_map(|e| match e {
                FmEffect::SavePlaces { alias, places } => Some((alias.clone(), places.clone())),
                _ => None,
            })
            .collect()
    };
    // Opened folders are remembered under the computer they are on.
    let local = telepad_domain::config::LOCAL_ALIAS;
    assert_eq!(s.model.file_places[local].recent, ["/home/me"]);
    assert_eq!(s.model.file_places["web1"].recent, ["/home/ops"]);
    let v = saved(&listed(&mut s, id, side, "/srv", &["www"]));
    assert_eq!(v[0].0, "web1");
    assert_eq!(v[0].1.recent, ["/srv", "/home/ops"]);
    assert!(saved(&listed(&mut s, id, side, "/srv", &["www"])).is_empty());

    let add = |path: &str| FmMsg::AddFavorite {
        id,
        side,
        path: path.into(),
    };
    let v = saved(&send(&mut s, add("/srv/www")));
    assert_eq!((v[0].0.as_str(), v[0].1.favorites.len()), ("web1", 1));
    assert_eq!(v[0].1.favorites[0].name, "www");
    assert!(send(&mut s, add("/srv/www")).is_empty(), "once");
    send(&mut s, add("/var/log"));
    assert!(s.model.file_places[local].favorites.is_empty());

    // Rename and reorder in the dialog; an empty name becomes the folder's.
    send(&mut s, FmMsg::EditFavorites { id, side });
    let rows = &mut draft(&mut s).fav_form.as_mut().unwrap().1;
    rows.swap(0, 1);
    rows[0].name = "  ".into();
    rows[1].name = " Site ".into();
    let v = saved(&send(&mut s, FmMsg::SaveFavorites(id)));
    let names: Vec<&str> = v[0].1.favorites.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["log", "Site"]);
    assert!(draft(&mut s).fav_form.is_none());

    // A favorite that is gone says so and can be removed.
    let path = "/srv/www".to_string();
    let open = FmMsg::OpenFavorite {
        id,
        side,
        path: path.clone(),
    };
    assert_eq!(lists(&send(&mut s, open)), ["/srv/www"]);
    let result = Err("No such file or folder".to_string());
    send(&mut s, FmMsg::Listed { id, side, result });
    assert_eq!(fs(&s).remote.gone.as_deref(), Some("/srv/www"));
    assert_eq!(fs(&s).remote.path, "/srv");
    let v = saved(&send(&mut s, FmMsg::RemoveFavorite { id, side, path }));
    assert_eq!(v[0].1.favorites.len(), 1);
    let p = &fs(&s).remote;
    assert_eq!((&p.gone, &p.error), (&None, &None));
    // The same error for a typed path offers nothing to remove.
    let path = "/nope".to_string();
    send(&mut s, FmMsg::Navigate { id, side, path });
    let result = Err("No such file or folder".to_string());
    send(&mut s, FmMsg::Listed { id, side, result });
    assert_eq!(fs(&s).remote.gone, None);
}

#[test]
fn favorites_follow_a_renamed_host_and_not_a_deleted_one() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let path = "/srv".to_string();
    send(&mut s, FmMsg::AddFavorite { id, side, path });
    let mut host = s.model.hosts[0].entry.clone();
    host.alias = "web-renamed".parse().unwrap();
    let load = |s: &mut State, hosts| {
        let msg = Msg::HostsLoaded {
            refused: vec![],
            hosts: Ok(hosts),
            ssh_config_error: None,
        };
        update(s, msg, Instant::now());
    };
    load(&mut s, vec![host]);
    assert!(s.model.file_places["web-renamed"].is_favorite("/srv"));
    assert!(!s.model.file_places.contains_key("web1"));
    let path = "/etc".to_string();
    let fx = send(&mut s, FmMsg::AddFavorite { id, side, path });
    assert!(matches!(&fx[..], [FmEffect::SavePlaces { alias, .. }] if alias == "web-renamed"));
    // Deleted while its window is open: nothing is written for it any more.
    load(&mut s, vec![]);
    let path = "/var".to_string();
    assert!(send(&mut s, FmMsg::AddFavorite { id, side, path }).is_empty());
}

/// The one PlanBetween of these effects: (from, to, job).
fn planned_job(fx: &[FmEffect]) -> (String, String, telepad_domain::files::between::Job) {
    let v: Vec<_> = fx
        .iter()
        .filter_map(|e| match e {
            FmEffect::PlanBetween { from, to, job, .. } => {
                Some((from.alias.to_string(), to.alias.to_string(), job.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(v.len(), 1, "{fx:?}");
    v[0].clone()
}

#[test]
fn copied_and_cut_items_are_pasted_into_the_folder_shown() {
    let (mut s, id) = opened(Mode::Sftp);
    let (l, r) = (Side::Local, Side::Remote);
    let local = telepad_domain::config::LOCAL_ALIAS;
    assert!(
        send(
            &mut s,
            FmMsg::Clip {
                id,
                side: l,
                cut: false
            }
        )
        .is_empty(),
        "nothing selected"
    );
    select(&mut s, l, &["notes.txt", "site"]);
    let fx = send(
        &mut s,
        FmMsg::Clip {
            id,
            side: l,
            cut: false,
        },
    );
    let [FmEffect::CopyText(text)] = &fx[..] else {
        panic!("{fx:?}")
    };
    let text = text.clone();
    assert_eq!(text.lines().count(), 2, "the paths, for other programs");
    let fx = send(&mut s, FmMsg::Paste { id, side: r });
    assert!(matches!(&fx[..], [FmEffect::ReadClipboard { .. }]));
    let pasted = |side, files: &[&str], text: &str| FmMsg::Pasted {
        id,
        side,
        files: files.iter().map(|f| f.to_string()).collect(),
        text: text.into(),
    };
    // Windows gives the lines back with CRLF.
    let crlf = text.replace('\n', "\r\n");
    let (from, to, job) = planned_job(&send(&mut s, pasted(r, &[], &crlf)));
    assert_eq!((from.as_str(), to.as_str()), (local, "web1"));
    assert!(!job.mv && !job.same && !job.to_local && job.sources.len() == 2);
    assert_eq!(job.dest, "/home/ops");
    assert!(
        s.model.file_clip.is_some(),
        "copied items can be pasted again"
    );
    // Something else was copied since: that counts, not the old items.
    let fx = send(&mut s, pasted(r, &[], "select 1"));
    assert!(fx.is_empty());
    assert!(
        fs(&s)
            .notice
            .as_deref()
            .unwrap()
            .starts_with("Nothing to paste")
    );
    let (from, _, job) = planned_job(&send(&mut s, pasted(r, &["/tmp/a.txt"], "")));
    assert_eq!((from.as_str(), job.mv), (local, false));

    // Cut on the host, paste on this computer: a move, once.
    select(&mut s, r, &["notes.txt"]);
    send(
        &mut s,
        FmMsg::Clip {
            id,
            side: r,
            cut: true,
        },
    );
    let (from, to, job) = planned_job(&send(&mut s, pasted(l, &[], "/home/ops/notes.txt")));
    assert_eq!((from.as_str(), to.as_str()), ("web1", local));
    assert!(job.mv && job.to_local);
    assert!(s.model.file_clip.is_none());
}

#[test]
fn a_move_runs_after_its_questions_and_lists_both_folders() {
    let (mut s, id) = opened(Mode::Sftp);
    let (l, r) = (Side::Local, Side::Remote);
    select(&mut s, l, &["notes.txt"]);
    planned_job(&send(&mut s, FmMsg::MoveOver { id, side: l }));
    let transfer = fs(&s).transfers[0].id;
    assert!(fs(&s).transfers[0].title.starts_with("Move notes.txt"));
    // The file is there: nothing moves before the answer.
    let result = Ok(vec![item("notes.txt", false, 5, true)]);
    assert!(
        send(
            &mut s,
            FmMsg::Planned {
                id,
                transfer,
                result
            }
        )
        .is_empty()
    );
    assert!(fs(&s).ask.is_some());
    let decision = Decision::Overwrite;
    send(&mut s, FmMsg::AskAll { id, decision });
    let fx = send(&mut s, FmMsg::AskStart(id));
    assert!(matches!(&fx[..], [FmEffect::RunBetween { decisions, .. }] if decisions.len() == 1));
    let outcome = telepad_domain::files::between::Outcome {
        copied: 1,
        kept: vec!["/home/me/site".into()],
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::Relocated {
            id,
            transfer,
            outcome,
        },
    );
    assert!(fs(&s).transfers[0].errors[0].contains("the folder stays"));
    let result = Ok((1, 0, 0));
    let fx = send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer,
            result,
        },
    );
    assert_eq!(
        lists(&fx),
        ["/home/me", "/home/ops"],
        "where it was, where it is"
    );
    let h = fs(&s).history.last().unwrap();
    assert!(h.title.starts_with("Move notes.txt"), "{}", h.title);

    // Folders to a host are asked about first; Cancel moves nothing.
    select(&mut s, l, &["site"]);
    let fx = send(&mut s, FmMsg::MoveOver { id, side: l });
    assert!(fx.is_empty());
    let kind = &fs(&s).dialog.as_ref().unwrap().kind;
    assert!(matches!(kind, DialogKind::MoveFolders(m) if m.to == r));
    send(&mut s, FmMsg::CloseDialog(id));
    assert_eq!(fs(&s).transfers.len(), 1);
    send(&mut s, FmMsg::MoveOver { id, side: l });
    let (_, _, job) = planned_job(&send(&mut s, FmMsg::Confirm(id)));
    assert!(job.mv && fs(&s).dialog.is_none());
}

#[test]
fn moves_inside_one_computer_keep_every_byte_and_folder() {
    let (mut s, id) = opened(Mode::Sftp);
    let r = Side::Remote;
    send(
        &mut s,
        FmMsg::OptionsLoaded {
            id,
            opts: telepad_domain::files::transfer::Options {
                newer_only: true,
                exclude: vec!["logs".into()],
                ..Default::default()
            },
        },
    );
    let drop = |names: &[&str], into: Option<&str>, mv| FmMsg::Drop {
        id,
        from: r,
        names: names.iter().map(|n| n.to_string()).collect(),
        to: r,
        into: into.map(str::to_string),
        mv,
    };
    let (from, to, job) = planned_job(&send(&mut s, drop(&["notes.txt"], Some("logs"), true)));
    assert_eq!((from.as_str(), to.as_str()), ("web1", "web1"));
    assert_eq!(job.dest, "/home/ops/logs");
    assert!(job.same && job.mv && job.opts.exclude.is_empty() && !job.opts.newer_only);
    let (_, _, job) = planned_job(&send(&mut s, drop(&["notes.txt"], Some(".."), false)));
    assert_eq!(job.dest, "/home");
    // Where it is already.
    assert!(send(&mut s, drop(&["notes.txt"], None, true)).is_empty());
    assert!(fs(&s).notice.as_deref().unwrap().contains("already"));
    // Duplicate: a copy into its own folder.
    select(&mut s, r, &["notes.txt"]);
    let (_, _, job) = planned_job(&send(&mut s, FmMsg::Duplicate { id, side: r }));
    assert!(job.same && !job.mv && job.dest == "/home/ops");
    // Into a new folder: one operation with a checked name.
    let op = OpKind::MoveToNew;
    send(&mut s, FmMsg::Ask { id, side: r, op });
    draft(&mut s).name = "a/b".into();
    assert!(send(&mut s, FmMsg::Confirm(id)).is_empty());
    draft(&mut s).name = "old".into();
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Op { op: FileOp::MoveToNew { name, items, .. }, .. }]
            if name == "old" && items == &["notes.txt"]
    ));
}

#[test]
fn pasting_and_moving_need_sftp_on_the_host() {
    let (mut s, id) = opened(Mode::Fallback);
    let r = Side::Remote;
    select(&mut s, r, &["notes.txt"]);
    assert_eq!(relocate_blocked(fs(&s), r), Some("Needs SFTP on the host"));
    assert_eq!(relocate_blocked(fs(&s), Side::Local), None);
    for m in [
        FmMsg::MoveOver { id, side: r },
        FmMsg::Duplicate { id, side: r },
    ] {
        assert!(send(&mut s, m).is_empty());
        assert!(fs(&s).notice.as_deref().unwrap().contains("needs SFTP"));
        assert!(fs(&s).transfers.is_empty());
    }
}

#[test]
fn items_move_between_the_windows_of_two_hosts() {
    let mut s = State::default();
    let host = |n: i64| HostEntry {
        id: Some(n),
        hostname: "192.0.2.10".into(),
        ..HostEntry::new(format!("web{n}").parse().unwrap())
    };
    let msg = Msg::HostsLoaded {
        refused: vec![],
        hosts: Ok(vec![host(1), host(2)]),
        ssh_config_error: None,
    };
    update(&mut s, msg, Instant::now());
    let r = Side::Remote;
    for (id, alias) in [(1, "web1"), (2, "web2")] {
        send(&mut s, FmMsg::Open(alias.into()));
        assert_eq!(s.model.files[id as usize - 1].id, id);
        send(
            &mut s,
            FmMsg::Connected {
                id,
                result: Ok((Mode::Sftp, format!("/{alias}"), None)),
                local_home: "/home/me".into(),
            },
        );
        let v = vec![entry("a.txt", false, 1, 1)];
        let result = Ok((format!("/{alias}"), v));
        send(
            &mut s,
            FmMsg::Listed {
                id,
                side: r,
                result,
            },
        );
    }
    let d = s.drafts.files.get_mut(&1).unwrap();
    d.selected_remote.insert("a.txt".into());
    send(
        &mut s,
        FmMsg::Clip {
            id: 1,
            side: r,
            cut: true,
        },
    );
    let m = FmMsg::Pasted {
        id: 2,
        side: r,
        files: vec![],
        text: "/web1/a.txt".into(),
    };
    let (from, to, job) = planned_job(&send(&mut s, m));
    assert_eq!((from.as_str(), to.as_str()), ("web1", "web2"));
    assert!(job.mv && !job.same);
    let transfer = s.model.files[1].transfers[0].id;
    let result = Ok((1, 0, 0));
    let fx = send(
        &mut s,
        FmMsg::Finished {
            id: 2,
            transfer,
            result,
        },
    );
    assert_eq!(lists(&fx), ["/web1", "/web2"], "both windows");
    // Both hosts' histories tell.
    for f in &s.model.files {
        assert!(
            f.history
                .last()
                .unwrap()
                .title
                .starts_with("Move a.txt from web1")
        );
        assert_eq!(f.history.last().unwrap().host, f.host.alias);
    }
}

fn renamed(from: &str, to: &str) -> telepad_domain::files::undo::Change {
    telepad_domain::files::undo::Change::Renamed {
        from: from.into(),
        to: to.into(),
        as_left: None,
    }
}

fn report(changes: Vec<telepad_domain::files::undo::Change>) -> telepad_domain::files::ops::Report {
    telepad_domain::files::ops::Report {
        done: changes.len(),
        changes,
        ..Default::default()
    }
}

/// Rename notes.txt on the host, as far as its answer.
fn rename_done(s: &mut State, id: FmId, to: &str) {
    let side = Side::Remote;
    select(s, side, &["notes.txt"]);
    let op = OpKind::Rename;
    send(s, FmMsg::Ask { id, side, op });
    draft(s).name = to.into();
    send(s, FmMsg::Confirm(id));
    let c = renamed("/home/ops/notes.txt", &format!("/home/ops/{to}"));
    let result = Ok((report(vec![c]), Some(to.to_string())));
    send(s, FmMsg::OpDone { id, side, result });
}

#[test]
fn operations_are_undone_and_made_again_by_name() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    assert!(send(&mut s, FmMsg::Undo(id)).is_empty(), "nothing yet");
    rename_done(&mut s, id, "old.txt");
    assert_eq!(fs(&s).undo[0].label, "Rename notes.txt → old.txt");
    let fx = send(&mut s, FmMsg::Undo(id));
    let [
        FmEffect::Op {
            side: Side::Remote,
            op: FileOp::Undo {
                changes,
                redo: false,
            },
            ..
        },
    ] = &fx[..]
    else {
        panic!("{fx:?}")
    };
    let changes = changes.clone();
    assert!(send(&mut s, FmMsg::Undo(id)).is_empty(), "one at a time");
    let result = Ok(report(changes));
    let fx = send(&mut s, FmMsg::Undone { id, result });
    assert_eq!(lists(&fx), ["/home/ops"], "the host's pane again");
    let h = fs(&s).history.last().unwrap();
    assert_eq!(h.title, "Undo: Rename notes.txt → old.txt");
    assert!(fs(&s).undo.is_empty() && fs(&s).redo.len() == 1);
    // Made again, it can be undone again.
    let fx = send(&mut s, FmMsg::Redo(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Op {
            op: FileOp::Undo { redo: true, .. },
            ..
        }]
    ));
    let result = Ok(report(vec![renamed("/a", "/b")]));
    send(&mut s, FmMsg::Undone { id, result });
    assert!(fs(&s).undo.len() == 1 && fs(&s).redo.is_empty());

    // Refused: said why, written down, and not offered again.
    send(&mut s, FmMsg::Undo(id));
    let result = Ok(telepad_domain::files::ops::Report {
        errors: vec!["/home/ops/old.txt: it was changed since".into()],
        ..Default::default()
    });
    send(&mut s, FmMsg::Undone { id, result });
    assert!(fs(&s).op_errors[0].starts_with("Undo refused"));
    assert!(fs(&s).undo.is_empty() && fs(&s).redo.is_empty());
    assert!(
        fs(&s)
            .history
            .last()
            .unwrap()
            .error
            .contains("changed since")
    );

    // A new operation ends what could be made again.
    rename_done(&mut s, id, "x.txt");
    send(&mut s, FmMsg::Undo(id));
    let result = Ok(report(vec![renamed("/a", "/b")]));
    send(&mut s, FmMsg::Undone { id, result });
    assert_eq!(fs(&s).redo.len(), 1);
    rename_done(&mut s, id, "y.txt");
    assert!(fs(&s).redo.is_empty());
    // What changed nothing that can be undone is not listed.
    let n = fs(&s).undo.len();
    let result = Ok((report(vec![]), None));
    send(&mut s, FmMsg::OpDone { id, side, result });
    assert_eq!(fs(&s).undo.len(), n);
}

#[test]
fn a_move_by_rename_can_be_undone() {
    let (mut s, id) = opened(Mode::Sftp);
    let r = Side::Remote;
    let m = FmMsg::Drop {
        id,
        from: r,
        names: vec!["notes.txt".into()],
        to: r,
        into: Some("logs".into()),
        mv: true,
    };
    planned_job(&send(&mut s, m));
    let transfer = fs(&s).transfers[0].id;
    let outcome = telepad_domain::files::between::Outcome {
        copied: 1,
        renamed: vec![renamed("/home/ops/notes.txt", "/home/ops/logs/notes.txt")],
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::Relocated {
            id,
            transfer,
            outcome,
        },
    );
    let step = &fs(&s).undo[0];
    assert_eq!((step.side, step.label.as_str()), (r, "Move notes.txt"));
}

#[test]
fn local_deletes_go_to_the_bin_and_ask_when_it_refuses() {
    let (mut s, id) = opened(Mode::Sftp);
    let forever = |s: &State| match &fs(s).dialog.as_ref().unwrap().kind {
        DialogKind::Delete { forever, .. } => *forever,
        k => panic!("{k:?}"),
    };
    let ask = |s: &mut State, side, op| {
        select(s, side, &["notes.txt"]);
        send(s, FmMsg::Ask { id, side, op });
    };
    // A host has no bin; Shift+Del does without it here.
    ask(&mut s, Side::Remote, OpKind::Delete);
    assert!(forever(&s));
    send(&mut s, FmMsg::CloseDialog(id));
    ask(&mut s, Side::Local, OpKind::DeleteForever);
    assert!(forever(&s));
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Op {
            op: FileOp::Delete { .. },
            ..
        }]
    ));
    send(&mut s, FmMsg::CloseDialog(id));

    let side = Side::Local;
    ask(&mut s, side, OpKind::Delete);
    assert!(!forever(&s));
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Op {
            op: FileOp::Recycle { .. },
            ..
        }]
    ));
    let e = entry("notes.txt", false, 5, 100);
    let result = Ok((
        telepad_domain::files::ops::Report {
            refused: vec![(e, "the item is too large for the Recycle Bin".into())],
            ..Default::default()
        },
        None,
    ));
    send(&mut s, FmMsg::OpDone { id, side, result });
    // Still there, and asked about with the reason.
    match &fs(&s).dialog.as_ref().unwrap().kind {
        DialogKind::Delete {
            items,
            forever: true,
            refused,
            ..
        } => assert!(items.len() == 1 && refused[0].contains("too large")),
        k => panic!("{k:?}"),
    }
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(
        &fx[..],
        [FmEffect::Op {
            op: FileOp::Delete { .. },
            ..
        }]
    ));
}

#[test]
fn several_items_are_renamed_by_rule() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Local;
    let op = OpKind::Rename;
    assert_eq!(op_blocked(fs(&s), 0, side, op), Some("Select items first"));
    select(&mut s, side, &["notes.txt", "site"]);
    send(&mut s, FmMsg::Ask { id, side, op });
    // As listed: folders first, which the numbers follow.
    match &fs(&s).dialog.as_ref().unwrap().kind {
        DialogKind::BatchRename { items } => {
            let v: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(v, ["site", "notes.txt"]);
        }
        k => panic!("{k:?}"),
    }
    assert!(
        send(&mut s, FmMsg::Confirm(id)).is_empty(),
        "nothing changes yet"
    );
    draft(&mut s).batch.find = ".*".into();
    draft(&mut s).batch.regex = true;
    draft(&mut s).batch.replace = "x".into();
    draft(&mut s).batch.extension = true;
    let d = draft(&mut s).clone();
    let l = batch_preview(fs(&s), &d).unwrap().unwrap();
    assert!(l.iter().all(|l| l.state.conflict()), "both x: {l:?}");
    assert!(send(&mut s, FmMsg::Confirm(id)).is_empty(), "no conflicts");
    draft(&mut s).batch = telepad_domain::files::batch::Rules {
        number: true,
        ..Default::default()
    };
    let fx = send(&mut s, FmMsg::Confirm(id));
    let [
        FmEffect::Op {
            op: FileOp::RenameMany { dir, pairs },
            ..
        },
    ] = &fx[..]
    else {
        panic!("{fx:?}")
    };
    let p = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(dir, "/home/me");
    assert_eq!(
        pairs,
        &[p("site", "site_001"), p("notes.txt", "notes_002.txt")]
    );
    // One failed: the other is written down, selected and can be undone.
    let result = Ok((
        telepad_domain::files::ops::Report {
            done: 1,
            errors: vec!["site: denied".into()],
            changes: vec![telepad_domain::files::undo::Change::RenamedMany {
                dir: "/home/me".into(),
                items: vec![("notes.txt".into(), "notes_002.txt".into(), None)],
            }],
            ..Default::default()
        },
        None,
    ));
    send(&mut s, FmMsg::OpDone { id, side, result });
    let h = fs(&s).history.last().unwrap();
    assert!(
        h.detail.contains("notes.txt → notes_002.txt"),
        "{}",
        h.detail
    );
    assert!(h.error.contains("site: denied"));
    assert_eq!(fs(&s).op_errors, ["site: denied"]);
    assert_eq!(fs(&s).undo.last().unwrap().label, "Rename 1 items");
    assert!(draft(&mut s).selected(side).contains("notes_002.txt"));
}

fn tab_ids(s: &State, side: Side) -> Vec<u64> {
    fs(s).pane_tabs(side).iter().map(|t| t.id).collect()
}

fn tab_paths(s: &State, side: Side) -> Vec<String> {
    let f = fs(s);
    (0..f.pane_tabs(side).len())
        .map(|i| f.tab_path(side, i).to_string())
        .collect()
}

#[test]
fn each_pane_has_tabs_that_keep_their_own_state() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    select(&mut s, side, &["notes.txt"]);
    draft(&mut s).remote_filter = "no".into();
    // Ctrl+Enter on a folder: a new tab, shown and listed.
    let path = Some("/home/ops/logs".to_string());
    let fx = send(
        &mut s,
        FmMsg::TabNew {
            id,
            side,
            path,
            show: true,
        },
    );
    assert_eq!(lists(&fx), ["/home/ops/logs"]);
    assert_eq!(tab_paths(&s, side), ["/home/ops", "/home/ops/logs"]);
    assert_eq!(fs(&s).shown_tab(side), 1);
    assert!(draft(&mut s).selected(side).is_empty() && draft(&mut s).remote_filter.is_empty());
    listed(&mut s, id, side, "/home/ops/logs", &["old"]);
    // Back to the first: its selection and filter come back, it is listed again.
    let first = tab_ids(&s, side)[0];
    let fx = send(
        &mut s,
        FmMsg::TabShow {
            id,
            side,
            tab: first,
        },
    );
    assert_eq!(lists(&fx), ["/home/ops"]);
    let d = draft(&mut s);
    assert_eq!(
        (d.remote_filter.as_str(), d.selected(side).len()),
        ("no", 1)
    );
    assert!(
        fs(&s).local.path == "/home/me",
        "the other pane is not touched"
    );
    listed(&mut s, id, side, "/home/ops", &["notes.txt", "logs"]);
    // The answer for a tab that is not shown goes to that tab.
    let second = tab_ids(&s, side)[1];
    send(
        &mut s,
        FmMsg::TabShow {
            id,
            side,
            tab: second,
        },
    );
    send(
        &mut s,
        FmMsg::TabShow {
            id,
            side,
            tab: first,
        },
    );
    // Answers come in the order asked: the first is the hidden tab's.
    listed(&mut s, id, side, "/home/ops/logs", &["new"]);
    assert_eq!(
        fs(&s).remote.path,
        "/home/ops",
        "the shown tab is not touched"
    );
    let kept = fs(&s).pane_tabs(side)[1].kept.as_deref().unwrap();
    assert_eq!(kept.0.entries[0].name, "new");
    assert!(!kept.0.loading);
    listed(&mut s, id, side, "/home/ops", &["x"]);
    assert_eq!(fs(&s).remote.entries[0].name, "x");

    // Middle click: behind the others, listed when shown.
    let path = Some("/srv".to_string());
    let fx = send(
        &mut s,
        FmMsg::TabNew {
            id,
            side,
            path,
            show: false,
        },
    );
    assert!(lists(&fx).is_empty());
    assert_eq!(fs(&s).shown_tab(side), 0);
    assert_eq!(tab_paths(&s, side).len(), 3);
}

#[test]
fn tabs_are_closed_pinned_and_moved() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Local;
    for p in ["/a", "/b"] {
        let path = Some(p.to_string());
        send(
            &mut s,
            FmMsg::TabNew {
                id,
                side,
                path,
                show: false,
            },
        );
    }
    // New ones go right after the tab shown.
    assert_eq!(tab_paths(&s, side), ["/home/me", "/b", "/a"]);
    let [home, b, a] = tab_ids(&s, side)[..] else {
        panic!()
    };
    send(&mut s, FmMsg::TabPin { id, side, tab: a });
    assert_eq!(tab_ids(&s, side), [a, home, b], "pinned first");
    assert_eq!(fs(&s).shown_tab(side), 1, "still the same tab shown");
    send(&mut s, FmMsg::TabClose { id, side, tab: a });
    assert_eq!(tab_ids(&s, side).len(), 3, "a pinned tab stays");
    send(
        &mut s,
        FmMsg::TabMove {
            id,
            side,
            tab: home,
            by: -1,
        },
    );
    assert_eq!(tab_ids(&s, side), [a, home, b], "not among the pinned");
    send(
        &mut s,
        FmMsg::TabMove {
            id,
            side,
            tab: home,
            by: 1,
        },
    );
    assert_eq!(tab_ids(&s, side), [a, b, home]);
    // Closing the shown tab shows a neighbour.
    let fx = send(
        &mut s,
        FmMsg::TabClose {
            id,
            side,
            tab: home,
        },
    );
    assert_eq!(lists(&fx), ["/b"]);
    assert_eq!(tab_ids(&s, side), [a, b]);
    assert_eq!(fs(&s).shown_tab_id(side), b);
    send(&mut s, FmMsg::TabPin { id, side, tab: a });
    send(&mut s, FmMsg::TabClose { id, side, tab: a });
    send(&mut s, FmMsg::TabClose { id, side, tab: b });
    assert_eq!(tab_ids(&s, side).len(), 1, "the last tab stays");
}

#[test]
fn tabs_are_saved_with_the_layout_and_come_back() {
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let layout = |s: &State| crate::workspace::layout(&s.model);
    assert!(!layout(&s).contains("R1"), "one tab each: the old form");
    let path = Some("/srv/my, app".to_string());
    send(
        &mut s,
        FmMsg::TabNew {
            id,
            side,
            path,
            show: false,
        },
    );
    let tab = tab_ids(&s, side)[1];
    send(&mut s, FmMsg::TabPin { id, side, tab });
    let saved = fs(&s).saved_tabs();
    let tokens: Vec<String> = saved.iter().map(SavedTab::token).collect();
    assert_eq!(tokens, ["L1/home/me", "R2/srv/my, app", "R1/home/ops"]);
    for t in &saved {
        assert_eq!(SavedTab::parse(&t.token()).as_ref(), Some(t));
    }
    assert!(layout(&s).contains("R2/srv/my%2C app"), "{}", layout(&s));
    assert_eq!(SavedTab::parse("X1/a"), None);
    assert_eq!(SavedTab::parse("L9/a"), None);
    assert_eq!(SavedTab::parse("L1"), None);

    // A window opened from it has the same tabs; the hidden one is listed
    // when shown.
    let mut t = state();
    let tabs = saved.clone();
    let fx = send(
        &mut t,
        FmMsg::Restore {
            alias: "web1".into(),
            folders: Some(("/home/me".into(), "/home/ops".into())),
            tabs,
            edit: vec![],
        },
    );
    assert!(matches!(&fx[..], [FmEffect::Connect { .. }]));
    let id2 = fs(&t).id;
    let fx = send(
        &mut t,
        FmMsg::Connected {
            id: id2,
            result: Ok((Mode::Sftp, "/home/ops".into(), None)),
            local_home: "/x".into(),
        },
    );
    assert_eq!(lists(&fx), ["/home/me", "/home/ops"]);
    listed(&mut t, id2, Side::Local, "/home/me", &[]);
    listed(&mut t, id2, side, "/home/ops", &[]);
    assert_eq!(fs(&t).saved_tabs(), saved);
    let first = tab_ids(&t, side)[0];
    let fx = send(
        &mut t,
        FmMsg::TabShow {
            id: id2,
            side,
            tab: first,
        },
    );
    assert_eq!(lists(&fx), ["/srv/my, app"]);
}

#[test]
fn the_shelf_collects_and_copies_into_a_folder() {
    let (mut s, id) = opened(Mode::Sftp);
    let local = telepad_domain::config::LOCAL_ALIAS;
    select(&mut s, Side::Local, &["notes.txt", "site"]);
    send(
        &mut s,
        FmMsg::ShelfAdd {
            id,
            side: Side::Local,
        },
    );
    send(
        &mut s,
        FmMsg::ShelfAdd {
            id,
            side: Side::Local,
        },
    );
    assert_eq!(s.model.file_shelf.len(), 2, "once each");
    select(&mut s, Side::Remote, &["logs"]);
    send(
        &mut s,
        FmMsg::ShelfAdd {
            id,
            side: Side::Remote,
        },
    );
    let x = &s.model.file_shelf[2];
    assert_eq!(
        (x.alias.as_str(), x.name.as_str(), x.is_dir),
        ("web1", "logs", true)
    );
    send(&mut s, FmMsg::ShelfRemove { id, index: 0 });
    assert_eq!(s.model.file_shelf[0].name, "notes.txt");
    // One copy per computer into the folder shown; nothing moves.
    let fx = send(
        &mut s,
        FmMsg::ShelfCopy {
            id,
            side: Side::Remote,
        },
    );
    let jobs: Vec<_> = fx
        .iter()
        .filter_map(|e| match e {
            FmEffect::PlanBetween { from, to, job, .. } => {
                Some((from.alias.to_string(), to.alias.to_string(), job.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(jobs.len(), 2);
    assert_eq!((jobs[0].0.as_str(), jobs[1].0.as_str()), (local, "web1"));
    assert!(
        jobs.iter()
            .all(|(_, to, j)| to == "web1" && !j.mv && j.dest == "/home/ops")
    );
    assert_eq!(s.model.file_shelf.len(), 2, "the shelf keeps them");
    send(&mut s, FmMsg::ShelfClear(id));
    assert!(s.model.file_shelf.is_empty());
}

fn previews(fx: &[FmEffect]) -> Vec<(u64, String, u64)> {
    fx.iter()
        .filter_map(|e| match e {
            FmEffect::Preview {
                seq, path, limit, ..
            } => Some((*seq, path.clone(), *limit)),
            _ => None,
        })
        .collect()
}

#[test]
fn previews_read_what_they_need_and_only_the_latest_counts() {
    use telepad_domain::files::preview::{self, Shown};
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let files = vec![
        entry("notes.txt", false, 9, 50),
        entry("big.png", false, preview::BIG + 1, 50),
        entry("report.pdf", false, 10, 50),
        entry("logs", true, 0, 1),
    ];
    let result = Ok(("/home/ops".to_string(), files));
    send(&mut s, FmMsg::Listed { id, side, result });
    let open = |name: &str, quick| FmMsg::PreviewOpen {
        id,
        side,
        name: name.into(),
        quick,
    };
    let v = previews(&send(&mut s, open("notes.txt", false)));
    assert_eq!(v[0].1, "/home/ops/notes.txt");
    assert_eq!(v[0].2, preview::TEXT_PART);
    let first = v[0].0;
    // The same item again: no second read; Space makes it Quick Look.
    assert!(send(&mut s, open("notes.txt", true)).is_empty());
    assert!(fs(&s).preview.as_ref().unwrap().quick);
    // Not read: a kind without preview, a picture over the limit.
    assert!(send(&mut s, open("report.pdf", false)).is_empty());
    assert!(matches!(
        fs(&s).preview.as_ref().unwrap().state,
        PvState::NoPreview(_)
    ));
    assert!(send(&mut s, open("big.png", false)).is_empty());
    assert!(matches!(
        fs(&s).preview.as_ref().unwrap().state,
        PvState::TooBig(_)
    ));
    let v = previews(&send(&mut s, FmMsg::PreviewFull(id)));
    assert_eq!(v[0].2, preview::MOST, "Load anyway");
    // An answer for an older preview is dropped.
    let text = Shown::Text {
        text: "x".into(),
        lang: telepad_domain::files::syntax::Lang::Plain,
        charset: "UTF-8".into(),
        part: true,
    };
    let result = Ok(std::sync::Arc::new(text.clone()));
    send(
        &mut s,
        FmMsg::Previewed {
            id,
            seq: first,
            result,
        },
    );
    assert_eq!(fs(&s).preview.as_ref().unwrap().state, PvState::Loading);
    let v = previews(&send(&mut s, open("notes.txt", false)));
    let seq = v[0].0;
    let result = Ok(std::sync::Arc::new(text));
    send(&mut s, FmMsg::Previewed { id, seq, result });
    assert!(matches!(
        fs(&s).preview.as_ref().unwrap().state,
        PvState::Ready(_)
    ));
    // Only part of a text was read: Load anyway reads up to the editor's limit.
    let v = previews(&send(&mut s, FmMsg::PreviewFull(id)));
    assert_eq!(v[0].2, telepad_domain::files::text::MAX_EDIT);
    // Folders are listed; the host's files are never opened here.
    assert_eq!(
        previews(&send(&mut s, open("logs", false)))[0].1,
        "/home/ops/logs"
    );
    assert!(send(&mut s, FmMsg::PreviewOpenApp(id)).is_empty());
    assert!(send(&mut s, FmMsg::PreviewReveal(id)).is_empty());
    let local = Side::Local;
    let fx = send(
        &mut s,
        FmMsg::PreviewOpen {
            id,
            side: local,
            name: "notes.txt".into(),
            quick: true,
        },
    );
    assert_eq!(previews(&fx).len(), 1);
    let fx = send(&mut s, FmMsg::PreviewOpenApp(id));
    assert!(matches!(&fx[..], [FmEffect::OpenFile(p)] if p.ends_with("notes.txt")));
    let fx = send(&mut s, FmMsg::PreviewClose(id));
    assert!(matches!(&fx[..], [FmEffect::PreviewCancel(_)]));
    assert!(fs(&s).preview.is_none());
}

#[test]
fn a_host_without_sftp_has_no_previews() {
    let (mut s, id) = opened(Mode::Fallback);
    let m = |side| FmMsg::PreviewOpen {
        id,
        side,
        name: "notes.txt".into(),
        quick: true,
    };
    assert!(send(&mut s, m(Side::Remote)).is_empty());
    let st = &fs(&s).preview.as_ref().unwrap().state;
    assert!(matches!(st, PvState::Failed(e) if e.contains("SFTP")));
    assert_eq!(previews(&send(&mut s, m(Side::Local))).len(), 1);
}

#[test]
fn the_preview_pane_waits_until_the_selection_rests() {
    let mut d = FileDraft::default();
    let t0 = Instant::now();
    let at = |ms| t0 + std::time::Duration::from_millis(ms);
    let t = |n: &str| Some((Side::Local, n.to_string()));
    assert_eq!(d.preview_due(t("a"), t0), None);
    assert_eq!(d.preview_due(t("a"), at(100)), None);
    // Moved on: the wait starts again.
    assert_eq!(d.preview_due(t("b"), at(200)), None);
    assert_eq!(d.preview_due(t("b"), at(400)), None);
    assert_eq!(d.preview_due(t("b"), at(600)).as_deref(), Some("b"));
    assert_eq!(d.preview_due(None, at(700)), None);
}

fn hit(path: &str, is_dir: bool) -> telepad_domain::files::search::Hit {
    telepad_domain::files::search::Hit {
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        is_dir,
        size: 3,
        mtime: Some(1),
        line: None,
    }
}

fn searches(fx: &[FmEffect]) -> Vec<(u64, Side, String, String)> {
    fx.iter()
        .filter_map(|e| match e {
            FmEffect::Search {
                seq,
                side,
                root,
                text,
                ..
            } => Some((*seq, *side, root.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_search_runs_below_the_pane_folder_and_only_the_latest_counts() {
    use telepad_domain::files::search::Stats;
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    assert!(
        send(&mut s, FmMsg::SearchShow { id, side }).is_empty(),
        "showing runs nothing"
    );
    assert!(draft(&mut s).show_search);
    let v = fs(&s).search.clone().unwrap();
    assert_eq!(
        (v.side, v.root.as_str(), v.running),
        (side, "/home/ops", false)
    );
    // A mistake is explained and nothing runs.
    draft(&mut s).search_text = "sise:>1mb".into();
    assert!(send(&mut s, FmMsg::SearchRun(id)).is_empty());
    assert!(
        fs(&s)
            .search
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("not a filter")
    );
    draft(&mut s).search_text = " *.log size:>1mb ".into();
    let fx = send(&mut s, FmMsg::SearchRun(id));
    assert_eq!(
        searches(&fx),
        [(1, side, "/home/ops".into(), "*.log size:>1mb".into())]
    );
    assert!(fs(&s).search.as_ref().unwrap().error.is_none());
    // A new search stops the one running.
    draft(&mut s).search_text = "app".into();
    let fx = send(&mut s, FmMsg::SearchRun(id));
    assert!(matches!(fx[0], FmEffect::SearchCancel(x) if x == id));
    assert_eq!(searches(&fx)[0].0, 2);
    // Results of the older one are dropped.
    let hits = vec![hit("/home/ops/x/app.log", false)];
    send(
        &mut s,
        FmMsg::SearchFound {
            id,
            seq: 1,
            hits: hits.clone(),
        },
    );
    assert!(fs(&s).search.as_ref().unwrap().hits.is_empty());
    send(&mut s, FmMsg::SearchFound { id, seq: 2, hits });
    send(
        &mut s,
        FmMsg::SearchFound {
            id,
            seq: 2,
            hits: vec![hit("/home/ops/apps", true)],
        },
    );
    let st = Stats {
        hits: 2,
        denied: 1,
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::SearchDone {
            id,
            seq: 1,
            result: Err("old".into()),
        },
    );
    assert!(fs(&s).search.as_ref().unwrap().running);
    send(
        &mut s,
        FmMsg::SearchDone {
            id,
            seq: 2,
            result: Ok(st.clone()),
        },
    );
    let v = fs(&s).search.as_ref().unwrap();
    assert_eq!(
        (v.hits.len(), v.running, v.stats.as_ref()),
        (2, false, Some(&st))
    );
    assert!(
        send(&mut s, FmMsg::SearchCancel(id)).is_empty(),
        "nothing to cancel"
    );
    // Shown again for the same folder: the results stay; another folder
    // starts empty.
    send(&mut s, FmMsg::SearchShow { id, side });
    assert_eq!(fs(&s).search.as_ref().unwrap().hits.len(), 2);
    send(
        &mut s,
        FmMsg::SearchShow {
            id,
            side: Side::Local,
        },
    );
    let v = fs(&s).search.as_ref().unwrap();
    assert_eq!((v.root.as_str(), v.hits.len()), ("/home/me", 0));
}

#[test]
fn search_results_open_their_folder_the_editor_a_copy_or_the_shelf() {
    use telepad_domain::files::search::Stats;
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    send(&mut s, FmMsg::SearchShow { id, side });
    draft(&mut s).search_text = "app".into();
    send(&mut s, FmMsg::SearchRun(id));
    let hits = vec![
        hit("/home/ops/x/app.log", false),
        hit("/home/ops/apps", true),
    ];
    send(&mut s, FmMsg::SearchFound { id, seq: 1, hits });
    send(
        &mut s,
        FmMsg::SearchDone {
            id,
            seq: 1,
            result: Ok(Stats::default()),
        },
    );
    // Its folder, with it selected once listed.
    let fx = send(&mut s, FmMsg::SearchGo { id, index: 0 });
    assert_eq!(lists(&fx), ["/home/ops/x"]);
    listed(&mut s, id, side, "/home/ops/x", &["app.log", "b"]);
    let d = draft(&mut s);
    assert_eq!(d.selected(side).iter().collect::<Vec<_>>(), ["app.log"]);
    assert!(d.select_after.is_none());
    // The editor opens files only.
    assert!(send(&mut s, FmMsg::SearchEdit { id, index: 1 }).is_empty());
    let fx = send(&mut s, FmMsg::SearchEdit { id, index: 0 });
    assert!(
        fx.iter()
            .any(|e| matches!(e, FmEffect::Load { path, .. } if path == "/home/ops/x/app.log")),
        "{fx:?}"
    );
    // A copy to the other pane's folder, through the usual planning.
    let fx = send(&mut s, FmMsg::SearchCopy { id, index: 1 });
    let job = fx.iter().find_map(|e| match e {
        FmEffect::PlanBetween { from, to, job, .. } => {
            Some((from.alias.to_string(), to.alias.to_string(), job.clone()))
        }
        _ => None,
    });
    let (from, to, job) = job.expect("a copy is planned");
    assert_eq!(
        (from.as_str(), to.as_str()),
        ("web1", telepad_domain::config::LOCAL_ALIAS)
    );
    assert_eq!((job.dest.as_str(), job.mv), ("/home/me", false));
    send(&mut s, FmMsg::SearchShelf { id, index: 0 });
    send(&mut s, FmMsg::SearchShelf { id, index: 0 });
    assert_eq!(s.model.file_shelf.len(), 1, "once");
    assert_eq!(s.model.file_shelf[0].path, "/home/ops/x/app.log");
    assert!(
        send(&mut s, FmMsg::SearchGo { id, index: 9 }).is_empty(),
        "no such result"
    );
}

#[test]
fn this_computer_searches_after_a_pause_in_the_typing() {
    let t = Instant::now();
    let mut d = FileDraft {
        search_text: "rep".into(),
        ..Default::default()
    };
    assert!(!d.search_due(t), "the pause starts");
    assert!(!d.search_due(t + FileDraft::SEARCH_DELAY / 2));
    d.search_text = "repo".into();
    assert!(
        !d.search_due(t + FileDraft::SEARCH_DELAY),
        "a new letter waits again"
    );
    assert!(d.search_due(t + FileDraft::SEARCH_DELAY * 2 + FileDraft::SEARCH_DELAY / 2));
    assert!(!d.search_due(t + FileDraft::SEARCH_DELAY * 3), "once");
}

#[test]
fn calculate_size_counts_selected_folders_until_the_next_listing() {
    use telepad_domain::files::usage::Node;
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    select(&mut s, side, &["logs", "notes.txt"]);
    let fx = send(&mut s, FmMsg::CalcSizes { id, side });
    let asked: Vec<_> = fx
        .iter()
        .filter_map(|e| match e {
            FmEffect::Sizes { dir, names, .. } => Some((dir.clone(), names.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [("/home/ops".to_string(), vec!["logs".to_string()])],
        "folders only"
    );
    assert_eq!(fs(&s).remote.sizes.get("logs"), Some(&FolderSize::Counting));
    assert!(
        send(&mut s, FmMsg::CalcSizes { id, side }).is_empty(),
        "not twice at once"
    );
    let node = Node {
        bytes: 4096,
        denied: 1,
        ..Default::default()
    };
    // A late answer for another folder is dropped.
    let done = |dir: &str, node: Node| FmMsg::SizeDone {
        id,
        side,
        dir: dir.into(),
        name: "logs".into(),
        result: Ok(node),
        partial: false,
    };
    send(&mut s, done("/elsewhere", node.clone()));
    assert_eq!(fs(&s).remote.sizes.get("logs"), Some(&FolderSize::Counting));
    send(&mut s, done("/home/ops", node));
    assert_eq!(
        fs(&s).remote.sizes.get("logs"),
        Some(&FolderSize::Done {
            bytes: 4096,
            partial: true
        }),
        "a folder that could not be read makes it partial"
    );
    listed(&mut s, id, side, "/home/ops", &["logs"]);
    assert!(fs(&s).remote.sizes.is_empty(), "a refresh forgets them");
}

#[test]
fn disk_use_runs_on_a_click_and_walks_its_tree() {
    use telepad_domain::files::usage::{Node, Scan};
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    assert!(
        send(&mut s, FmMsg::UsageShow { id, side }).is_empty(),
        "nothing runs on show"
    );
    assert!(draft(&mut s).show_usage);
    let fx = send(&mut s, FmMsg::UsageRun(id));
    assert!(matches!(&fx[..], [FmEffect::Usage { seq: 1, root, .. }] if root == "/home/ops"));
    assert!(
        send(&mut s, FmMsg::UsageRun(id)).is_empty(),
        "one at a time"
    );
    send(
        &mut s,
        FmMsg::UsageProgress {
            id,
            seq: 1,
            items: 50,
        },
    );
    assert_eq!(fs(&s).usage.as_ref().unwrap().items, 50);
    assert!(matches!(
        &send(&mut s, FmMsg::UsageCancel(id))[..],
        [FmEffect::UsageCancel(_)]
    ));
    let leaf = |name: &str, bytes| Node {
        name: name.into(),
        bytes,
        files: 1,
        ..Default::default()
    };
    let deep = Node {
        name: "app".into(),
        is_dir: true,
        bytes: 900,
        children: vec![leaf("big.log", 900)],
        ..Default::default()
    };
    let root = Node {
        name: "ops".into(),
        is_dir: true,
        bytes: 1000,
        children: vec![
            Node {
                name: "var".into(),
                is_dir: true,
                bytes: 900,
                children: vec![deep],
                ..Default::default()
            },
            leaf("a.txt", 100),
        ],
        ..Default::default()
    };
    let scan = Scan {
        root,
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::UsageDone {
            id,
            seq: 1,
            result: Ok(scan),
        },
    );
    send(
        &mut s,
        FmMsg::UsageInto {
            id,
            name: "a.txt".into(),
        },
    );
    assert!(
        fs(&s).usage.as_ref().unwrap().at.is_empty(),
        "a file is not entered"
    );
    send(
        &mut s,
        FmMsg::UsageInto {
            id,
            name: "var".into(),
        },
    );
    send(
        &mut s,
        FmMsg::UsageInto {
            id,
            name: "app".into(),
        },
    );
    assert_eq!(fs(&s).usage.as_ref().unwrap().shown().unwrap().name, "app");
    // To the item in the pane, selected once listed.
    let fx = send(
        &mut s,
        FmMsg::UsageGo {
            id,
            name: "big.log".into(),
        },
    );
    assert_eq!(lists(&fx), ["/home/ops/var/app"]);
    send(&mut s, FmMsg::UsageUp { id, depth: 1 });
    assert_eq!(fs(&s).usage.as_ref().unwrap().at, ["var"]);
    // Shown again for the same folder keeps the result.
    send(&mut s, FmMsg::UsageShow { id, side });
    assert!(fs(&s).usage.as_ref().unwrap().scan.is_some());
}

#[test]
fn checksums_are_made_on_a_click_and_stop_with_the_dialog() {
    use telepad_domain::files::checksum::Sums;
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    select(&mut s, side, &["notes.txt"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Properties,
        },
    );
    let fx = send(&mut s, FmMsg::Checksum(id));
    assert!(matches!(&fx[..], [FmEffect::Checksum { path, .. }] if path == "/home/ops/notes.txt"));
    assert!(
        send(&mut s, FmMsg::Checksum(id)).is_empty(),
        "already reading"
    );
    let sums = Sums {
        sha256: "a".repeat(64),
        md5: "b".repeat(32),
        how: "x".into(),
    };
    send(
        &mut s,
        FmMsg::Checksummed {
            id,
            path: "/other".into(),
            result: Ok(sums.clone()),
        },
    );
    let summing = |s: &State| match &s.model.files[0].dialog.as_ref().unwrap().kind {
        DialogKind::Properties { summing, sums, .. } => (*summing, sums.clone()),
        _ => unreachable!(),
    };
    assert!(summing(&s).0, "another file's answer is not this one");
    // Closing while it reads stops it.
    let fx = send(&mut s, FmMsg::CloseDialog(id));
    assert!(matches!(&fx[..], [FmEffect::ChecksumCancel(_)]));
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Properties,
        },
    );
    send(&mut s, FmMsg::Checksum(id));
    send(
        &mut s,
        FmMsg::Checksummed {
            id,
            path: "/home/ops/notes.txt".into(),
            result: Ok(sums.clone()),
        },
    );
    assert_eq!(summing(&s), (false, Some(Ok(sums))));
    assert!(send(&mut s, FmMsg::CloseDialog(id)).is_empty());
    // Folders have no checksum.
    select(&mut s, side, &["logs"]);
    send(
        &mut s,
        FmMsg::Ask {
            id,
            side,
            op: OpKind::Properties,
        },
    );
    assert!(
        !send(&mut s, FmMsg::Checksum(id))
            .iter()
            .any(|e| matches!(e, FmEffect::Checksum { .. }))
    );
}

/// A host with `backup.zip` holding `etc/app.conf`, `etc/conf.d/x` and
/// `README`.
fn with_archive() -> (
    State,
    FmId,
    std::sync::Arc<telepad_domain::files::archive::Index>,
) {
    use telepad_domain::files::archive::{Format, Index, Item, ItemKind};
    let (mut s, id) = opened(Mode::Sftp);
    let mut v = vec![
        entry("backup.zip", false, 4096, 7),
        entry("logs", true, 0, 1),
    ];
    v[0].kind = Kind::File;
    let result = Ok(("/home/ops".to_string(), v));
    send(
        &mut s,
        FmMsg::Listed {
            id,
            side: Side::Remote,
            result,
        },
    );
    let it = |path: &str, kind| Item {
        path: path.into(),
        kind,
        size: 10,
        packed: Some(5),
        mtime: Some(1),
        encrypted: false,
    };
    let ix = std::sync::Arc::new(Index {
        format: Format::Zip,
        file_size: 4096,
        items: vec![
            it("etc/app.conf", ItemKind::File),
            it("etc/conf.d/x", ItemKind::File),
            it("README", ItemKind::File),
        ],
    });
    (s, id, ix)
}

#[test]
fn an_archive_opens_as_a_read_only_folder_and_closes_again() {
    let (mut s, id, ix) = with_archive();
    let side = Side::Remote;
    let name = "backup.zip".to_string();
    let fx = send(&mut s, FmMsg::ArchiveOpen { id, side, name });
    assert!(
        matches!(&fx[..], [FmEffect::ArchiveOpen { path, size: 4096, then: None, .. }] if path == "/home/ops/backup.zip")
    );
    let b = fs(&s).remote.busy.clone().expect("the loading screen");
    assert!(
        b.what.contains("over SFTP") && b.total == Some(4096),
        "{b:?}"
    );
    assert_eq!(
        op_blocked(fs(&s), 1, side, OpKind::Delete),
        Some("Busy with an archive")
    );
    send(
        &mut s,
        FmMsg::ArchiveProgress {
            id,
            side,
            done: 100,
        },
    );
    assert_eq!(fs(&s).remote.busy.as_ref().unwrap().done, 100);
    send(
        &mut s,
        FmMsg::ArchiveOpened {
            id,
            side,
            path: "/home/ops/backup.zip".into(),
            then: None,
            result: Ok(("C:/tmp/0.archive".into(), ix)),
        },
    );
    let p = &fs(&s).remote;
    assert!(p.busy.is_none());
    assert_eq!(p.path, "/home/ops", "the pane stays in its folder");
    let names: Vec<&str> = p.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["README", "etc"]);
    // Read-only, and into its folders.
    assert_eq!(
        op_blocked(fs(&s), 1, side, OpKind::Rename),
        Some("Inside an archive: extract first")
    );
    assert_eq!(
        relocate_blocked(fs(&s), side),
        Some("Inside an archive: extract first")
    );
    send(
        &mut s,
        FmMsg::Enter {
            id,
            side,
            name: "etc".into(),
        },
    );
    let names: Vec<String> = fs(&s)
        .remote
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["app.conf", "conf.d"]);
    assert_eq!(fs(&s).remote.archive.as_ref().unwrap().inside, "etc");
    assert!(
        send(
            &mut s,
            FmMsg::Clip {
                id,
                side,
                cut: false
            }
        )
        .is_empty()
    );
    send(&mut s, FmMsg::Up { id, side });
    let d = draft(&mut s);
    assert_eq!(
        d.selected(side).iter().collect::<Vec<_>>(),
        ["etc"],
        "the folder left"
    );
    // Up at its top: the folder again, the archive selected.
    let fx = send(&mut s, FmMsg::Up { id, side });
    assert_eq!(lists(&fx), ["/home/ops"]);
    listed(&mut s, id, side, "/home/ops", &["backup.zip"]);
    assert!(fs(&s).remote.archive.is_none());
    assert_eq!(
        draft(&mut s).selected(side).iter().collect::<Vec<_>>(),
        ["backup.zip"]
    );
}

#[test]
fn extraction_plans_asks_about_existing_files_then_runs() {
    use telepad_domain::files::archive::{Decision, Plan, Report};
    let (mut s, id, ix) = with_archive();
    let side = Side::Remote;
    send(
        &mut s,
        FmMsg::ArchiveOpened {
            id,
            side,
            path: "/home/ops/backup.zip".into(),
            then: None,
            result: Ok(("C:/tmp/0.archive".into(), ix)),
        },
    );
    send(
        &mut s,
        FmMsg::Enter {
            id,
            side,
            name: "etc".into(),
        },
    );
    select(&mut s, side, &["conf.d"]);
    // F5 from inside an archive: extract to the other pane.
    let fx = send(
        &mut s,
        FmMsg::Copy {
            id,
            from: side,
            names: vec!["conf.d".into()],
        },
    );
    let job = fx
        .iter()
        .find_map(|e| match e {
            FmEffect::ArchivePlan { job, .. } => Some(job.clone()),
            _ => None,
        })
        .expect("a plan");
    assert_eq!(
        (job.inside.as_str(), job.picked.clone()),
        ("etc", vec!["conf.d".to_string()])
    );
    assert_eq!((job.to, job.dest.as_str()), (Side::Local, "/home/me"));
    assert!(fs(&s).local.busy.is_some(), "the target pane waits");
    let plan = Plan {
        files: vec![],
        bytes: 10,
        existing: vec![("conf.d/x".into(), 3, Some(0))],
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::ArchivePlanned {
            id,
            result: Ok(plan),
        },
    );
    assert!(fs(&s).local.busy.is_none());
    assert!(matches!(
        &fs(&s).dialog.as_ref().unwrap().kind,
        DialogKind::ArchiveExisting { existing, .. } if existing == &["conf.d/x"]
    ));
    let fx = send(
        &mut s,
        FmMsg::ArchiveDecide {
            id,
            decision: Some(Decision::NewerOnly),
        },
    );
    assert!(matches!(
        &fx[..],
        [FmEffect::ArchiveExtract {
            decision: Decision::NewerOnly,
            password: None,
            ..
        }]
    ));
    assert!(fs(&s).dialog.is_none());
    assert!(fs(&s).local.busy.is_some());
    let rep = Report {
        files: 1,
        skipped: vec![
            ("evil".into(), "path with ..".into()),
            ("conf.d/x".into(), "exists".into()),
        ],
        ..Default::default()
    };
    let fx = send(
        &mut s,
        FmMsg::ArchiveDone {
            id,
            result: Ok(rep),
        },
    );
    assert_eq!(
        lists(&fx),
        ["/home/me"],
        "the target folder is listed again"
    );
    assert!(fs(&s).extraction.is_none() && fs(&s).local.busy.is_none());
    assert_eq!(fs(&s).op_errors, ["evil: not extracted, path with .."]);
}

#[test]
fn an_encrypted_archive_asks_for_a_password_that_is_not_kept() {
    use telepad_domain::files::archive::Plan;
    let (mut s, id, ix) = with_archive();
    let side = Side::Remote;
    // Extract here without opening: the archive is opened first.
    select(&mut s, side, &["backup.zip"]);
    let fx = send(
        &mut s,
        FmMsg::ArchiveExtract {
            id,
            side,
            to: ExtractTo::Here,
        },
    );
    assert!(matches!(
        &fx[..],
        [FmEffect::ArchiveOpen { then: Some(_), .. }]
    ));
    let fx = send(
        &mut s,
        FmMsg::ArchiveOpened {
            id,
            side,
            path: "/home/ops/backup.zip".into(),
            then: Some(ExtractTo::Folder(side, "/home/ops".into())),
            result: Ok(("C:/tmp/0.archive".into(), ix)),
        },
    );
    assert!(fs(&s).remote.archive.is_none(), "not entered");
    assert!(
        matches!(&fx[..], [FmEffect::ArchivePlan { job, .. }] if job.dest == "/home/ops" && job.picked.is_empty())
    );
    let plan = Plan {
        encrypted: true,
        bytes: 1,
        ..Default::default()
    };
    send(
        &mut s,
        FmMsg::ArchivePlanned {
            id,
            result: Ok(plan),
        },
    );
    assert!(matches!(
        &fs(&s).dialog.as_ref().unwrap().kind,
        DialogKind::ArchivePassword { .. }
    ));
    assert!(send(&mut s, FmMsg::Confirm(id)).is_empty(), "nothing typed");
    draft(&mut s).archive_password.set("s3cret".into());
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(
        matches!(&fx[..], [FmEffect::ArchiveExtract { password: Some(p), .. }] if p.expose() == "s3cret")
    );
    assert!(
        draft(&mut s).archive_password.is_empty(),
        "not kept in the form"
    );
    // A wrong one: asked again, the old one forgotten.
    send(
        &mut s,
        FmMsg::ArchiveDone {
            id,
            result: Err(FileError::WrongPassword),
        },
    );
    let dl = fs(&s).dialog.as_ref().unwrap();
    assert_eq!(dl.error.as_deref(), Some("Wrong password"));
    assert!(fs(&s).extraction.as_ref().unwrap().password.is_none());
    send(&mut s, FmMsg::CloseDialog(id));
    assert!(fs(&s).extraction.is_none());
}

#[test]
fn compress_asks_a_name_and_writes_next_to_the_selection() {
    use telepad_domain::files::archive::{Format, Report};
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    select(&mut s, side, &["logs"]);
    send(&mut s, FmMsg::CompressAsk { id, side });
    assert_eq!(draft(&mut s).name, "logs");
    draft(&mut s).compress_tar = true;
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(
        matches!(&fx[..], [FmEffect::Compress { name, format: Format::TarGz, names, dir, .. }]
        if name == "logs.tar.gz" && names == &["logs"] && dir == "/home/ops")
    );
    assert!(fs(&s).remote.busy.is_some());
    let rep = Report {
        files: 3,
        ..Default::default()
    };
    let fx = send(
        &mut s,
        FmMsg::Compressed {
            id,
            side,
            name: "logs.tar.gz".into(),
            result: Ok(rep),
        },
    );
    assert_eq!(lists(&fx), ["/home/ops"]);
    // A name that is taken stays in the dialog; a typed .zip is not doubled.
    listed(&mut s, id, side, "/home/ops", &["notes.zip", "notes"]);
    select(&mut s, side, &["notes"]);
    send(&mut s, FmMsg::CompressAsk { id, side });
    draft(&mut s).compress_tar = false;
    draft(&mut s).name = "notes.zip".into();
    assert!(send(&mut s, FmMsg::Confirm(id)).is_empty());
    let dl = fs(&s).dialog.as_ref().unwrap();
    assert_eq!(dl.error.as_deref(), Some("notes.zip already exists"));
    draft(&mut s).name = "notes-2".into();
    let fx = send(&mut s, FmMsg::Confirm(id));
    assert!(matches!(&fx[..], [FmEffect::Compress { name, .. }] if name == "notes-2.zip"));
}

#[test]
fn hosts_without_sftp_have_no_archive_work() {
    let (mut s, id) = opened(Mode::Fallback);
    let side = Side::Remote;
    select(&mut s, side, &["notes.txt"]);
    assert_eq!(
        archive_blocked(fs(&s), side),
        Some("Needs SFTP on the host")
    );
    assert!(
        send(
            &mut s,
            FmMsg::ArchiveOpen {
                id,
                side,
                name: "notes.txt".into()
            }
        )
        .is_empty()
    );
    assert!(send(&mut s, FmMsg::CompressAsk { id, side }).is_empty());
    assert_eq!(fs(&s).notice.as_deref(), Some("Needs SFTP on the host"));
    assert_eq!(archive_blocked(fs(&s), Side::Local), None);
}

/// An upload of `items` that is planned; its id.
fn upload(s: &mut State, id: FmId, items: Vec<Item>) -> (u64, Vec<FmEffect>) {
    let names = vec!["site".to_string()];
    send(
        s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names,
        },
    );
    let transfer = fs(s).transfers.last().unwrap().id;
    let result = Ok(items);
    let fx = send(
        s,
        FmMsg::Planned {
            id,
            transfer,
            result,
        },
    );
    (transfer, fx)
}

fn state_of(s: &State, transfer: u64) -> TState {
    fs(s).transfer(transfer).unwrap().state.clone()
}

fn done(s: &mut State, id: FmId, transfer: u64, i: usize, r: Result<bool, String>) {
    let event = Event::Done(i, r.map_err(FileError::Other));
    send(
        s,
        FmMsg::Progress {
            id,
            transfer,
            event,
        },
    );
}

#[test]
fn large_copies_wait_in_a_queue_that_can_be_reordered() {
    let (mut s, id) = opened(Mode::Sftp);
    let big = |n: &str| vec![item(n, false, LARGE, false)];
    let (a, _) = upload(&mut s, id, big("a"));
    let (b, fx) = upload(&mut s, id, big("b"));
    assert!(fx.is_empty(), "b waits for a");
    let (c, _) = upload(&mut s, id, big("c"));
    let (small, _) = upload(&mut s, id, vec![item("x", false, 5, false)]);
    assert_eq!(state_of(&s, a), TState::Running);
    assert_eq!(
        (state_of(&s, b), state_of(&s, c)),
        (TState::Queued, TState::Queued)
    );
    assert_eq!(state_of(&s, small), TState::Running, "small ones go ahead");
    assert_eq!(fs(&s).running_transfers(), 4, "waiting ones count as work");
    send(
        &mut s,
        FmMsg::QueueMove {
            id,
            transfer: c,
            up: true,
        },
    );
    send(
        &mut s,
        FmMsg::QueueMove {
            id,
            transfer: c,
            up: true,
        },
    );
    let ok = || Ok((1, 0, 0));
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer: small,
            result: ok(),
        },
    );
    assert_eq!(state_of(&s, c), TState::Queued, "a still runs");
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer: a,
            result: ok(),
        },
    );
    assert_eq!(
        (state_of(&s, c), state_of(&s, b)),
        (TState::Running, TState::Queued)
    );
    send(&mut s, FmMsg::Cancel { id, transfer: b });
    assert_eq!(state_of(&s, b), TState::Cancelled);
}

#[test]
fn a_second_question_waits_for_the_first() {
    let (mut s, id) = opened(Mode::Sftp);
    let (a, _) = upload(&mut s, id, vec![item("a", false, 1, true)]);
    let (b, _) = upload(&mut s, id, vec![item("b", false, 1, true)]);
    let (free, _) = upload(&mut s, id, vec![item("c", false, 1, false)]);
    assert_eq!(state_of(&s, free), TState::Running);
    assert_eq!(fs(&s).ask.as_ref().unwrap().transfer, a, "still the first");
    send(&mut s, FmMsg::AskStart(id));
    assert_eq!(fs(&s).ask.as_ref().unwrap().transfer, b);
    send(&mut s, FmMsg::AskCancel(id));
    assert!(fs(&s).ask.is_none());
    assert_eq!(
        (state_of(&s, a), state_of(&s, b)),
        (TState::Running, TState::Cancelled)
    );
}

#[test]
fn pause_holds_one_or_all_and_leaves_the_speed_alone() {
    let (mut s, id) = opened(Mode::Sftp);
    let (a, _) = upload(&mut s, id, vec![item("a", false, 1000, false)]);
    let (b, _) = upload(&mut s, id, vec![item("b", false, 1000, false)]);
    let fx = send(
        &mut s,
        FmMsg::Pause {
            id,
            transfer: a,
            on: true,
        },
    );
    assert!(matches!(&fx[..], [FmEffect::Pause { on: true, .. }]));
    let fx = send(&mut s, FmMsg::PauseAll { id, on: true });
    assert_eq!(fx.len(), 1, "a is paused already");
    assert_eq!(send(&mut s, FmMsg::PauseAll { id, on: false }).len(), 2);
    assert!(!fs(&s).transfer(b).unwrap().paused);
    // 100 bytes in 1 s, then an hour of pause: still 100 bytes / s.
    let t0 = Instant::now();
    let at = |secs| t0 + std::time::Duration::from_secs(secs);
    let mut t = fs(&s).transfer(a).unwrap().clone();
    t.started = Some(t0);
    t.bytes_done = 100;
    t.paused = true;
    t.paused_at = Some(at(1));
    assert_eq!(t.speed(at(3600)).unwrap().round(), 100.0);
    assert_eq!(t.left(at(3600)).unwrap().as_secs(), 9);
    // scp cannot be paused, and says why.
    let (mut s, id) = opened(Mode::Fallback);
    let names = vec!["site".to_string()];
    send(
        &mut s,
        FmMsg::Copy {
            id,
            from: Side::Local,
            names,
        },
    );
    let transfer = fs(&s).transfers[0].id;
    assert!(
        send(
            &mut s,
            FmMsg::Pause {
                id,
                transfer,
                on: true
            }
        )
        .is_empty()
    );
    assert_eq!(fs(&s).notice.as_deref(), Some("Needs SFTP on the host"));
    assert_eq!(
        retry_blocked(fs(&s), transfer),
        Some("Needs SFTP on the host")
    );
}

#[test]
fn retry_copies_what_is_missing_and_keeps_the_answers() {
    let (mut s, id) = opened(Mode::Sftp);
    let names = ["done", "skip", "both", "part", "changed", "wrong"];
    let plan = |exists: [bool; 6]| -> Vec<Item> {
        let v = names.iter().zip(exists);
        v.map(|(n, e)| item(n, false, 100, e)).collect()
    };
    let first = plan([false, true, true, false, false, false]);
    let (transfer, _) = upload(&mut s, id, first);
    let decision = Decision::KeepBoth;
    send(
        &mut s,
        FmMsg::AskRow {
            id,
            item: 2,
            decision,
        },
    );
    send(&mut s, FmMsg::AskStart(id));
    for (i, r) in [(0, Ok(true)), (1, Ok(false)), (2, Ok(true)), (5, Ok(true))] {
        done(&mut s, id, transfer, i, r);
    }
    done(&mut s, id, transfer, 3, Err("connection lost".into()));
    done(&mut s, id, transfer, 4, Err("connection lost".into()));
    let problems = vec![(5, "wrong: verify failed".to_string())];
    send(
        &mut s,
        FmMsg::Verified {
            id,
            transfer,
            checked: 3,
            problems,
        },
    );
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer,
            result: Ok((3, 1, 2)),
        },
    );
    let want = TState::Done {
        copied: 2,
        skipped: 1,
        failed: 3,
    };
    assert_eq!(state_of(&s, transfer), want, "a wrong copy is a failure");
    let fx = send(&mut s, FmMsg::RetryTransfer { id, transfer });
    assert!(matches!(&fx[..], [FmEffect::Plan { sources, .. }] if sources.len() == 1));
    let mut again = plan([true, true, true, false, false, true]);
    again[3].part = Some(40);
    again[4].part = Some(40);
    again[4].mtime = Some(999_999);
    let result = Ok(again);
    let fx = send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer,
            result,
        },
    );
    let [
        FmEffect::Run {
            items, decisions, ..
        },
    ] = &fx[..]
    else {
        panic!("no new question: {fx:?}");
    };
    let what: Vec<_> = (0..6).map(|i| decisions.get(&i).copied()).collect();
    use Decision::{Overwrite, Skip};
    assert_eq!(
        what,
        [
            Some(Skip),
            Some(Skip),
            Some(Skip),
            None,
            None,
            Some(Overwrite)
        ]
    );
    assert!(items[3].resume, "goes on");
    assert!(!items[4].resume, "its source changed: from the start");
    // Finished well: nothing to retry.
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer,
            result: Ok((3, 3, 0)),
        },
    );
    assert!(send(&mut s, FmMsg::RetryTransfer { id, transfer }).is_empty());
}

#[test]
fn retry_of_a_move_leaves_out_what_has_moved() {
    let (mut s, id) = opened(Mode::Sftp);
    let l = Side::Local;
    select(&mut s, l, &["notes.txt", "site"]);
    send(&mut s, FmMsg::MoveOver { id, side: l });
    if fs(&s).dialog.is_some() {
        send(&mut s, FmMsg::Confirm(id));
    }
    let transfer = fs(&s).transfers[0].id;
    let mut items = vec![
        item("notes.txt", false, 5, false),
        item("site/", true, 0, false),
        item("site/a", false, 5, false),
    ];
    for (it, p) in items.iter_mut().zip(["notes.txt", "site", "site/a"]) {
        it.src = local_join("/home/me", p);
    }
    let result = Ok(items);
    send(
        &mut s,
        FmMsg::Planned {
            id,
            transfer,
            result,
        },
    );
    done(&mut s, id, transfer, 0, Ok(true));
    done(&mut s, id, transfer, 1, Ok(true));
    done(&mut s, id, transfer, 2, Err("full".into()));
    send(
        &mut s,
        FmMsg::Finished {
            id,
            transfer,
            result: Ok((2, 0, 1)),
        },
    );
    let fx = send(&mut s, FmMsg::RetryTransfer { id, transfer });
    let job = fx.iter().find_map(|e| match e {
        FmEffect::PlanBetween { job, .. } => Some(job),
        _ => None,
    });
    assert_eq!(
        job.unwrap().sources,
        [(local_join("/home/me", "site"), true)]
    );
}

#[test]
fn a_long_copy_tells_when_it_ends() {
    let (mut s, id) = opened(Mode::Sftp);
    for (secs, told) in [(3, false), (11, true)] {
        let (transfer, _) = upload(&mut s, id, vec![item("a", false, 1, false)]);
        let end = Instant::now() + std::time::Duration::from_secs(secs);
        let result = Ok((1, 0, 0));
        let m = FmMsg::Finished {
            id,
            transfer,
            result,
        };
        let fx = update(&mut s, Msg::Files(m), end);
        let is = |e: &Effect| matches!(e, Effect::Files(FmEffect::Notify { .. }));
        assert_eq!(fx.iter().any(is), told, "{secs} s");
    }
}

#[test]
fn a_folder_keeps_its_view_and_those_below_take_it() {
    use telepad_domain::files::view::{GroupBy, Look, Mode as ViewMode};
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let col = SortCol::Size;
    let fx = send(&mut s, FmMsg::Sort { id, side, col });
    let saved = |fx: &[FmEffect]| match fx {
        [FmEffect::SavePlaces { alias, places }] => Some((alias.clone(), places.views.clone())),
        _ => None,
    };
    let (alias, views) = saved(&fx).expect("the sort is remembered");
    assert_eq!(
        (alias.as_str(), views.look("/home/ops").sort),
        ("web1", SortCol::Size)
    );
    let look = Look {
        mode: ViewMode::Icons,
        icon: 999,
        group: GroupBy::Type,
        ..fs(&s).remote.look.clone()
    };
    send(&mut s, FmMsg::Look { id, side, look });
    assert_eq!(fs(&s).remote.look.icon, 192, "within the limits");
    listed(&mut s, id, side, "/home/ops/logs", &["a"]);
    let l = fs(&s).remote.look.clone();
    assert_eq!(
        (l.mode, l.group, l.sort),
        (ViewMode::Icons, GroupBy::Type, SortCol::Size)
    );
    listed(&mut s, id, side, "/etc", &["a"]);
    assert_eq!(fs(&s).remote.look, Look::default());
    assert_eq!(fs(&s).local.look, Look::default(), "each computer its own");
    listed(&mut s, id, side, "/home/ops", &["a"]);
    let fx = send(&mut s, FmMsg::LookReset { id, side });
    assert!(saved(&fx).unwrap().1.folders.is_empty());
    assert_eq!(fs(&s).remote.look, Look::default());
}

#[test]
fn thumbnails_are_off_for_a_host_until_switched_on() {
    use telepad_domain::files::view::Thumb;
    let (mut s, id) = opened(Mode::Sftp);
    let side = Side::Remote;
    let mut v = vec![
        entry("a.png", false, 500, 1),
        entry("big.png", false, 9 << 20, 1),
    ];
    v.push(entry("t.txt", false, 5, 1));
    let result = Ok(("/pics".to_string(), v));
    send(&mut s, FmMsg::Listed { id, side, result });
    let names: BTreeSet<String> = ["a.png", "big.png", "t.txt"].map(String::from).into();
    let want = |s: &mut State| {
        let names = names.clone();
        match &send(s, FmMsg::ThumbsWant { id, side, names })[..] {
            [FmEffect::Thumbs { items, .. }] => items.clone(),
            other => {
                assert!(other.is_empty(), "{other:?}");
                vec![]
            }
        }
    };
    assert!(want(&mut s).is_empty(), "off for hosts");
    let fx = send(&mut s, FmMsg::ThumbsOn { id, side, on: true });
    assert!(matches!(&fx[..], [FmEffect::SavePlaces { alias, .. }] if alias == "web1"));
    let items = want(&mut s);
    assert_eq!(items.len(), 1, "no text, nothing over 4 MiB: {items:?}");
    assert_eq!(items[0].path, "/pics/a.png");
    let image = Some(std::sync::Arc::new(Thumb {
        width: 1,
        height: 1,
        rgba: vec![0; 4],
    }));
    let item = items[0].clone();
    send(&mut s, FmMsg::Thumb { id, item, image });
    let e = |mtime| entry("a.png", false, 500, mtime);
    let t = &fs(&s).thumbs;
    assert!(matches!(t.get(side, "/pics/a.png", &e(1)), Some(Some(_))));
    assert_eq!(t.get(side, "/pics/a.png", &e(2)), None, "of an older file");
    assert!(!t.waiting(side, "/pics/a.png"));
    assert!(want(&mut s).is_empty(), "known");
    // scp hosts have none, and say why.
    let (s, _) = opened(Mode::Fallback);
    assert_eq!(thumbs_blocked(fs(&s), side), Some("Needs SFTP on the host"));
    assert_eq!(thumbs_blocked(fs(&s), Side::Local), None);
}
