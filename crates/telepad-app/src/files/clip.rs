//! Shelf, cut / copy / paste, drops, copies between computers.

use super::*;

/// Shelf, clipboard, drag and drop.
pub(super) fn moves(
    s: &mut FileSession,
    d: &mut FileDraft,
    clip: &mut Option<Clip>,
    shelf: &mut Vec<ShelfItem>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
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
                relocate(s, d, r, false, host_entry, fx);
            }
        }
        FmMsg::Clip { side, cut, .. } => {
            let sources = sources_of(s, side, d.selected(side));
            if sources.is_empty() {
                return;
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
                return;
            };
            // Cut items are moved once.
            if r.mv {
                *clip = None;
            }
            relocate(s, d, r, false, host_entry, fx);
        }
        FmMsg::Duplicate { side, .. } => {
            let r = Relocate {
                from: place_key(s, side).to_string(),
                sources: sources_of(s, side, d.selected(side)),
                to: side,
                dest: s.pane(side).path.clone(),
                mv: false,
            };
            relocate(s, d, r, false, host_entry, fx);
        }
        FmMsg::MoveOver { side, .. } => {
            let r = Relocate {
                from: place_key(s, side).to_string(),
                sources: sources_of(s, side, d.selected(side)),
                to: other(side),
                dest: s.pane(other(side)).path.clone(),
                mv: true,
            };
            relocate(s, d, r, false, host_entry, fx);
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
                return;
            };
            let r = Relocate {
                from: place_key(s, from).to_string(),
                sources: sources_of(s, from, &names.into_iter().collect()),
                to,
                dest,
                mv,
            };
            relocate(s, d, r, false, host_entry, fx);
        }
        FmMsg::DropFiles {
            to, into, paths, ..
        } => {
            let Some(dest) = folder_in(s, to, into) else {
                return;
            };
            let r = Relocate {
                from: LOCAL_ALIAS.to_string(),
                sources: paths.into_iter().map(|p| (p, false)).collect(),
                to,
                dest,
                mv: false,
            };
            relocate(s, d, r, false, host_entry, fx);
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
