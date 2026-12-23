//! Folders of a pane: connect, go there, favorites, the listing.

use super::*;

/// Connection, folders and favorites.
pub(super) fn update(
    s: &mut FileSession,
    d: &mut FileDraft,
    places: &mut BTreeMap<String, Places>,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
        FmMsg::Connected {
            result, local_home, ..
        } => match result {
            Ok((mode, home, remembered)) => {
                s.status = Status::Ready;
                s.mode = mode;
                s.error = None;
                s.remote_home = home.clone();
                s.local_home = local_home.clone();
                // The keys work from the start (#250).
                d.active.get_or_insert(Side::Local);
                let (l, r) = s
                    .start_paths
                    .take()
                    .filter(|(l, r)| !l.is_empty() && !r.is_empty())
                    .or(remembered)
                    .unwrap_or((local_home, home));
                list(fx, s, d, Side::Local, l);
                list(fx, s, d, Side::Remote, r);
                restore_tabs(s);
                for (side, path) in std::mem::take(&mut s.open_paths) {
                    crate::editor::update(s, d, crate::editor::EdMsg::OpenPath { side, path }, fx);
                }
                if let Some(rel) = s.pending_edit.take() {
                    let path = sftp::join(&s.remote_home, &rel);
                    crate::editor::update(
                        s,
                        d,
                        crate::editor::EdMsg::OpenPath {
                            side: Side::Remote,
                            path,
                        },
                        fx,
                    );
                }
            }
            Err(e) => s.error = Some(e),
        },
        FmMsg::Retry(_) => {
            s.error = None;
            s.status = Status::Connecting;
            fx.push(FmEffect::Close(id));
            fx.push(FmEffect::Connect {
                id,
                host: s.host.clone(),
            });
        }
        FmMsg::Navigate { side, path, .. } => {
            let p = path.trim().to_string();
            if !p.is_empty() {
                d.clear_selection(side);
                list(fx, s, d, side, p);
            }
        }
        FmMsg::Enter { side, name, .. } => {
            let p = join(s.local_side(side), &s.pane(side).path, &name);
            d.clear_selection(side);
            list(fx, s, d, side, p);
        }
        FmMsg::Up { side, .. } => {
            if let Some(p) = parent(s.local_side(side), &s.pane(side).path) {
                d.clear_selection(side);
                list(fx, s, d, side, p);
            }
        }
        FmMsg::Home { side, .. } => {
            let p = match side {
                Side::Local => s.local_home.clone(),
                Side::Remote => s.remote_home.clone(),
            };
            d.clear_selection(side);
            list(fx, s, d, side, p);
        }
        FmMsg::Refresh { side, .. } => {
            let p = s.pane(side).path.clone();
            list(fx, s, d, side, p);
        }
        FmMsg::Go { side, back, .. } => {
            let p = s.pane(side);
            let to = if back {
                p.back.last()
            } else {
                p.forward.last()
            };
            // One step at a time: the next only once this one is shown.
            if let Some(path) = to.filter(|_| !p.loading).cloned() {
                d.clear_selection(side);
                list(fx, s, d, side, path);
                s.pane_mut(side).nav = if back { Nav::Back } else { Nav::Forward };
            }
        }
        FmMsg::OpenFavorite { side, path, .. } => {
            d.clear_selection(side);
            list(fx, s, d, side, path.clone());
            s.pane_mut(side).favorite = Some(path);
        }
        FmMsg::AddFavorite { side, path, .. } => {
            let name = folder_name(s.local_side(side), &path);
            change_places(s, side, places, host_entry, fx, |p| p.add(&name, &path));
        }
        FmMsg::RemoveFavorite { side, path, .. } => {
            change_places(s, side, places, host_entry, fx, |p| p.remove(&path));
            let p = s.pane_mut(side);
            if p.gone.as_ref() == Some(&path) {
                p.gone = None;
                p.error = None;
            }
        }
        FmMsg::EditFavorites { side, .. } => {
            let rows = places.get(place_key(s, side)).map(|p| p.favorites.clone());
            d.fav_form = Some((side, rows.unwrap_or_default()));
        }
        FmMsg::SaveFavorites(_) => {
            if let Some((side, mut rows)) = d.fav_form.take() {
                let local = s.local_side(side);
                for f in &mut rows {
                    f.name = f.name.trim().to_string();
                    if f.name.is_empty() {
                        f.name = folder_name(local, &f.path);
                    }
                }
                change_places(s, side, places, host_entry, fx, |p| {
                    let changed = p.favorites != rows;
                    p.favorites = rows;
                    changed
                });
            }
        }
        FmMsg::Listed { side, result, .. } => {
            let tab = s.listing.get_mut(&side).and_then(|q| q.pop_front());
            if tab.is_some_and(|t| t != s.shown_tab_id(side)) {
                listed_away(s, side, tab.unwrap_or(0), result);
                return;
            }
            let local = s.local_side(side);
            let p = s.pane_mut(side);
            p.loading = false;
            let nav = std::mem::take(&mut p.nav);
            let favorite = p.favorite.take();
            match result {
                Ok((path, entries)) => {
                    let from = (p.path != path).then(|| {
                        p.space = None;
                        p.path.clone()
                    });
                    p.went_to(nav, &path);
                    p.entries = entries;
                    p.rev += 1;
                    p.sizes.clear();
                    p.archive = None;
                    p.error = None;
                    *d.path_mut(side) = path.clone();
                    let names: BTreeSet<String> =
                        p.entries.iter().map(|e| e.name.clone()).collect();
                    d.selected_mut(side).retain(|n| names.contains(n));
                    if let Some((s2, n)) = d.select_after.take() {
                        if s2 == side && names.contains(&n) {
                            d.select_one(side, &n);
                        } else if s2 != side {
                            d.select_after = Some((s2, n));
                        }
                    }
                    if let Some(from) = from {
                        // Up or back: the cursor on the folder come from.
                        if let Some(n) = child_towards(local, &path, &from)
                            && names.contains(&n)
                            && d.selected(side).is_empty()
                        {
                            d.select_one(side, &n);
                        }
                        change_places(s, side, places, host_entry, fx, |p| p.visit(&path));
                    }
                    let own = places.get(place_key(s, side));
                    let look = own.map(|p| p.views.look(&path)).unwrap_or_default();
                    s.pane_mut(side).look = look;
                }
                Err(e) if p.path.is_empty() => {
                    // A folder saved in the workspace is gone (#99): the home
                    // folder instead, with a note.
                    let home = match side {
                        Side::Local => s.local_home.clone(),
                        Side::Remote => s.remote_home.clone(),
                    };
                    let gone = d.path_mut(side).clone();
                    if !home.is_empty() && home != gone {
                        s.notice = Some(format!(
                            "{gone} cannot be opened ({e}); showing the home folder"
                        ));
                        list(fx, s, d, side, home);
                    } else {
                        s.pane_mut(side).error = Some(e);
                    }
                }
                Err(e) => {
                    // Keep showing the folder that worked; the path bar goes back to it.
                    p.error = Some(e);
                    p.gone = favorite;
                    // Back does not try this one again.
                    match nav {
                        Nav::Back => drop(p.back.pop()),
                        Nav::Forward => drop(p.forward.pop()),
                        Nav::New => {}
                    }
                    *d.path_mut(side) = p.path.clone();
                }
            }
        }
        FmMsg::Space {
            side, path, space, ..
        } => {
            let p = s.pane_mut(side);
            if p.path == path {
                p.space = space;
            } else if let Some(t) = s.tabs.get_mut(&side) {
                let kept = t.iter_mut().filter_map(|t| t.kept.as_deref_mut());
                for (p, _) in kept.filter(|(p, _)| p.path == path) {
                    p.space = space;
                }
            }
        }
        FmMsg::Sort { side, col, .. } => {
            let mut look = s.pane(side).look.clone();
            look.descending = look.sort == col && !look.descending;
            look.sort = col;
            set_look(s, side, look, places, host_entry, fx);
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
