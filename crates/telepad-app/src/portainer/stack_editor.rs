//! The stack editor and its variables.

use super::*;

/// Review, update, variables.
pub(super) fn stack_editor(
    m: &mut Model,
    d: &mut PtDraft,
    fx: &mut Vec<Effect>,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
    msg: PtMsg,
) {
    match msg {
        PtMsg::EditorReview(editor) => {
            let (Some(e), Some(dr)) = (
                m.pt_editors.iter_mut().find(|e| e.id == editor),
                d.editors.get_mut(&editor),
            ) else {
                return;
            };
            e.error = None;
            if e.detail.as_ref().is_some_and(|x| x.git.is_some()) {
                e.error = Some("A git-based stack is edited in Portainer".into());
                return;
            }
            if dr.file.trim().is_empty() {
                e.error = Some("The compose file is empty".into());
                return;
            }
            let mut seen = std::collections::BTreeSet::new();
            for v in &dr.vars {
                if let Err(err) = check_var_name(v.name.trim()) {
                    e.error = Some(err);
                    return;
                }
                if !seen.insert(v.name.trim().to_string()) {
                    e.error = Some(format!("The variable {} is there twice", v.name.trim()));
                    return;
                }
            }
            dr.review = true;
        }
        PtMsg::EditorBack(editor) => {
            if let Some(dr) = d.editors.get_mut(&editor) {
                dr.review = false;
            }
        }
        PtMsg::EditorUpdate { editor, force } => {
            let (Some(e), Some(dr)) = (
                m.pt_editors.iter().find(|e| e.id == editor),
                d.editors.get(&editor),
            ) else {
                return;
            };
            let Some(detail) = &e.detail else {
                return;
            };
            if e.saving || detail.git.is_some() {
                return;
            }
            let vars: Vec<EnvVar> = dr
                .vars
                .iter()
                .map(|v| EnvVar {
                    name: v.name.trim().to_string(),
                    value: v.value.clone(),
                })
                .collect();
            let mut changes = var_changes(&detail.env, &vars);
            if detail.file != dr.file {
                changes.insert(0, "compose file changed".into());
            }
            let summary = if changes.is_empty() {
                "redeploy without changes".to_string()
            } else {
                changes.join(", ")
            };
            let upd = StackUpdate {
                id: e.stack_id,
                env: e.env_id,
                file: dr.file.clone(),
                vars,
                prune: dr.prune,
                repull: dr.repull,
            };
            let expect = (!force).then_some(detail.updated);
            let Some((p, host)) = target(m, &e.portainer) else {
                return;
            };
            if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) {
                e.saving = true;
                e.error = None;
            }
            fx.push(Effect::Portainer(PtEffect::Update {
                p,
                host,
                editor,
                upd,
                expect,
                summary,
            }));
        }
        PtMsg::StackUpdated { editor, result } => {
            let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) else {
                return;
            };
            e.saving = false;
            match result {
                Ok(()) => {
                    let (portainer, name) = (e.portainer.clone(), e.name.clone());
                    if let Some(dr) = d.editors.get_mut(&editor) {
                        dr.review = false;
                    }
                    say(
                        m,
                        format!(
                            "Portainer {portainer}: stack {name} updated; Portainer deploys it in the background"
                        ),
                    );
                    fx.extend(load_stack(m, editor));
                    fx.extend(read(m, &portainer, None, now, say));
                }
                Err(ReadError::Changed) => e.conflict = true,
                Err(err) => e.error = Some(err.to_string()),
            }
        }
        PtMsg::EditorReload(editor) => fx.extend(load_stack(m, editor)),
        PtMsg::EditorClose(editor) => {
            let dirty = match (
                m.pt_editors.iter().find(|e| e.id == editor),
                d.editors.get(&editor),
            ) {
                (Some(e), Some(dr)) => editor_dirty(e, dr),
                _ => false,
            };
            if dirty {
                if let Some(dr) = d.editors.get_mut(&editor) {
                    dr.ask_close = true;
                }
            } else {
                m.pt_editors.retain(|e| e.id != editor);
                d.editors.remove(&editor);
            }
        }
        PtMsg::EditorDiscard(editor) => {
            m.pt_editors.retain(|e| e.id != editor);
            d.editors.remove(&editor);
        }
        PtMsg::OpenVars(editor) => {
            if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) {
                if e.vars_open {
                    m.ws.open(Win::PtVars(editor));
                } else {
                    e.vars_open = true;
                }
            }
        }
        PtMsg::CloseVars(editor) => {
            if let Some(e) = m.pt_editors.iter_mut().find(|e| e.id == editor) {
                e.vars_open = false;
            }
            if let Some(dr) = d.editors.get_mut(&editor) {
                dr.paste = None;
            }
        }
        PtMsg::VarsFromFile(editor) => {
            if vars_editable(m, editor) {
                fx.push(Effect::Portainer(PtEffect::PickEnvFile { editor }));
            }
        }
        PtMsg::VarsFile {
            editor,
            name,
            result,
        } => {
            let text = match result {
                Ok(t) => t,
                Err(e) => {
                    set_notice(m, editor, Err(format!("{name}: {e}")));
                    return;
                }
            };
            take_vars(m, d, editor, &text, &name);
        }
        PtMsg::VarsPasteOpen(editor) => {
            if vars_editable(m, editor)
                && let Some(dr) = d.editors.get_mut(&editor)
            {
                dr.paste = Some(String::new());
            }
        }
        PtMsg::VarsPasteCancel(editor) => {
            if let Some(dr) = d.editors.get_mut(&editor) {
                dr.paste = None;
            }
        }
        PtMsg::VarsPaste(editor) => {
            let Some(text) = d.editors.get(&editor).and_then(|dr| dr.paste.clone()) else {
                return;
            };
            if take_vars(m, d, editor, &text, "the pasted text")
                && let Some(dr) = d.editors.get_mut(&editor)
            {
                dr.paste = None;
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
