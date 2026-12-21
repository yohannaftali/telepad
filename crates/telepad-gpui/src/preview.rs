//! Previews in the file windows (#252): the preview pane beside the panes and
//! Quick Look. Pictures, texts and lists come ready from the runtime
//! (`telepad_core::files::preview`); this draws them. Nothing is loaded from
//! outside: links and pictures of a Markdown text are shown as text.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::files::{FileSession, FmMsg, Preview, PvState};
use telepad_core::db::human_size;
use telepad_core::files::preview::Shown;
use telepad_core::files::time_text;

use crate::files::{Fm, fm};
use crate::icons::{self, label};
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
        PvState::Failed(e) => page.child(p.red(e.to_string())),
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
        Shown::Markdown { text, part: cut } => {
            v.extend(part(*cut));
            let blocks = markdown(text);
            v.push(rest(
                div()
                    .id("markdown")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pr_2()
                    .children(blocks.into_iter().map(|b| b.draw(p)))
                    .into_any_element(),
            ));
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

// ---------------------------------------------------------------- markdown

/// How a piece of a Markdown text looks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    weak: bool,
}

/// A paragraph, heading, list item or block of code.
#[derive(Debug, Default, PartialEq)]
struct Block {
    text: String,
    runs: Vec<(Range<usize>, Look)>,
    /// 1 = the largest heading, 0 = none.
    heading: u8,
    code: bool,
    rule: bool,
    depth: usize,
}

impl Block {
    fn push(&mut self, text: &str, look: Look) {
        let from = self.text.len();
        self.text.push_str(text);
        self.runs.push((from..self.text.len(), look));
    }

    fn draw(self, p: &P<'_>) -> Div {
        let t = p.cx.theme();
        if self.rule {
            return div().flex_none().my_2().h(px(1.)).w_full().bg(t.border);
        }
        let blue: Hsla = rgb(crate::theme::pal(p.cx).blue).into();
        let runs: Vec<_> = self
            .runs
            .into_iter()
            .filter(|(r, l)| !r.is_empty() && *l != Look::default())
            .map(|(r, l)| {
                let style = HighlightStyle {
                    color: match (l.link, l.weak) {
                        (true, _) => Some(blue),
                        (_, true) => Some(t.muted_foreground),
                        _ => None,
                    },
                    font_weight: l.bold.then_some(FontWeight::BOLD),
                    font_style: l.italic.then_some(FontStyle::Italic),
                    background_color: l.code.then_some(t.secondary),
                    ..Default::default()
                };
                (r, style)
            })
            .collect();
        let size = match self.heading {
            1 => 22.0,
            2 => 19.0,
            3 => 17.0,
            4..=6 => 15.0,
            _ => 14.0,
        };
        div()
            .flex_none()
            .w_full()
            .pl(px(16.0 * self.depth as f32))
            .text_size(px(size))
            .when(self.heading > 0, |d| {
                d.pt_1().font_weight(FontWeight::SEMIBOLD)
            })
            .when(self.code, |d| {
                d.p_2()
                    .rounded(px(4.))
                    .bg(t.secondary)
                    .font_family(t.mono_font_family.clone())
                    .text_size(px(12.5))
            })
            .child(StyledText::new(self.text).with_highlights(runs))
    }
}

/// Markdown as blocks of text: headings, emphasis, code, lists and quotes.
/// Links are shown with their address and never opened; pictures by their
/// text only.
fn markdown(text: &str) -> Vec<Block> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out: Vec<Block> = Vec::new();
    let mut b = Block::default();
    let mut look = Look::default();
    let mut links: Vec<String> = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote = 0usize;
    let mut code = false;
    let weak = Look {
        weak: true,
        ..Default::default()
    };
    for ev in Parser::new_ext(text, opts) {
        let now = Look {
            link: !links.is_empty(),
            weak: quote > 0,
            ..look
        };
        // The end of a block: what was collected becomes one.
        let mut flush = |b: &mut Block, code: bool, depth: usize| {
            let mut done = std::mem::take(b);
            if !done.text.trim().is_empty() {
                done.text.truncate(done.text.trim_end().len());
                let n = done.text.len();
                for (r, _) in &mut done.runs {
                    *r = r.start.min(n)..r.end.min(n);
                }
                (done.code, done.depth) = (code, depth);
                out.push(done);
            }
        };
        let depth = lists.len().saturating_sub(1) + quote;
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut b, false, depth);
                b.heading = level as u8;
            }
            Event::Start(Tag::Strong) => look.bold = true,
            Event::End(TagEnd::Strong) => look.bold = false,
            Event::Start(Tag::Emphasis) => look.italic = true,
            Event::End(TagEnd::Emphasis) => look.italic = false,
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut b, false, depth);
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut b, false, depth);
                quote = quote.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut b, false, depth);
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                flush(&mut b, true, depth);
                code = false;
            }
            Event::Start(Tag::List(first)) => {
                flush(&mut b, false, depth);
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut b, false, depth);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut b, false, depth);
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                b.push(&mark, now);
            }
            Event::End(
                TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::Paragraph
                | TagEnd::TableRow
                | TagEnd::TableHead,
            ) => flush(&mut b, false, depth),
            Event::Start(Tag::Link { dest_url, .. }) => links.push(dest_url.to_string()),
            Event::End(TagEnd::Link) => {
                if let Some(url) = links.pop() {
                    b.push(&format!(" ({url})"), weak);
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                b.push(&format!("[picture {dest_url}: "), weak);
            }
            Event::End(TagEnd::Image) => b.push("]", weak),
            Event::Text(t) => b.push(&t, if code { Look::default() } else { now }),
            Event::Code(t) => b.push(&t, Look { code: true, ..now }),
            Event::SoftBreak => b.push(" ", now),
            Event::HardBreak => b.push("\n", now),
            Event::End(TagEnd::TableCell) => b.push("  │  ", weak),
            Event::TaskListMarker(done) => b.push(if done { "[x] " } else { "[ ] " }, now),
            Event::Rule => {
                flush(&mut b, false, depth);
                out.push(Block {
                    rule: true,
                    ..Default::default()
                });
            }
            Event::Html(t) | Event::InlineHtml(t) => b.push(&t, weak),
            _ => {}
        }
    }
    if !b.text.trim().is_empty() {
        b.code = code;
        out.push(b);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Look, markdown};

    #[test]
    fn markdown_becomes_blocks_and_links_stay_text() {
        let b = markdown(
            "# Title\n\nSee **this** [page](https://example.org).\n\n- one\n  1. deep\n\n\
             ```\nlet x;\n```\n\n![logo](https://example.org/a.png)\n",
        );
        let text: Vec<&str> = b.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "Title",
                "See this page (https://example.org).",
                "• one",
                "1. deep",
                "let x;",
                "[picture https://example.org/a.png: logo]"
            ]
        );
        assert_eq!((b[0].heading, b[3].depth, b[4].code), (1, 1, true));
        let bold = Look {
            bold: true,
            ..Default::default()
        };
        assert!(b[1].runs.contains(&(4..8, bold)));
        assert!(
            b.iter()
                .all(|b| b.runs.iter().all(|r| r.0.end <= b.text.len()))
        );
    }
}
