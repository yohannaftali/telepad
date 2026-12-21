//! Telepad's colours as gpui-kit's theme.

use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::*;
use telepad_app::Severity;

use crate::ui::Act;

/// Colours a view asks for by meaning, for one theme.
#[derive(Clone, Copy)]
pub struct Palette {
    pub red: u32,
    pub amber: u32,
    pub green: u32,
    pub blue: u32,
    pub cyan: u32,
    pub purple: u32,
    pub grey: u32,
    /// Fill of a usage bar: high, warm, normal, information.
    pub bar: [u32; 4],
}

const DARK: Palette = Palette {
    red: 0xf05a5a,
    amber: 0xe8a326,
    green: 0x3fb96e,
    blue: 0x5aa2f0,
    cyan: 0x2cc0e8,
    purple: 0xb392ec,
    grey: 0xb4bcc8,
    bar: [0xa82a2a, 0x8a5000, 0x1b6b3c, 0x1c5a9c],
};

const LIGHT: Palette = Palette {
    red: 0xb91c1c,
    amber: 0x8a5200,
    green: 0x156b34,
    blue: 0x1d4ed8,
    cyan: 0x0e607a,
    purple: 0x6d28d9,
    grey: 0x4b5563,
    bar: [0xfecaca, 0xfcd34d, 0x86efac, 0x93c5fd],
};

pub fn pal(cx: &App) -> &'static Palette {
    if cx.theme().is_dark() { &DARK } else { &LIGHT }
}

impl Palette {
    pub fn usage_fill(&self, pct: f32) -> Hsla {
        let level = if pct >= 90.0 {
            0
        } else if pct >= 75.0 {
            1
        } else {
            2
        };
        rgb(self.bar[level]).into()
    }

    pub fn temp(&self, c: f32) -> Hsla {
        rgb(if c >= 85.0 {
            self.red
        } else if c >= 70.0 {
            self.amber
        } else {
            self.blue
        })
        .into()
    }

    pub fn severity(&self, s: Severity) -> Hsla {
        rgb(match s {
            Severity::Danger => self.red,
            Severity::Warn => self.amber,
            Severity::Info => self.blue,
        })
        .into()
    }
}

/// Dark or light, in Telepad's colours.
pub fn apply(dark: bool, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let h = |c: u32| -> Hsla { rgb(c).into() };
    Theme::update(cx, |t| {
        // The font inside the program: the same on every system.
        t.mono_font_family = "Hack".into();
        // The navy both themes share (#218): headers, the shown page.
        t.table_head = h(0x22355c);
        t.table_head_foreground = h(0xe2e8f4);
        t.sidebar_primary = h(0x1e3f8a);
        t.sidebar_primary_foreground = h(0xf1f5ff);
        t.primary = h(0x1e3f8a);
        t.primary_hover = h(0x1e4fb8);
        t.primary_active = h(0x16306a);
        t.primary_foreground = h(0xf1f5ff);
        t.button_primary = h(0x1e3f8a);
        t.button_primary_hover = h(0x1e4fb8);
        t.button_primary_active = h(0x16306a);
        t.button_primary_foreground = h(0xf1f5ff);
        t.ring = h(0x4f86e8);
        // Buttons by risk (#76).
        let [fill, hover, press, text] = Act::Danger.colors(dark).map(h);
        t.button_danger = fill;
        t.button_danger_hover = hover;
        t.button_danger_active = press;
        t.button_danger_foreground = text;
        let [fill, hover, press, text] = Act::Edit.colors(dark).map(h);
        t.button_warning = fill;
        t.button_warning_hover = hover;
        t.button_warning_active = press;
        t.button_warning_foreground = text;
        let [fill, hover, press, text] = Act::Add.colors(dark).map(h);
        t.button_success = fill;
        t.button_success_hover = hover;
        t.button_success_active = press;
        t.button_success_foreground = text;
        let [fill, hover, press, text] = Act::Caution.colors(dark).map(h);
        t.button_info = fill;
        t.button_info_hover = hover;
        t.button_info_active = press;
        t.button_info_foreground = text;
        if dark {
            t.background = h(0x1b1b1b);
            t.foreground = h(0xdde1e7);
            t.muted_foreground = h(0xaeb6c2);
            t.border = h(0x3c3c3c);
            t.sidebar = h(0x1b1b1b);
            t.sidebar_foreground = h(0xdde1e7);
            t.sidebar_border = h(0x3c3c3c);
            t.sidebar_accent = h(0x243a68);
            t.table = h(0x1b1b1b);
            t.table_even = h(0x212121);
            t.table_hover = h(0x26344f);
            t.table_active = h(0x1e3f8a);
            t.table_row_border = h(0x2a2a2a);
            t.status_bar = h(0x1b1b1b);
        } else {
            t.background = h(0xffffff);
            t.foreground = h(0x1e293b);
            t.muted_foreground = h(0x475569);
            t.border = h(0x9aa9bf);
            t.sidebar = h(0xd9e1ec);
            t.sidebar_foreground = h(0x15202f);
            t.sidebar_border = h(0xbfcadb);
            t.sidebar_accent = h(0xc3d1e4);
            t.table = h(0xffffff);
            t.table_even = h(0xeef2f8);
            t.table_hover = h(0xdce7f8);
            t.table_active = h(0xb9cdf0);
            t.table_row_border = h(0xdde4ee);
            t.status_bar = h(0xd9e1ec);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Act, DARK, LIGHT};

    fn lum(c: u32) -> f64 {
        let f = |v: u32| {
            let v = f64::from(v & 0xff) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c >> 16) + 0.7152 * f(c >> 8) + 0.0722 * f(c)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Coloured texts on the page and on every second table row, and the
    /// text of each button by risk.
    #[test]
    fn colours_are_readable() {
        for (p, dark, papers) in [
            (&DARK, true, [0x1b1b1b, 0x212121]),
            (&LIGHT, false, [0xffffff, 0xeef2f8]),
        ] {
            for c in [p.red, p.amber, p.green, p.blue, p.cyan, p.purple, p.grey] {
                for bg in papers {
                    let r = contrast(c, bg);
                    assert!(r >= 4.5, "{c:06x} on {bg:06x}: {r:.2}");
                }
            }
            for a in [Act::Danger, Act::Edit, Act::Add, Act::Caution] {
                let [rest, hover, press, text] = a.colors(dark);
                for bg in [rest, hover, press] {
                    let r = contrast(text, bg);
                    assert!(r >= 4.5, "{a:?} {text:06x} on {bg:06x}: {r:.2}");
                }
            }
        }
    }
}
