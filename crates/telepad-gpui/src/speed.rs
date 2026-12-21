//! `--speed`: a table of 100 000 rows, scrolled for five seconds, with the
//! time between frames (#275).

use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::*;

const ROWS: usize = 100_000;

struct Rows;

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        8
    }

    fn rows_count(&self, _: &App) -> usize {
        ROWS
    }

    fn column(&self, i: usize, _: &App) -> Column {
        Column::new(format!("c{i}"), format!("Column {i}")).width(px(150.))
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().truncate().child(format!("row {row} · {col}"))
    }
}

pub struct Speed {
    table: Entity<TableState<Rows>>,
    started: Option<Instant>,
    last: Option<Instant>,
    gaps: Vec<Duration>,
    result: SharedString,
}

/// Frames a second, and the median and slowest time between two frames.
pub fn summary(gaps: &[Duration]) -> String {
    let mut g = gaps.to_vec();
    g.sort();
    let (Some(median), Some(slow)) = (g.get(g.len() / 2), g.get(g.len() * 99 / 100)) else {
        return "No frames".into();
    };
    let total: Duration = g.iter().sum();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    format!(
        "{} frames in {:.1} s ({:.0} a second), between frames: median {:.1} ms, slowest 1 % {:.1} ms",
        g.len(),
        total.as_secs_f64(),
        g.len() as f64 / total.as_secs_f64().max(0.001),
        ms(median),
        ms(slow)
    )
}

impl Speed {
    pub fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        // Starts by itself (CI); the button repeats it.
        cx.on_next_frame(w, |s, w, cx| s.step(w, cx));
        Self {
            table: cx.new(|cx| TableState::new(Rows, w, cx)),
            started: None,
            last: None,
            gaps: Vec::new(),
            result: "".into(),
        }
    }

    fn step(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let t = *self.started.get_or_insert(now);
        if let Some(l) = self.last.replace(now) {
            self.gaps.push(now - l);
        }
        let row = self.gaps.len() * 37 % ROWS;
        self.table.update(cx, |t, cx| t.scroll_to_row(row, cx));
        if now - t < Duration::from_secs(5) {
            cx.on_next_frame(w, |s, w, cx| s.step(w, cx));
        } else {
            self.result = summary(&self.gaps).into();
            println!("{}", self.result);
            self.gaps.clear();
            self.started = None;
            self.last = None;
        }
        cx.notify();
    }
}

impl Render for Speed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("scroll")
                            .primary()
                            .label("Scroll 100 000 rows for 5 s")
                            .disabled(self.started.is_some())
                            .on_click(cx.listener(|s, _, w, cx| s.step(w, cx))),
                    )
                    .child(self.result.clone()),
            )
            .child(div().flex_1().min_h_0().child(DataTable::new(&self.table)))
    }
}
