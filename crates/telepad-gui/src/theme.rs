//! Telepad's colours as gpui-kit's theme.

use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::*;
use telepad_app::Severity;

use crate::ui::Act;

/// A colour of the theme. Only this file makes one, so a view can name a role
/// but not a value (#301).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink(u32);

const fn ink(rgb: u32) -> Ink {
    Ink(rgb << 8 | 0xff)
}

/// Lets what is below show through.
const fn veil(rgba: u32) -> Ink {
    Ink(rgba)
}

impl Ink {
    /// The same colour, half as strong.
    pub fn half(self) -> Self {
        Ink(self.0 & !0xff | 0x80)
    }
}

impl From<Ink> for Rgba {
    fn from(c: Ink) -> Self {
        rgba(c.0)
    }
}

impl From<Ink> for Hsla {
    fn from(c: Ink) -> Self {
        rgba(c.0).into()
    }
}

impl From<Ink> for Fill {
    fn from(c: Ink) -> Self {
        rgba(c.0).into()
    }
}

/// Colours a view asks for by meaning, for one theme.
#[derive(Clone, Copy)]
pub struct Palette {
    /// Down, failed, delete / revoke, errors.
    pub danger: Ink,
    /// Flags, pending updates, actions that need care.
    pub warning: Ink,
    /// Up, running, done.
    pub success: Ink,
    /// Good to know: reading, newer, pending changes.
    pub info: Ink,
    pub link: Ink,
    /// The part that is switched on or has the keys.
    pub accent: Ink,
    /// Portainer and what it manages.
    pub special: Ink,
    /// Compose, checks that need access.
    pub highlight: Ink,
    /// Stopped, unknown, the same on both sides.
    pub muted: Ink,

    /// Fills of a usage bar, and of a progress bar.
    pub usage_low: Ink,
    pub usage_high: Ink,
    pub usage_critical: Ink,
    pub progress: Ink,

    /// Title of the window in front or of a dialog, and of the others.
    pub title: Ink,
    pub title_text: Ink,
    pub title_idle: Ink,
    /// A tab that is not shown.
    pub tab: Ink,
    pub tab_text: Ink,
    /// The row of filter boxes of a table.
    pub filter_row: Ink,
    /// Over the window behind a dialog.
    pub scrim: Ink,
    /// The turning fan.
    pub fan: Ink,

    /// Lines of a comparison: background and sign.
    pub added_line: Ink,
    pub added_sign: Ink,
    pub removed_line: Ink,
    pub removed_sign: Ink,
}

const DARK: Palette = Palette {
    danger: ink(0xf05a5a),
    warning: ink(0xe8a326),
    success: ink(0x3fb96e),
    info: ink(0x5aa2f0),
    link: ink(0x5aa2f0),
    accent: ink(0x5aa2f0),
    special: ink(0x2cc0e8),
    highlight: ink(0xb392ec),
    muted: ink(0xb4bcc8),
    usage_low: ink(0x1b6b3c),
    usage_high: ink(0x8a5000),
    usage_critical: ink(0xa82a2a),
    progress: ink(0x1c5a9c),
    title: ink(0x223d75),
    title_text: ink(0xffffff),
    title_idle: ink(0x242831),
    tab: ink(0x1a2a4c),
    tab_text: ink(0xdbe6fb),
    filter_row: ink(0x162440),
    scrim: veil(0x00000060),
    fan: ink(0x2b8ad6),
    added_line: veil(0x2ea04337),
    added_sign: ink(0x57c86e),
    removed_line: veil(0xf8514937),
    removed_sign: ink(0xff7b72),
};

const LIGHT: Palette = Palette {
    danger: ink(0xb91c1c),
    warning: ink(0x8a5200),
    success: ink(0x156b34),
    info: ink(0x1d4ed8),
    link: ink(0x1d4ed8),
    accent: ink(0x1d4ed8),
    special: ink(0x0e607a),
    highlight: ink(0x6d28d9),
    muted: ink(0x4b5563),
    usage_low: ink(0x86efac),
    usage_high: ink(0xfcd34d),
    usage_critical: ink(0xfecaca),
    progress: ink(0x93c5fd),
    title: ink(0x223d75),
    title_text: ink(0xffffff),
    title_idle: ink(0xe3e9f1),
    tab: ink(0xd6e4fb),
    tab_text: ink(0x1a3366),
    filter_row: ink(0xc6d6f2),
    scrim: veil(0x00000060),
    fan: ink(0x2b8ad6),
    added_line: veil(0x2ea0433c),
    added_sign: ink(0x1a7f37),
    removed_line: veil(0xf8514937),
    removed_sign: ink(0xcf222e),
};

