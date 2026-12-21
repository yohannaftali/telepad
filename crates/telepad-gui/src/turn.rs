//! Things that turn: the sign of work going on, fans. They move in steps on a
//! timer. gpui-kit's own animation draws the whole window at every refresh of
//! the screen, which takes more than a processor core where no graphics card
//! draws (virtual machines).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::*;

/// Time between two steps.
fn step() -> Duration {
    static STEP: OnceLock<Duration> = OnceLock::new();
    *STEP.get_or_init(|| {
        Duration::from_millis(if telepad_core::platform::draws_in_software() {
            125
        } else {
            33
        })
    })
}

/// The part of a turn done now; asks for the next step.
fn turned(once: Duration, window: &Window, cx: &mut App) -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    /// A step is on its way: one timer for everything that turns.
    static WAITING: AtomicBool = AtomicBool::new(false);
    if !WAITING.swap(true, Ordering::Relaxed) {
        let view = window.current_view();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(step()).await;
            WAITING.store(false, Ordering::Relaxed);
            cx.update(|cx| cx.notify(view));
        })
        .detach();
    }
    let at = START.get_or_init(Instant::now).elapsed().as_secs_f32();
    (at / once.as_secs_f32()).fract()
}

/// Work is going on.
#[derive(IntoElement)]
pub struct Spinner;

impl Spinner {
    pub fn new() -> Self {
        Self
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let at = turned(Duration::from_millis(1000), window, cx);
        Icon::new(IconName::Loader)
            .small()
            .transform(Transformation::rotate(percentage(at)))
    }
}

/// A fan; `turns` per second.
#[derive(IntoElement)]
pub struct Fan {
    pub turns: f32,
}

impl RenderOnce for Fan {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let at = turned(Duration::from_secs_f32(1.0 / self.turns), window, cx);
        svg()
            .path("fan.svg")
            .size(px(18.))
            .text_color(rgb(0x2b8ad6))
            .with_transformation(Transformation::rotate(percentage(at)))
    }
}
