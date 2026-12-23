//! Language, indentation, line endings, encoding.

use super::*;

/// How a text is written.
pub(super) fn format(
    s: &mut FileSession,
    d: &mut FileDraft,
    fx: &mut Vec<FmEffect>,
    msg: EdMsg,
) -> bool {
    let id = s.id;
    let e = &mut s.editor;
    let dr = &mut d.editor;
    match msg {
        EdMsg::SetLang(tab, lang) => {
            if let Some(t) = e.tab_mut(tab) {
                t.lang = lang;
                if !has_preview(lang) {
                    t.view = EdView::Code;
                }
            }
        }
        EdMsg::SetIndent(tab, to) => {
            if let Some(t) = e.tab_mut(tab)
                && indent_allowed(t.lang, to)
            {
                t.indent = to;
            }
        }
        EdMsg::ConvertIndent { tab, to, sel } => {
            if let Some(t) = e.tab_mut(tab)
                && t.state == TabState::Ready
                && indent_allowed(t.lang, to)
                && let Some(text) = dr.texts.get_mut(&tab)
            {
                *text = convert_indent(text, sel, t.indent, to);
                t.indent = to;
            }
        }
        EdMsg::SetEol(tab, crlf) => {
            if let Some(t) = e.tab_mut(tab)
                && t.state == TabState::Ready
            {
                t.crlf = crlf;
                t.mixed = false;
            }
        }
        EdMsg::SaveWithEncoding(tab, charset, bom) => {
            if let Some(t) = e.tab_mut(tab)
                && t.state == TabState::Ready
            {
                t.charset = charset;
                t.bom = bom && charset.bom().is_some();
                t.error = None;
            }
        }
        EdMsg::ReopenWithEncoding(tab, charset) => {
            let Some(t) = e.tab(tab) else {
                return false;
            };
            if t.saving.is_some() || t.state == TabState::Loading {
                return false;
            }
            if dr.dirty(t) {
                e.active = Some(tab);
                e.reopen_ask = Some((tab, charset));
            } else {
                reopen(id, e, tab, charset, fx);
            }
        }
        EdMsg::ReopenAnswer(discard) => {
            if let Some((tab, charset)) = e.reopen_ask.take()
                && discard
            {
                reopen(id, e, tab, charset, fx);
            }
        }
        other => {
            debug_assert!(false, "not here: {other:?}");
        }
    }
    false
}
