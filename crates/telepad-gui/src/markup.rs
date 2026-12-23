//! Draws a formatted text (#327): the blocks of
//! `telepad_core::files::markup`, only those on screen. Used by the preview
//! of the file windows and by the editor.

use std::sync::Arc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_core::files::markup::{Block, Look, Row, unchanged};

use crate::core::Core;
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
    let items = gpui_kit::list(list.clone(), move |n, _, cx| match blocks.get(n) {
        Some(b) => draw(&P::new(&core, cx), b).into_any_element(),
        None => div().into_any_element(),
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

/// A table row: the columns share the width by their longest texts, at most
/// what these need.
fn row(p: &P<'_>, b: &Block, r: &Row) -> Div {
    let t = p.cx.theme();
    let wide = |n: usize| r.widths.get(n).map_or(4, |w| (*w).clamp(4, 60)) as f32;
    let need: f32 = (0..r.cells.len()).map(|n| wide(n) * 8.5 + 17.0).sum();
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
            let runs: Vec<_> = b
                .runs
                .iter()
                .filter(|(k, l)| k.start >= c.start && k.end <= c.end && *l != Look::default())
                .map(|(k, l)| (k.start - c.start..k.end - c.start, style(p, l)))
                .collect();
            div()
                .flex_basis(px(0.))
                .flex_grow(wide(n))
                .min_w_0()
                .px_2()
                .py_1()
                .child(StyledText::new(b.text[c.clone()].to_string()).with_highlights(runs))
        }))
}

fn draw(p: &P<'_>, b: &Block) -> Div {
    let t = p.cx.theme();
    // The gap to the next block belongs to this one; pieces of one code
    // block touch.
    let slot = div()
        .w_full()
        .pr_3()
        .pl(px(16.0 * b.depth as f32))
        .when(!b.goes_on && b.row.as_ref().is_none_or(|r| r.last), |d| {
            d.pb_1()
        });
    if let Some(r) = &b.row {
        return slot.text_size(px(14.)).child(row(p, b, r));
    }
    if b.rule {
        return slot.child(div().my_2().h(px(1.)).w_full().bg(t.border));
    }
    let runs: Vec<_> = b
        .runs
        .iter()
        .filter(|(r, l)| !r.is_empty() && *l != Look::default())
        .map(|(r, l)| (r.clone(), style(p, l)))
        .collect();
    let size = match b.heading {
        1 => 22.0,
        2 => 19.0,
        3 => 17.0,
        4..=6 => 15.0,
        _ => 14.0,
    };
    slot.child(
        div()
            .w_full()
            .text_size(px(size))
            .when(b.heading > 0, |d| {
                d.pt_1().font_weight(FontWeight::SEMIBOLD)
            })
            .when(b.code, |d| {
                d.px_2()
                    .when(!b.from_before, |d| d.pt_2().rounded_t(px(4.)))
                    .when(!b.goes_on, |d| d.pb_2().rounded_b(px(4.)))
                    .bg(t.secondary)
                    .font_family(t.mono_font_family.clone())
                    .text_size(px(12.5))
            })
            .child(StyledText::new(b.text.clone()).with_highlights(runs)),
    )
}
