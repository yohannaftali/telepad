//! What is in a folder: sizes, disk use, checksums, search.

use super::*;

/// Folder sizes, disk use and checksums.
pub(super) fn sizes(s: &mut FileSession, d: &mut FileDraft, fx: &mut Vec<FmEffect>, msg: FmMsg) {
    let id = s.id;
    match msg {
        FmMsg::CalcSizes { side, .. } => {
            if s.status != Status::Ready {
                return;
            }
            let p = s.pane_mut(side);
            let names: Vec<String> = selected_entries_of(p, d.selected(side))
                .into_iter()
                .filter(|e| e.kind == Kind::Dir)
                .map(|e| e.name)
                .filter(|n| p.sizes.get(n) != Some(&FolderSize::Counting))
                .collect();
            if names.is_empty() {
                return;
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
                return;
            }
            let Some(v) = s.usage.as_mut() else {
                return;
            };
            if v.running {
                return;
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
                return;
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
            list(fx, s, d, side, dir);
        }
        FmMsg::Checksum(_) => {
            let Some(dl) = s.dialog.as_mut() else {
                return;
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}

/// Search in subfolders.
pub(super) fn search(
    s: &mut FileSession,
    d: &mut FileDraft,
    shelf: &mut Vec<ShelfItem>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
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
                return;
            };
            if text.is_empty() {
                return;
            }
            if let Err(e) = search::Query::parse(&text, 0) {
                v.error = Some(e);
                return;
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
                return;
            };
            let local = s.local_side(side);
            if let Some(dir) = parent(local, &hit.path) {
                d.clear_selection(side);
                d.select_after = Some((side, hit.name.clone()));
                d.active = Some(side);
                list(fx, s, d, side, dir);
            }
        }
        FmMsg::SearchEdit { index, .. } => {
            if let Some((side, hit)) = search_hit(s, index).filter(|(_, h)| !h.is_dir) {
                let path = hit.path;
                crate::editor::update(s, d, EdMsg::OpenPath { side, path }, fx);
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
                relocate(s, d, r, false, host_entry, fx);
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
