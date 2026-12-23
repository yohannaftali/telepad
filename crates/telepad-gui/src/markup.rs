//! Draws a formatted text (#327): the blocks of
//! `telepad_core::files::markup`, only those on screen. Used by the preview
//! of the file windows and by the editor.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_core::files::markup::{Block, Look, Row, unchanged};

use crate::core::Core;
use crate::formula::{self, Formula, Picture};
use crate::ui::P;

pub type Blocks = Arc<Vec<Block>>;

/// A list for blocks still to come.
pub fn new_list() -> ListState {
    ListState::new(0, ListAlignment::Top, px(800.))
}

/// `list` shows `new` from now on: what did not change keeps its height and
/// the scroll position.
pub fn swap(list: &ListState, old: &[Block], new: &[Block]) {
    let (head, tail) = unchanged(old, new);
    if (head + tail, old.len()) != (old.len(), new.len()) {
        list.splice(head..old.len() - tail, new.len() - tail - head);
    }
}

/// The blocks of a text, or why there is nothing to see.
pub fn sheet(core: &Entity<Core>, list: &ListState, blocks: &Blocks, cx: &App) -> Stateful<Div> {
    let page = div().id("markdown").size_full();
    if blocks.is_empty() {
        return page
            .p_2()
            .text_color(cx.theme().muted_foreground)
            .child("Nothing to show: the file has no text yet.");
    }
    let (core, blocks) = (core.clone(), blocks.clone());
    let items = gpui_kit::list(list.clone(), move |n, window, cx| {
        let Some(b) = blocks.get(n) else {
            return div().into_any_element();
        };
        let parts = Parts::of(b, window, cx);
        draw(&P::new(&core, cx), b, &parts)
            .id(("block", n))
            .into_any_element()
    });
    page.child(items.size_full()).vertical_scrollbar(list)
}

/// A formatted text that keeps its own scroll position.
#[derive(IntoElement)]
pub struct Paper {
    pub core: Entity<Core>,
    pub blocks: Blocks,
}

impl RenderOnce for Paper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kept = window.use_keyed_state("paper", cx, |_, _| (new_list(), Blocks::default()));
        let list = kept.update(cx, |(list, seen), _| {
            if !Arc::ptr_eq(seen, &self.blocks) {
                // Another text starts at its top.
                list.reset(self.blocks.len());
                *seen = self.blocks.clone();
            }
            list.clone()
        });
        sheet(&self.core, &list, &self.blocks, cx)
    }
}

