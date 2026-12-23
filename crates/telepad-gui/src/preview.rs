//! Previews in the file windows (#252): the preview pane beside the panes and
//! Quick Look. Pictures, texts and lists come ready from the runtime
//! (`telepad_core::files::preview`); this draws them. Nothing is loaded from
//! outside: links and pictures of a Markdown text are shown as text.

use std::sync::Arc;

use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::files::{FileSession, FmMsg, Preview, PvState};
use telepad_core::db::human_size;
use telepad_core::files::preview::Shown;
use telepad_core::files::time_text;

use crate::files::{Fm, fm};
use crate::icons::{self, label};
use crate::turn::Spinner;
use crate::ui::{P, wrap};

/// Name and facts, then the content.
pub fn body(p: &P<'_>, f: &Fm, s: &FileSession, x: &Preview) -> AnyElement {
    let id = s.id;
    let local = s.local_side(x.side);
    let glyph = if x.is_dir { icons::FOLDER } else { icons::FILE };
    let head = wrap()
        .child(label(glyph, x.name.clone()).font_weight(FontWeight::SEMIBOLD))
        .when(!x.is_dir, |h| h.child(p.note(human_size(x.size))))
        .child(p.note(time_text(x.mtime)).text_size(px(12.)));
    let remote = "Only for files on this computer: download it first";
    let acts = wrap()
        .child(
            p.button("open-app", icons::ARROW_LINE_UP, "Open")
                .small()
                .tooltip(if local {
                    "With its app; programs and scripts are never opened"
                } else {
                    remote
                })
                .disabled(!local || x.is_dir)
                .on_click(p.send(fm(FmMsg::PreviewOpenApp(id)))),
        )
        .child(
            p.button("reveal", icons::FOLDER_OPEN, "Show in folder")
                .small()
                .tooltip(if local {
                    "In the system's file manager"
                } else {
                    remote
                })
                .disabled(!local)
                .on_click(p.send(fm(FmMsg::PreviewReveal(id)))),
        );
    let anyway = || {
        p.button("anyway", icons::IMPORT, "Load anyway")
            .small()
            .on_click(p.send(fm(FmMsg::PreviewFull(id))))
    };
    let page = div()
        .size_full()
        .flex()
        .flex_col()
        .gap_1()
        .child(head)
        .child(acts);
    match &x.state {
        PvState::Loading => page.child(wrap().child(Spinner::new()).child("Reading…")),
        PvState::Failed(e) => page.child(p.danger(e.to_string())),
        PvState::NoPreview(why) => page.child(p.note(format!("No preview: {why}."))),
        PvState::TooBig(why) => page
            .child(p.note(format!("{why}.")))
            .child(wrap().child(anyway())),
        PvState::Ready(shown) => page.children(content(p, f, x, shown, &anyway)),
    }
    .into_any_element()
}

fn content(
    p: &P<'_>,
    f: &Fm,
    x: &Preview,
    shown: &Arc<Shown>,
    anyway: &dyn Fn() -> gpui_kit::component::button::Button,
) -> Vec<AnyElement> {
    let part = |on: bool| {
        on.then(|| {
            wrap()
                .child(p.note("Only the start of the file is shown."))
                .when(!x.full, |w| w.child(anyway()))
                .into_any_element()
        })
    };
    let small = |t: String| p.note(t).text_size(px(12.)).into_any_element();
    let rest = |e: AnyElement| div().flex_1().min_h_0().child(e).into_any_element();
    let mut v = Vec::new();
    match &**shown {
        Shown::Text {
            lang,
            charset,
            part: cut,
            ..
        } => {
            v.push(small(format!("{} · {charset}", lang.name())));
            v.extend(part(*cut));
            v.extend(
                f.preview_text()
                    .map(|t| rest(crate::text_editor::show(p, t))),
            );
        }
        Shown::Markdown { blocks, part: cut } => {
            v.extend(part(*cut));
            let page = crate::markup::Paper {
                core: p.core.clone(),
                blocks: blocks.clone(),
            };
            v.push(rest(page.into_any_element()));
        }
        Shown::Image {
            src_width,
            src_height,
            format,
            ..
        } => {
            v.push(small(format!("{src_width} × {src_height} · {format}")));
            v.extend(f.preview_image().map(|i| {
                rest(
                    img(ImageSource::Render(i.clone()))
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown)
                        .into_any_element(),
                )
            }));
        }
        Shown::Archive { entries, more } => {
            let dirs = entries.iter().filter(|e| e.2).count();
            let total: u64 = entries.iter().map(|e| e.1).sum();
            v.push(small(format!(
                "{} files, {dirs} folders, {} unpacked{}",
                entries.len() - dirs,
                human_size(total),
                if *more { " (the first ones only)" } else { "" }
            )));
            let shown = shown.clone();
            let core = p.core.clone();
            v.push(rest(
                uniform_list("archive-list", entries.len(), move |range, _, cx| {
                    let p = P::new(&core, cx);
                    let Shown::Archive { entries, .. } = &*shown else {
                        return Vec::new();
                    };
                    entries[range]
                        .iter()
                        .map(|(name, size, dir)| {
                            let glyph = if *dir { icons::FOLDER } else { icons::FILE };
                            div()
                                .flex()
                                .gap_2()
                                .h(px(20.))
                                .text_size(px(12.5))
                                .child(label(glyph, name.clone()))
                                .when(!dir, |d| d.child(p.note(human_size(*size))))
                        })
                        .collect()
                })
                .size_full()
                .into_any_element(),
            ));
        }
        Shown::Folder {
            files,
            folders,
            bytes,
        } => {
            v.push(
                div()
                    .child(format!("{files} file(s), {folders} folder(s)"))
                    .into_any_element(),
            );
            v.push(small(format!(
                "{} in the files directly in it; Properties counts the folders inside too",
                human_size(*bytes)
            )));
        }
    }
    v
}
