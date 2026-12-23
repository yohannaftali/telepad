//! Uploads and downloads: questions, queue, progress.

use super::*;

/// A copy: plan, questions, start, retry.
pub(super) fn start(
    s: &mut FileSession,
    d: &mut FileDraft,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
        FmMsg::Copy { from, names, .. } => {
            if names.is_empty() || s.status != Status::Ready {
                return;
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
                return;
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
                planned(s, tid, items, host_entry, fx, now);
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
        FmMsg::Planned {
            transfer, result, ..
        } => match result {
            Ok(items) => planned(s, transfer, items, host_entry, fx, now),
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
                next_or_run(s, a.transfer, host_entry, fx, now);
                next_ask(s);
            }
        }
        FmMsg::RetryTransfer { transfer, .. } => {
            if let Some(why) = retry_blocked(s, transfer) {
                s.notice = Some(why.into());
                return;
            }
            let Some(t) = s.transfer_mut(transfer).filter(|t| t.can_retry()) else {
                return;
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
                return;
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
        FmMsg::AskCancel(_) => {
            if let Some(a) = s.ask.take()
                && let Some(t) = s.transfer_mut(a.transfer)
            {
                t.state = TState::Cancelled;
            }
            next_ask(s);
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}

/// Copies under way: queue, pause, progress, end.
pub(super) fn running(
    s: &mut FileSession,
    d: &mut FileDraft,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    moved: &mut Option<(Between, LogEntry)>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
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
                *moved = s
                    .transfer(transfer)
                    .and_then(|t| t.between.clone())
                    .map(|b| (b, e.clone()));
                log(s, fx, e);
            }
            if let Some(side) = refresh {
                let p = s.pane(side).path.clone();
                list(fx, s, d, side, p);
            }
            start_queued(s, host_entry, fx, now);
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