fn style(p: &P<'_>, l: &Look) -> HighlightStyle {
    let t = p.cx.theme();
    HighlightStyle {
        color: match (l.link, l.weak) {
            (true, _) => Some(crate::theme::pal(p.cx).link.into()),
            (_, true) => Some(t.muted_foreground),
            _ => None,
        },
        font_weight: l.bold.then_some(FontWeight::BOLD),
        font_style: l.italic.then_some(FontStyle::Italic),
        background_color: l.code.then_some(t.secondary),
        strikethrough: l.struck.then_some(StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        ..Default::default()
    }
}

/// Size of a block's text.
pub fn size_of(b: &Block) -> f32 {
    match b.heading {
        1 => 22.0,
        2 => 19.0,
        3 => 17.0,
        4..=6 => 15.0,
        _ if b.code => 12.5,
        _ if b.formula => 16.0,
        _ => 14.0,
    }
}

/// What a block needs besides its text.
struct Parts {
    formulas: Vec<Formula>,
    /// From the bottom of a line of text up to where the letters stand.
    below: f32,
}

/// Height of a line of text with formulas in it.
const LINE: f32 = 1.6;

impl Parts {
    fn of(b: &Block, window: &mut Window, cx: &mut App) -> Parts {
        let formulas = formula::of(b, window, cx);
        let size = px(size_of(b));
        let text = window.text_system();
        let font = text.resolve_font(&window.text_style().font());
        // Some systems give the part below the line as a negative number.
        let (up, down) = (text.ascent(font, size), text.descent(font, size).abs());
        let below = (size * LINE - up - down) / 2.0 + down;
        Parts {
            formulas,
            below: below.into(),
        }
    }
}

/// A part of a block's text; with formulas, word by word around them.
fn flow(p: &P<'_>, b: &Block, part: &Range<usize>, x: &Parts) -> AnyElement {
    let here = |r: &Range<usize>| r.start.max(part.start)..r.end.min(part.end);
    let runs = b.runs.iter().map(|(r, l)| (here(r), l));
    if !b.runs.iter().any(|(_, l)| l.math) {
        let runs: Vec<_> = runs
            .filter(|(r, l)| !r.is_empty() && **l != Look::default())
            .map(|(r, l)| (r.start - part.start..r.end - part.start, style(p, l)))
            .collect();
        let text = b.text[part.clone()].to_string();
        return StyledText::new(text)
            .with_highlights(runs)
            .into_any_element();
    }
    // A formula that goes deep below its line pushes the whole line up.
    let deep = |f: &Formula| match f {
        Formula::Ready(f) => f.below,
        _ => 0.0,
    };
    let deepest = x.formulas.iter().map(deep).fold(x.below, f32::max);
    let raise = deepest - x.below;
    let mut formulas = x.formulas.iter();
    let height = px(size_of(b) * LINE);
    // What has no space between it stays on one line: "($x$),".
    let new = || div().flex().items_end().max_w_full();
    let mut joined = new();
    let mut line = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_end()
        .line_height(height)
        // As high as a line of text, also with a small formula only.
        .child(div().w_0().h(height).mb(px(raise)));
    for (n, (r, l)) in runs.enumerate() {
        let drawn = if l.math { formulas.next() } else { None };
        if r.is_empty() {
            continue;
        }
        let text = &b.text[r.clone()];
        match drawn {
            Some(Formula::Ready(f)) => {
                joined = joined.child(shape(n, text, f).max_w_full().mb(px(deepest - f.below)));
            }
            Some(f) => joined = joined.child(source(p, ("formula", n), text, f).mb(px(raise))),
            None => {
                for word in text.split_inclusive([' ', '\n']) {
                    let end = word.ends_with('\n');
                    let space = word.ends_with([' ', '\n']);
                    let word = word.trim_end_matches('\n').to_string();
                    let run = (0..word.len(), style(p, l));
                    let word = StyledText::new(word).with_highlights([run]);
                    joined = joined.child(div().min_w_0().mb(px(raise)).child(word));
                    if space {
                        line = line.child(std::mem::replace(&mut joined, new()));
                    }
                    if end {
                        line = line.child(div().w_full());
                    }
                }
            }
        }
    }
    line.child(joined).into_any_element()
}

/// The picture of a formula; its name is the source.
fn shape(n: usize, tex: &str, f: &Picture) -> Stateful<Div> {
    div()
        .id(("picture", n))
        .role(Role::Image)
        .aria_label(tex.to_string())
        .flex_none()
        .w(px(f.width))
        .h(px(f.height))
        .child(
            img(ImageSource::Render(f.image.clone()))
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
}

/// A formula not drawn (yet): its source, and why.
fn source(p: &P<'_>, id: impl Into<ElementId>, tex: &str, f: &Formula) -> Stateful<Div> {
    let t = p.cx.theme();
    div()
        .id(id)
        .min_w_0()
        .font_family(t.mono_font_family.clone())
        .text_color(t.muted_foreground)
        .child(tex.to_string())
        .when_some(
            match f {
                Formula::Failed(why) => Some(why.clone()),
                _ => None,
            },
            |d, why| {
                d.bg(t.secondary).tooltip(move |w, cx| {
                    Tooltip::new(format!("This formula cannot be drawn: {why}")).build(w, cx)
                })
            },
        )
}

/// A formula on its own line; one wider than the page scrolls.
fn own_line(p: &P<'_>, b: &Block, x: &Parts) -> Stateful<Div> {
    let d = div().id("own-line").w_full().px_4().py_1();
    match x.formulas.first() {
        Some(Formula::Ready(f)) => d.flex().overflow_x_scroll().child(shape(0, &b.text, f)),
        Some(f) => d.child(source(p, "source", &b.text, f).text_size(px(12.5))),
        None => d,
    }
}

/// A table row: the columns share the width by their longest texts, at most
/// what these need.
fn row(p: &P<'_>, b: &Block, r: &Row, x: &Parts) -> Div {
    let t = p.cx.theme();
    let wide = |n: usize| r.widths.get(n).map_or(4, |w| (*w).clamp(4, 60)) as f32;
    let need: f32 = (0..r.cells.len()).map(|n| wide(n) * 8.5 + 17.0).sum();
    let mut from = 0;
    div()
        .w_full()
        .max_w(px(need))
        .flex()
        .border_b_1()
        .border_color(t.border)
        .when(r.head, |d| {
            d.bg(t.table_head)
                .text_color(t.table_head_foreground)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .children(r.cells.iter().enumerate().map(|(n, c)| {
            // Its own formulas only.
            let inside = |(k, l): &&(Range<usize>, Look)| l.math && k.start < c.end;
            let to = b.runs.iter().filter(inside).count().max(from);
            let formulas = x.formulas.get(from..to).unwrap_or_default().to_vec();
            from = to;
            let own = Parts { formulas, ..*x };
            let runs = b.runs.iter();
            let cell = Block {
                runs: runs
                    .filter(|(k, _)| k.start >= c.start && k.end <= c.end)
                    .cloned()
                    .collect(),
                text: b.text.clone(),
                ..Default::default()
            };
            div()
                .flex_basis(px(0.))
                .flex_grow(wide(n))
                .min_w_0()
                .px_2()
                .py_1()
                .child(flow(p, &cell, c, &own))
        }))
}

fn draw(p: &P<'_>, b: &Block, x: &Parts) -> Div {
    let t = p.cx.theme();
    // The gap to the next block belongs to this one; pieces of one code
    // block touch.
    let slot = div()
        .w_full()
        .pr_3()
        .pl(px(16.0 * b.depth as f32))
        .text_size(px(size_of(b)))
        .when(!b.goes_on && b.row.as_ref().is_none_or(|r| r.last), |d| {
            d.pb_1()
        });
    if let Some(r) = &b.row {
        return slot.child(row(p, b, r, x));
    }
    if b.rule {
        return slot.child(div().my_2().h(px(1.)).w_full().bg(t.border));
    }
    if b.formula {
        return slot.child(own_line(p, b, x));
    }
    slot.child(
        div()
            .w_full()
            .when(b.heading > 0, |d| {
                d.pt_1().font_weight(FontWeight::SEMIBOLD)
            })
            .when(b.code, |d| {
                d.px_2()
                    .when(!b.from_before, |d| d.pt_2().rounded_t(px(4.)))
                    .when(!b.goes_on, |d| d.pb_2().rounded_b(px(4.)))
                    .bg(t.secondary)
                    .font_family(t.mono_font_family.clone())
            })
            .child(flow(p, b, &(0..b.text.len()), x)),
    )
}
