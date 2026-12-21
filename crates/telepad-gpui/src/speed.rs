//! `--speed`: a table of 100 000 rows, scrolled for five seconds, with the
//! time between frames (#275).

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::*;

use crate::core::Core;
use crate::table::{Col, Controlled, Kind, Table};
use crate::ui::P;

const ROWS: usize = 100_000;

pub struct Speed {
    core: Entity<Core>,
    rows: Rc<Vec<usize>>,
    at: usize,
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
            core: cx.new(|_| Core::empty()),
            rows: Rc::new((0..ROWS).collect()),
            at: 0,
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
        self.at = self.gaps.len() * 37 % ROWS;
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
        let core = self.core.clone();
        let table = Table::controlled(
            &P::new(&core, cx),
            "speed",
            "Speed",
            (0..8)
                .map(|c| Col::new(format!("Column {c}")).width(150.))
                .collect(),
            Controlled {
                sort: None,
                on_sort: Rc::new(|_, _| {}),
                filters: Some(vec![String::new(); 8]),
                set_filter: Rc::new(|_, _, _| {}),
                rows: self.rows.clone(),
                all: None,
                text: Rc::new(|r, c, _| format!("row {r} · {c}")),
            },
        )
        .kind(Kind::Fill)
        .scroll_to(self.started.is_some().then_some(self.at));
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
            .child(div().flex_1().min_h_0().child(table))
    }
}
