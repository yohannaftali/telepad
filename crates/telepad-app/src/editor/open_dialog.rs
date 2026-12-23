//! Open, Save as and Insert.

use super::*;

/// The dialog that picks a file.
pub(super) fn open_dialog(
    s: &mut FileSession,
    d: &mut FileDraft,
    fx: &mut Vec<FmEffect>,
    msg: EdMsg,
) -> bool {
    let id = s.id;
    let e = &mut s.editor;
    let dr = &mut d.editor;
    match msg {
        EdMsg::ShowOpen | EdMsg::ShowSaveAs | EdMsg::ShowInsert => {
            if s.status != Status::Ready {
                return false;
            }
            let active = s
                .editor
                .active
                .filter(|a| s.editor.tab(*a).is_some_and(|t| t.state == TabState::Ready));
            let mode = match (&msg_kind(&msg), active) {
                (0, _) => OpenMode::Open,
                (1, Some(a)) => OpenMode::SaveAs(a),
                (2, Some(a)) => OpenMode::Insert(a),
                _ => return false,
            };
            let (side, dir) = match s.editor.active.and_then(|a| s.editor.tab(a)) {
                Some(t) => {
                    let local = s.local_side(t.side);
                    let dir =
                        crate::files::parent(local, &t.path).unwrap_or_else(|| t.path.clone());
                    (t.side, dir)
                }
                None => (Side::Remote, s.remote.path.clone()),
            };
            let error = (side == Side::Remote && s.mode == Mode::Fallback)
                .then(|| "Editing needs SFTP on the host".to_string());
            d.editor.open_path = dir.clone();
            d.editor.open_filter.clear();
            d.editor.open_sel = None;
            if let OpenMode::SaveAs(a) = mode {
                d.editor.save_name = s.editor.tab(a).map(|t| t.name.clone()).unwrap_or_default();
            }
            let loading = error.is_none();
            if loading {
                fx.push(FmEffect::Browse {
                    id,
                    side,
                    path: dir.clone(),
                });
            }
            s.editor.open = Some(OpenDialog {
                mode,
                side,
                dir,
                entries: Vec::new(),
                loading,
                error,
                replace: None,
            });
        }
        EdMsg::SaveAsPath(typed) => {
            let Some(o) = s.editor.open.as_ref() else {
                return false;
            };
            let OpenMode::SaveAs(tab) = o.mode else {
                return false;
            };
            let typed = typed.trim().to_string();
            let local = s.local_side(o.side);
            let name = typed.rsplit(['/', '\\']).next().unwrap_or("").to_string();
            if name.is_empty() {
                if let Some(o) = s.editor.open.as_mut() {
                    o.error = Some("Type a file name".into());
                }
                return false;
            }
            let path = if typed.len() == name.len() {
                crate::files::join(local, &o.dir, &name)
            } else {
                typed.clone()
            };
            let in_dir = crate::files::join(local, &o.dir, &name) == path;
            let existing = in_dir
                .then(|| o.entries.iter().find(|e| e.name == name))
                .flatten();
            if existing.is_some_and(|e| e.is_dir()) {
                if let Some(o) = s.editor.open.as_mut() {
                    o.error = Some(format!("{name} is a folder"));
                }
                return false;
            }
            if existing.is_some() && o.replace.as_deref() != Some(path.as_str()) {
                if let Some(o) = s.editor.open.as_mut() {
                    o.replace = Some(path);
                    o.error = None;
                }
                return false;
            }
            s.editor.open = None;
            save_as(id, &mut s.editor, &d.editor, tab, path, fx);
        }
        EdMsg::SaveAsReplace => {
            let Some(path) = s.editor.open.as_ref().and_then(|o| o.replace.clone()) else {
                return false;
            };
            return update(s, d, EdMsg::SaveAsPath(path), fx);
        }
        EdMsg::Browse(path) => {
            let Some(o) = e.open.as_mut() else {
                return false;
            };
            let path = path.trim().to_string();
            if path.is_empty() || o.loading {
                return false;
            }
            o.loading = true;
            o.error = None;
            dr.open_sel = None;
            fx.push(FmEffect::Browse {
                id,
                side: o.side,
                path,
            });
        }
        EdMsg::Browsed(result) => {
            let Some(o) = e.open.as_mut() else {
                return false;
            };
            o.loading = false;
            match result {
                Ok((dir, mut entries)) => {
                    entries.sort_by(|a, b| {
                        b.is_dir()
                            .cmp(&a.is_dir())
                            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    });
                    dr.open_path = dir.clone();
                    dr.open_filter.clear();
                    o.dir = dir;
                    o.entries = entries;
                    o.error = None;
                }
                Err(why) => o.error = Some(why),
            }
        }
        EdMsg::PickOpen(name) => {
            let Some(side) = s.editor.open.as_ref().map(|o| o.side) else {
                return false;
            };
            let mode = s.editor.open.as_ref().map(|o| o.mode);
            let local = s.local_side(side);
            let Some(o) = s.editor.open.as_ref() else {
                return false;
            };
            if name == ".." {
                if let Some(up) = crate::files::parent(local, &o.dir) {
                    return update(s, d, EdMsg::Browse(up), fx);
                }
                return false;
            }
            let Some(entry) = o.entries.iter().find(|x| x.name == name) else {
                return false;
            };
            let path = crate::files::join(local, &o.dir, &name);
            if entry.is_dir() {
                return update(s, d, EdMsg::Browse(path), fx);
            }
            match mode {
                Some(OpenMode::SaveAs(_)) => {
                    d.editor.save_name = name;
                    return update(s, d, EdMsg::SaveAsPath(path), fx);
                }
                Some(OpenMode::Insert(tab)) => {
                    s.editor.open = None;
                    fx.push(FmEffect::Load {
                        id,
                        tab,
                        side,
                        path,
                        load: Load::Insert,
                        charset: None,
                    });
                    return false;
                }
                _ => {}
            }
            s.editor.open = None;
            return update(s, d, EdMsg::OpenPath { side, path }, fx);
        }
        EdMsg::CloseOpen => e.open = None,
        other => {
            debug_assert!(false, "not here: {other:?}");
        }
    }
    false
}
