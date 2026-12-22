//! Things that turn: the sign of work going on, fans. They are painted once
//! and the window turns them in the scene it already has (#296): no view is
//! built again for a step, so a spinner costs no more than presenting the
//! frame. Fewer steps a second where no graphics card draws (virtual machines).

use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::component::{IconName, IconNamed};
use gpui_kit::*;

/// Steps a second.
fn steps() -> f32 {
    static STEPS: OnceLock<f32> = OnceLock::new();
    *STEPS.get_or_init(|| {
        if telepad_core::platform::draws_in_software() {
            8.0
        } else {
            30.0
        }
    })
}

/// `svg` turning once every `period`.
fn turning(svg: Svg, period: Duration) -> Svg {
    svg.with_timed_transformation(
        TimedTransformation::rotation(period, Transformation::default()).with_max_fps(steps()),
    )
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
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        turning(
            svg()
                .path(IconName::Loader.path())
                .flex_shrink_0()
                .size_3p5()
                .text_color(window.text_style().color),
            Duration::from_secs(1),
        )
    }
}

/// A fan; `turns` per second.
#[derive(IntoElement)]
pub struct Fan {
    pub turns: f32,
}

impl RenderOnce for Fan {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let period = Duration::from_secs_f32(1.0 / self.turns.max(0.05));
        turning(
            svg()
                .path("fan.svg")
                .size(px(18.))
                .text_color(rgb(0x2b8ad6)),
            period,
        )
    }
}
