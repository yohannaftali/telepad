//! File operations: dialogs, undo, their results, history.

use super::*;

/// Dialogs of file operations, undo / redo, history.
pub(super) fn operations(
    s: &mut FileSession,
    d: &mut FileDraft,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    again: &mut Option<String>,
    fx: &mut Vec<FmEffect>,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
        FmMsg::Ask { side, op, .. } => ask(s, d, side, op, fx),
        FmMsg::Confirm(_) => match s.dialog.take() {
            Some(Dialog {
                kind: DialogKind::MoveFolders(r),
                ..
            }) => relocate(s, d, r, true, host_entry, fx),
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
                crate::archive::confirm(s, d, fx);
            }
            other => {
                s.dialog = other;
                confirm(s, d, fx);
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
                return;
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
                return;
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
            log(s, fx, e);
            // What was refused is not tried again.
            if !changes.is_empty() {
                let to = if redo { &mut s.undo } else { &mut s.redo };
                to.push(Step { changes, ..step });
            }
            s.op_errors = errors
                .into_iter()
                .map(|e| format!("{what} refused — {e}"))
                .collect();
            *again = Some(place_key(s, step.side).to_string());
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
                    log(s, fx, e);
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
                        let measure = measured(fx, id, side, &path, &items);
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
                    list(fx, s, d, side, path);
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
