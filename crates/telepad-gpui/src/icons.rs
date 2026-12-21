//! Glyphs of the Phosphor icon font (`assets/fonts` of `telepad-gui`).

use gpui_kit::*;

pub const APP_WINDOW: &str = "\u{e5da}";
pub const ARROW_LEFT: &str = "\u{e058}";
pub const ARROW_LINE_DOWN: &str = "\u{e05c}";
pub const ARROW_LINE_UP: &str = "\u{e066}";
pub const BROWSERS: &str = "\u{e0f6}";
pub const ARROW_RIGHT: &str = "\u{e06c}";
pub const CARET_DOWN: &str = "\u{e136}";
pub const CARET_UP: &str = "\u{e13c}";
pub const CHECK: &str = "\u{e182}";
pub const CIRCLES_THREE: &str = "\u{e192}";
pub const CLOCK: &str = "\u{e19a}";
pub const CODE: &str = "\u{e1bc}";
pub const CONTAINER: &str = "\u{e1da}";
pub const CORNERS_IN: &str = "\u{e1ce}";
pub const CORNERS_OUT: &str = "\u{e1d0}";
pub const DATABASE: &str = "\u{e1de}";
pub const DESKTOP: &str = "\u{e560}";
pub const DOT: &str = "\u{e18a}";
pub const FOLDER: &str = "\u{e24a}";
pub const FOLDERS: &str = "\u{e260}";
pub const FOLDER_OPEN: &str = "\u{e256}";
pub const GEAR: &str = "\u{e270}";
pub const GRID_FOUR: &str = "\u{e296}";
pub const IMPORT: &str = "\u{e20c}";
pub const INFO: &str = "\u{e2ce}";
pub const KEY: &str = "\u{e2d6}";
pub const LAYOUT: &str = "\u{e6d6}";
pub const LOCK: &str = "\u{e2fa}";
pub const MENU: &str = "\u{e2f0}";
pub const MINUS: &str = "\u{e32a}";
pub const MONITOR: &str = "\u{e32e}";
pub const NETWORK: &str = "\u{edde}";
pub const OVERVIEW: &str = "\u{e464}";
pub const PAUSE: &str = "\u{e39e}";
pub const PLAY: &str = "\u{e3d0}";
pub const PLUS: &str = "\u{e3d4}";
pub const REFRESH: &str = "\u{e094}";
pub const ROWS: &str = "\u{e5a2}";
pub const SAVE: &str = "\u{e248}";
pub const SHIELD: &str = "\u{e40c}";
pub const SHIELD_WARNING: &str = "\u{e412}";
pub const SIDEBAR: &str = "\u{ec24}";
pub const STACK: &str = "\u{e466}";
pub const SYNC: &str = "\u{e0a0}";
pub const TERMINAL: &str = "\u{eae8}";
pub const TRASH: &str = "\u{e4a6}";
pub const WARNING: &str = "\u{e4e0}";
pub const X: &str = "\u{e4f6}";
pub const X_CIRCLE: &str = "\u{e4f8}";
pub const FUNNEL: &str = "\u{e266}";
pub const ERASER: &str = "\u{e21e}";
pub const FILE_CSV: &str = "\u{eb1c}";
pub const FILE_XLS: &str = "\u{eb22}";
pub const FILE_PDF: &str = "\u{e702}";
pub const BRACES: &str = "\u{e860}";
pub const INFINITY: &str = "\u{e634}";
pub const LIST_NUMBERS: &str = "\u{e2f6}";
pub const CARET_LEFT: &str = "\u{e138}";
pub const CARET_RIGHT: &str = "\u{e13a}";
pub const EDIT: &str = "\u{e3b4}";
pub const CLONE: &str = "\u{e1ca}";
pub const GRIP: &str = "\u{eae2}";
pub const GAUGE: &str = "\u{e628}";
pub const COLUMNS: &str = LAYOUT;
pub const WINDOWS: &str = "\u{e692}";
pub const COPY: &str = "\u{e198}";
pub const DISKS: &str = "\u{e2a0}";
pub const EXPORT: &str = "\u{e4c0}";
pub const EYE: &str = "\u{e220}";
pub const FAN: &str = "\u{e9f2}";
pub const LOCK_OPEN: &str = "\u{e306}";
pub const PLUGS: &str = "\u{eb5a}";
pub const SEARCH: &str = "\u{e30c}";
pub const SLIDERS: &str = "\u{e434}";
pub const STOP: &str = "\u{e46c}";
pub const THERMOMETER: &str = "\u{e5c6}";
pub const UNDO: &str = "\u{e038}";
pub const CHECK_CIRCLE: &str = "\u{e184}";
pub const EQUALS: &str = "\u{e21c}";
pub const NOT_EQUALS: &str = "\u{eda6}";
pub const PALETTE: &str = "\u{e6c8}";
pub const FILE: &str = "\u{e230}";
pub const FILE_ARCHIVE: &str = "\u{eb2a}";
pub const FILE_AUDIO: &str = "\u{ea20}";
pub const FILE_CODE: &str = "\u{e914}";
pub const FILE_DASHED: &str = "\u{e704}";
pub const FILE_IMAGE: &str = "\u{ea24}";
pub const FILE_TEXT: &str = "\u{e23a}";
pub const FILE_VIDEO: &str = "\u{ea22}";
pub const LINK: &str = "\u{e2e2}";
pub const SCROLL: &str = "\u{eb7a}";
pub const STAR: &str = "\u{e46a}";
pub const ROW_PLUS: &str = "\u{e59e}";
pub const TABLE: &str = "\u{e476}";
/// Page icons that are other glyphs.
pub const PORTAINER: &str = BROWSERS;
pub const CERTIFICATE: &str = LOCK;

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