/// Under the mouse, on any background of either theme.
pub const HOVER: Ink = veil(0x80a0d050);
/// Between table headers, which are navy in both themes.
pub const HEAD_LINE: Ink = veil(0xffffff30);

/// Colours of the logos of systems.
pub mod brand {
    use super::{Ink, ink};

    pub const WINDOWS: Ink = ink(0x0078d4);
    pub const PROXMOX: Ink = ink(0xe57000);
    pub const FREEBSD: Ink = ink(0xab2b28);
    pub const SYNOLOGY: Ink = ink(0xb5b5b6);
    pub const QNAP: Ink = ink(0x3f7bd8);
    pub const RASPBERRY_PI: Ink = ink(0xa22846);
    pub const UBUNTU: Ink = ink(0xe95420);
    pub const DEBIAN: Ink = ink(0xd70a53);
    pub const CENTOS: Ink = ink(0x9ccd2a);
    pub const ROCKY: Ink = ink(0x10b981);
    pub const RED_HAT: Ink = ink(0xee0000);
    pub const ALPINE: Ink = ink(0x0d597f);
    pub const ARCH: Ink = ink(0x1793d1);
    pub const SUSE: Ink = ink(0x73ba25);
    pub const LINUX: Ink = ink(0xfcc624);
}

pub fn pal(cx: &App) -> &'static Palette {
    palette(cx.theme().is_dark())
}

/// For a part with a light or dark of its own (the editor's schemes).
pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

impl Palette {
    pub fn usage_fill(&self, pct: f32) -> Hsla {
        if pct >= 90.0 {
            self.usage_critical
        } else if pct >= 75.0 {
            self.usage_high
        } else {
            self.usage_low
        }
        .into()
    }

    pub fn temp(&self, c: f32) -> Hsla {
        if c >= 85.0 {
            self.danger
        } else if c >= 70.0 {
            self.warning
        } else {
            self.info
        }
        .into()
    }

    pub fn severity(&self, s: Severity) -> Hsla {
        match s {
            Severity::Danger => self.danger,
            Severity::Warn => self.warning,
            Severity::Info => self.info,
        }
        .into()
    }
}

impl Act {
    /// Rest, hover, pressed, text.
    fn colors(self, dark: bool) -> [u32; 4] {
        match (self, dark) {
            (Act::Danger, true) => [0x8f1d1d, 0xa82424, 0x731616, 0xffe4e4],
            (Act::Danger, false) => [0xdc2626, 0xc81e1e, 0xb21a1a, 0xffffff],
            (Act::Edit, true) => [0xca8a04, 0xdb9a10, 0xa87203, 0x1a1000],
            (Act::Edit, false) => [0xfacc15, 0xf0bf0a, 0xd9ab06, 0x422006],
            (Act::Add, true) => [0x166534, 0x1b7a3f, 0x11522a, 0xe6ffee],
            (Act::Caution, true) => [0xb45309, 0xbd5410, 0x92400e, 0xffffff],
            (Act::Caution, false) => [0xc2410c, 0xb23c0b, 0x9a3412, 0xffffff],
            (Act::Add, false) => [0x15803d, 0x13703a, 0x0f5e30, 0xffffff],
        }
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
            for c in [
                p.danger,
                p.warning,
                p.success,
                p.info,
                p.link,
                p.accent,
                p.special,
                p.highlight,
                p.muted,
            ] {
                let c = c.0 >> 8;
                for bg in papers {
                    let r = contrast(c, bg);
                    assert!(r >= 4.5, "{c:06x} on {bg:06x}: {r:.2}");
                }
            }
            for sign in [p.added_sign, p.removed_sign] {
                let r = contrast(sign.0 >> 8, papers[0]);
                assert!(r >= 4.5, "{sign:?}: {r:.2}");
            }
            for (text, bg) in [(p.title_text, p.title), (p.tab_text, p.tab)] {
                let r = contrast(text.0 >> 8, bg.0 >> 8);
                assert!(r >= 4.5, "{text:?} on {bg:?}: {r:.2}");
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
