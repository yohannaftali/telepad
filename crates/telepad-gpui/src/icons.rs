//! Glyphs of the Phosphor icon font (`assets/fonts` of `telepad-gui`).

use gpui_kit::*;

pub const TERMINAL: &str = "\u{eae8}";
pub const MONITOR: &str = "\u{e32e}";
pub const TRASH: &str = "\u{e4a6}";
pub const REFRESH: &str = "\u{e094}";
pub const IMPORT: &str = "\u{e20c}";
pub const KEY: &str = "\u{e2d6}";
pub const CONTAINER: &str = "\u{e1da}";
pub const STACK: &str = "\u{e466}";
pub const WARNING: &str = "\u{e4e0}";
pub const NETWORK: &str = "\u{edde}";
pub const OVERVIEW: &str = "\u{e464}";
pub const DATABASE: &str = "\u{e1de}";
pub const CARET_DOWN: &str = "\u{e136}";
pub const CARET_UP: &str = "\u{e13c}";
pub const DOT: &str = "\u{e18a}";
pub const SYNC: &str = "\u{e0a0}";
pub const DESKTOP: &str = "\u{e560}";
pub const PLAY: &str = "\u{e3d0}";
pub const PAUSE: &str = "\u{e39e}";
pub const LOCK: &str = "\u{e2fa}";
pub const SIDEBAR: &str = "\u{ec24}";
pub const GEAR: &str = "\u{e270}";
pub const SHIELD: &str = "\u{e40c}";
pub const SHIELD_WARNING: &str = "\u{e412}";
pub const FOLDERS: &str = "\u{e260}";
pub const CIRCLES_THREE: &str = "\u{e192}";

/// One icon in the current text colour.
pub fn icon(glyph: &'static str) -> Div {
    div().flex_none().font_family("Phosphor").child(glyph)
}

/// An icon before a text.
pub fn label(glyph: &'static str, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(icon(glyph))
        .child(text.into())
}
