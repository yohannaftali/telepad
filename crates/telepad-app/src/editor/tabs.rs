//! Tabs of the editor: open, load, save, close.

use super::*;

/// Tabs. Returns whether the window closes.
pub(super) fn tabs(
    s: &mut FileSession,
    d: &mut FileDraft,
    fx: &mut Vec<FmEffect>,
    msg: EdMsg,
) -> bool {
    let id = s.id;
    let e = &mut s.editor;
    let dr = &mut d.editor;
    match msg {
        EdMsg::EndCompare => e.compare = None,
        EdMsg::Open { side, name } => {
            if s.status != Status::Ready || (side == Side::Remote && s.mode == Mode::Fallback) {
                return false;
            }
            let pane = s.pane(side);
            let Some(entry) = pane.entries.iter().find(|x| x.name == name) else {
                return false;
            };
            if entry.is_dir() {
                return false;
            }
            let (kind, size) = (entry.kind, entry.size);
            let path = if s.local_side(side) {
                local_join(&pane.path, &name)
            } else {
                sftp::join(&pane.path, &name)
            };
            let e = &mut s.editor;
            if let Some(t) = e.tabs.iter().find(|t| t.side == side && t.path == path) {
                e.active = Some(t.id);
                return false;
            }
            e.next += 1;
            let tab = e.next;
            // A link's size is the link's own; the runtime checks the target.
            let state = if kind == Kind::File && size > MAX_EDIT {
                TabState::Failed(text::too_big(size))
            } else {
                fx.push(FmEffect::Load {
                    id,
                    tab,
                    side,
                    path: path.clone(),
                    load: Load::Open,
                    charset: None,
                });
                TabState::Loading
            };
            e.tabs.push(EdTab::new(tab, side, path, name, state));
            e.active = Some(tab);
        }
        EdMsg::OpenPath { side, path } => {
            if s.status != Status::Ready || (side == Side::Remote && s.mode == Mode::Fallback) {
                return false;
            }
            let e = &mut s.editor;
            if let Some(t) = e.tabs.iter().find(|t| t.side == side && t.path == path) {
                e.active = Some(t.id);
                return false;
            }
            e.next += 1;
            let tab = e.next;
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
            fx.push(FmEffect::Load {
                id,
                tab,
                side,
                path: path.clone(),
                load: Load::Open,
                charset: None,
            });
            e.tabs
                .push(EdTab::new(tab, side, path, name, TabState::Loading));
            e.active = Some(tab);
        }
        EdMsg::Loaded { tab, load, result } => {
            let mine = dr.texts.get(&tab).cloned().unwrap_or_default();
            let Some(t) = e.tab_mut(tab) else {
                return false;
            };
            match (load, result) {
                (Load::Open | Load::Reload, Ok((doc, stamp))) => {
                    if load == Load::Open && t.lang == Lang::Plain {
                        t.lang = Lang::detect(&t.path, doc.text.lines().next().unwrap_or(""));
                    }
                    t.state = TabState::Ready;
                    t.indent = Indent::detect(&doc.text);
                    t.crlf = doc.crlf;
                    t.mixed = doc.mixed;
                    t.bom = doc.bom;
                    t.charset = doc.charset;
                    t.guessed = doc.guessed;
                    t.saved_format = t.format();
                    t.stamp = Some(stamp);
                    t.saved = doc.text.clone();
                    t.error = None;
                    t.conflict = None;
                    dr.texts.insert(tab, doc.text);
                }
                (Load::Open, Err(why)) => t.state = TabState::Failed(why),
                (Load::Reload, Err(why)) => t.error = Some(why),
                (Load::Diff, result) => {
                    if let Some(c) = t.conflict.as_mut() {
                        c.diff_loading = false;
                        c.diff = Some(result.and_then(|(doc, _)| diff(&doc.text, &mine)));
                    }
                }
                (Load::Insert, Ok((doc, _))) => dr.insert = Some((tab, doc.text)),
                (Load::Insert, Err(why)) => t.error = Some(why),
            }
        }
        EdMsg::Activate(tab) => {
            if e.tab(tab).is_some() {
                e.active = Some(tab);
            }
        }
        EdMsg::SetView(tab, view) => {
            if let Some(t) = e.tab_mut(tab)
                && has_preview(t.lang)
            {
                t.view = view;
            }
        }
        EdMsg::Close(tab) => {
            let Some(t) = e.tab(tab) else {
                return false;
            };
            if dr.dirty(t) {
                e.active = Some(tab);
                e.ask = Some(Unsaved::Tab(tab));
            } else {
                remove(e, dr, tab);
            }
        }
        EdMsg::Save(tab) => save(id, e, dr, tab, true, fx),
        EdMsg::Saved { tab, result } => {
            let Some(t) = e.tab_mut(tab) else {
                return false;
            };
            let written = t.saving.take();
            let format = t.saving_format.take();
            let new_path = t.saving_path.take();
            match result {
                Ok(stamp) => {
                    t.saved = written.unwrap_or_default();
                    if let Some(p) = new_path {
                        t.name = p.rsplit(['/', '\\']).next().unwrap_or(&p).to_string();
                        t.path = p;
                    }
                    if let Some(f) = format {
                        t.saved_format = f;
                        t.guessed = false;
                    }
                    t.stamp = Some(stamp);
                    t.error = None;
                    if t.close_after_save {
                        remove(e, dr, tab);
                    }
                    if e.close_window_after_save && e.tabs.iter().all(|t| t.saving.is_none()) {
                        e.close_window_after_save = false;
                        if e.tabs.iter().all(|t| !dr.dirty(t)) {
                            return true;
                        }
                    }
                }
                Err(err) => {
                    t.close_after_save = false;
                    match err {
                        SaveError::Changed(now) => {
                            t.conflict = Some(Conflict {
                                now,
                                diff_loading: false,
                                diff: None,
                            })
                        }
                        SaveError::Failed(why) => t.error = Some(why),
                    }
                    e.close_window_after_save = false;
                    e.active = Some(tab);
                }
            }
        }
        EdMsg::Overwrite(tab) => {
            if let Some(t) = e.tab_mut(tab) {
                t.conflict = None;
            }
            save(id, e, dr, tab, false, fx);
        }
        EdMsg::Reload(tab) => {
            if let Some(t) = e.tab_mut(tab) {
                t.conflict = None;
                fx.push(FmEffect::Load {
                    id,
                    tab,
                    side: t.side,
                    path: t.path.clone(),
                    load: Load::Reload,
                    charset: reread_as(t),
                });
            }
        }
        EdMsg::ShowDiff(tab) => {
            if let Some(t) = e.tab_mut(tab)
                && let Some(c) = t.conflict.as_mut()
                && !c.diff_loading
            {
                c.diff_loading = true;
                c.diff = None;
                fx.push(FmEffect::Load {
                    id,
                    tab,
                    side: t.side,
                    path: t.path.clone(),
                    load: Load::Diff,
                    charset: reread_as(t),
                });
            }
        }
        EdMsg::KeepEditing(tab) => {
            if let Some(t) = e.tab_mut(tab) {
                t.conflict = None;
            }
        }
        EdMsg::Answer(a) => {
            let Some(q) = e.ask.take() else {
                return false;
            };
            match (q, a) {
                (_, Answer::Cancel) => {}
                (Unsaved::Tab(tab), Answer::Save) => {
                    if let Some(t) = e.tab_mut(tab) {
                        t.close_after_save = true;
                    }
                    save(id, e, dr, tab, true, fx);
                }
                (Unsaved::Tab(tab), Answer::Discard) => remove(e, dr, tab),
                (Unsaved::All { window }, Answer::Save) => {
                    let ids: Vec<TabId> = e.tabs.iter().map(|t| t.id).collect();
                    for tab in ids {
                        let dirty = e.tab(tab).is_some_and(|t| dr.dirty(t));
                        if dirty {
                            if let Some(t) = e.tab_mut(tab) {
                                t.close_after_save = true;
                            }
                            save(id, e, dr, tab, true, fx);
                        } else {
                            remove(e, dr, tab);
                        }
                    }
                    if e.tabs.iter().any(|t| t.saving.is_some()) {
                        e.close_window_after_save = window;
                    } else {
                        return window;
                    }
                }
                (Unsaved::All { window }, Answer::Discard) => {
                    e.tabs.clear();
                    e.active = None;
                    dr.texts.clear();
                    return window;
                }
            }
        }
        EdMsg::CloseWindow => {
            if has_unsaved(e, dr) {
                e.ask = Some(Unsaved::All { window: false });
            } else {
                e.tabs.clear();
                e.active = None;
                dr.texts.clear();
            }
        }
        other => {
            debug_assert!(false, "not here: {other:?}");
        }
    }
    false
}
