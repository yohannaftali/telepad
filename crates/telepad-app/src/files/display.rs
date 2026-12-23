//! How a pane looks: views, thumbnails, tabs, previews.

use super::*;

/// Views and thumbnails, tabs, previews.
pub(super) fn display(
    s: &mut FileSession,
    d: &mut FileDraft,
    places: &mut BTreeMap<String, Places>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
        FmMsg::Look { side, look, .. } => {
            set_look(s, side, look, places, host_entry, fx);
        }
        FmMsg::LookReset { side, .. } => {
            let path = s.pane(side).path.clone();
            s.pane_mut(side).look = Look::default();
            if !path.is_empty() {
                change_places(s, side, places, host_entry, fx, |p| p.views.reset(&path));
            }
        }
        FmMsg::ThumbsOn { side, on, .. } => {
            if !on {
                s.thumbs.asked.remove(&side);
            }
            change_places(s, side, places, host_entry, fx, |p| {
                p.views.thumbs.replace(on) != Some(on)
            });
        }
        FmMsg::ThumbsWant { side, names, .. } => {
            if thumbs_blocked(s, side).is_some() || !thumbs_on(s, side, places) {
                return;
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
        FmMsg::TabNew {
            side, path, show, ..
        } => {
            let p = s.pane(side);
            let path = path.unwrap_or_else(|| p.path.clone());
            if s.status != Status::Ready || path.is_empty() {
                return;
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
                show_tab(s, d, side, at, fx);
            }
        }
        FmMsg::TabShow { side, tab, .. } => {
            if let Some(i) = s.pane_tabs(side).iter().position(|t| t.id == tab) {
                show_tab(s, d, side, i, fx);
            }
        }
        FmMsg::TabClose { side, tab, .. } => {
            let tabs = s.pane_tabs(side);
            let Some(i) = tabs.iter().position(|t| t.id == tab) else {
                return;
            };
            if tabs.len() < 2 || tabs[i].pinned {
                return;
            }
            if i == s.shown_tab(side) {
                let next = if i + 1 < tabs.len() { i + 1 } else { i - 1 };
                show_tab(s, d, side, next, fx);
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
        FmMsg::PreviewOpen {
            side, name, quick, ..
        } => {
            if s.status != Status::Ready || name == PARENT {
                return;
            }
            let path = join(s.local_side(side), &s.pane(side).path, &name);
            if let Some(p) = s.preview.as_mut()
                && p.side == side
                && p.name == name
                && p.path == path
            {
                p.quick |= quick;
                return;
            }
            let Some(e) = s
                .pane(side)
                .entries
                .iter()
                .find(|e| e.name == name)
                .cloned()
            else {
                return;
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
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
