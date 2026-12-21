//! Editor colour schemes (#183): background, text, line numbers, current
//! line, selection and the syntax colours of every [`Tok`].
//!
//! The colours follow the published palettes of the VS Code themes of the
//! same names (MIT-licensed, github.com/microsoft/vscode `extensions/theme-*`)
//! and of Solarized (Ethan Schoonover, MIT). A few are darkened or lightened
//! where the original falls below the contrast the test asks for (noted).

use gpui_kit::base::input::{HighlightStyleResolver, InputEditorStyle};
use gpui_kit::{HighlightStyle, Hsla, rgb, rgba};
use telepad_core::files::syntax::Tok;

#[derive(Debug, Clone, Copy)]
pub struct Scheme {
    /// Saved in `settings` (`ui_editor_scheme`).
    pub key: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub bg: u32,
    pub text: u32,
    pub line_no: u32,
    pub line_no_current: u32,
    pub current_line: u32,
    pub selection: u32,
    pub comment: u32,
    pub string: u32,
    pub number: u32,
    pub keyword: u32,
    pub key_name: u32,
    pub heading: u32,
    pub variable: u32,
}

impl Scheme {
    pub fn colour(&self, t: Tok) -> u32 {
        match t {
            Tok::Plain => self.text,
            Tok::Comment => self.comment,
            Tok::Str => self.string,
            Tok::Num => self.number,
            Tok::Keyword => self.keyword,
            Tok::Key => self.key_name,
            Tok::Heading => self.heading,
            Tok::Var => self.variable,
        }
    }

    /// The scheme as the text area wants it.
    pub fn style(&'static self) -> InputEditorStyle {
        let h = |c: u32| -> Hsla { rgb(c).into() };
        InputEditorStyle {
            foreground: h(self.text),
            muted_foreground: h(self.line_no),
            background: h(self.bg),
            border: h(self.line_no),
            selection: h(self.selection),
            caret: h(self.text),
            highlight_styles: std::sync::Arc::new(Tokens(self)),
            editor_active_line: Some(rgba(self.current_line).into()),
            editor_gutter_background: Some(h(self.bg)),
            ..Default::default()
        }
    }
}

/// A token's name in the highlighter, and back.
pub fn tok_name(t: Tok) -> &'static str {
    match t {
        Tok::Plain => "plain",
        Tok::Comment => "comment",
        Tok::Str => "string",
        Tok::Num => "number",
        Tok::Keyword => "keyword",
        Tok::Key => "key",
        Tok::Heading => "heading",
        Tok::Var => "variable",
    }
}

const TOKS: [Tok; 7] = [
    Tok::Comment,
    Tok::Str,
    Tok::Num,
    Tok::Keyword,
    Tok::Key,
    Tok::Heading,
    Tok::Var,
];

struct Tokens(&'static Scheme);

impl HighlightStyleResolver for Tokens {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let t = TOKS.into_iter().find(|t| tok_name(*t) == name)?;
        Some(HighlightStyle {
            color: Some(rgb(self.0.colour(t)).into()),
            ..Default::default()
        })
    }
}

/// `v` with an alpha of `alpha` / 255 (`0xRRGGBBAA`).
const fn a(v: u32, alpha: u8) -> u32 {
    (v << 8) | alpha as u32
}

/// Dark+ token colours (Dark and Dark Modern).
#[allow(clippy::too_many_arguments)]
const fn scheme(
    key: &'static str,
    name: &'static str,
    dark: bool,
    bg: u32,
    text: u32,
    lines: (u32, u32),
    current_line: u32,
    selection: u32,
    tokens: [u32; 7],
) -> Scheme {
    Scheme {
        key,
        name,
        dark,
        bg,
        text,
        line_no: lines.0,
        line_no_current: lines.1,
        current_line,
        selection,
        comment: tokens[0],
        string: tokens[1],
        number: tokens[2],
        keyword: tokens[3],
        key_name: tokens[4],
        heading: tokens[5],
        variable: tokens[6],
    }
}

const DARK_PLUS: [u32; 7] = [
    0x6A9955, 0xCE9178, 0xB5CEA8, 0x569CD6, 0x9CDCFE, 0x4EC9B0, 0x4FC1FF,
];
const LIGHT_PLUS: [u32; 7] = [
    0x008000, 0xA31515, 0x098658, 0x0000FF, 0x0451A5, 0x800000, 0x001080,
];

pub const SCHEMES: [Scheme; 11] = [
    scheme(
        "dark-modern",
        "Dark Modern",
        true,
        0x1F1F1F,
        0xCCCCCC,
        (0x8B949E, 0xCCCCCC),
        a(0xFFFFFF, 12),
        0x264F78,
        DARK_PLUS,
    ),
    // Line numbers 0x858585 → 0x8E8E8E for 4.5 : 1.
    scheme(
        "dark",
        "Dark (Visual Studio)",
        true,
        0x1E1E1E,
        0xD4D4D4,
        (0x8E8E8E, 0xC6C6C6),
        a(0xFFFFFF, 12),
        0x264F78,
        DARK_PLUS,
    ),
    scheme(
        "light-modern",
        "Light Modern",
        false,
        0xFFFFFF,
        0x3B3B3B,
        (0x6E7681, 0x171184),
        a(0x000000, 14),
        0xADD6FF,
        LIGHT_PLUS,
    ),
    // Line numbers 0x237893 kept (4.9 : 1).
    scheme(
        "light",
        "Light (Visual Studio)",
        false,
        0xFFFFFF,
        0x000000,
        (0x237893, 0x0B216F),
        a(0x000000, 14),
        0xADD6FF,
        LIGHT_PLUS,
    ),
    // Comments 0x75715E → 0x8F8A72 and line numbers for 4.5 : 1.
    scheme(
        "monokai",
        "Monokai",
        true,
        0x272822,
        0xF8F8F2,
        (0x95958F, 0xC2C2BF),
        a(0xFFFFFF, 14),
        0x49483E,
        [
            0x8F8A72, 0xE6DB74, 0xAE81FF, 0xF92672, 0xA6E22E, 0x66D9EF, 0xFD971F,
        ],
    ),
    // base0 text; comments / line numbers base01 → lightened for 3 : 1 / 4.5 : 1.
    scheme(
        "solarized-dark",
        "Solarized Dark",
        true,
        0x002B36,
        0x93A1A1,
        (0x839496, 0xEEE8D5),
        a(0xFFFFFF, 12),
        0x274642,
        [
            0x6C8A93, 0x2AA198, 0xE0559F, 0x859900, 0x4A9FE0, 0xE06A2B, 0xB58900,
        ],
    ),
    // Text base01 (base00 is 4.1 : 1); colours darkened for 3 : 1.
    scheme(
        "solarized-light",
        "Solarized Light",
        false,
        0xFDF6E3,
        0x586E75,
        (0x5F7278, 0x073642),
        a(0x000000, 12),
        0xD5DEDF,
        [
            0x7A8A8C, 0x1F7A73, 0xC0306F, 0x6A7A00, 0x1F6FB0, 0xB3410D, 0x8A6900,
        ],
    ),
    scheme(
        "red",
        "Red",
        true,
        0x390000,
        0xF8F8F8,
        (0xD9A0A0, 0xFFFFFF),
        a(0xFFFFFF, 16),
        0x750000,
        [
            0xE7C0C0, 0xFFC8A0, 0xFFB3B3, 0xF12727, 0xFB9A4B, 0xFFD479, 0xFF6464,
        ],
    ),
    // Comments 0x7285B7 kept (4.3 : 1 is above 3 : 1).
    scheme(
        "tomorrow-night-blue",
        "Tomorrow Night Blue",
        true,
        0x002451,
        0xFFFFFF,
        (0x8FA0C8, 0xFFFFFF),
        a(0xFFFFFF, 14),
        0x003F8E,
        [
            0x7285B7, 0xD1F1A9, 0xFFC58F, 0xEBBBFF, 0xFF9DA4, 0xFFEEAD, 0x99FFFF,
        ],
    ),
    // Comments 0xAAAAAA → 0x8C8C8C and keyword / key darkened for 3 : 1.
    scheme(
        "quiet-light",
        "Quiet Light",
        false,
        0xF5F5F5,
        0x333333,
        (0x6D705B, 0x0B216F),
        a(0x000000, 12),
        0xC9D0D9,
        [
            0x8C8C8C, 0x448C27, 0xAB6526, 0x3F70B0, 0x7A3E9D, 0x9C5D27, 0x7A3E9D,
        ],
    ),
    scheme(
        "high-contrast",
        "High Contrast",
        true,
        0x000000,
        0xFFFFFF,
        (0xD0D0D0, 0xFFFFFF),
        a(0xFFFFFF, 30),
        0x264F78,
        [
            0x7CA668, 0xCE9178, 0xB5CEA8, 0x569CD6, 0x9CDCFE, 0x4EC9B0, 0x9CDCFE,
        ],
    ),
];

/// The scheme to draw with: the chosen one; an empty or unknown key follows
/// the app theme (Dark Modern / Light Modern).
pub fn current(key: &str, app_dark: bool) -> &'static Scheme {
    SCHEMES
        .iter()
        .find(|s| s.key == key)
        .unwrap_or(&SCHEMES[if app_dark { 0 } else { 2 }])
}

pub fn name_of(key: &str) -> &'static str {
    SCHEMES
        .iter()
        .find(|s| s.key == key)
        .map_or("Follow app theme", |s| s.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: u32) -> f64 {
        let f = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f((c >> 16) as u8) + 0.7152 * f((c >> 8) as u8) + 0.0722 * f(c as u8)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn every_scheme_is_readable_and_complete() {
        let mut keys = std::collections::HashSet::new();
        for s in &SCHEMES {
            assert!(keys.insert(s.key), "{} twice", s.key);
            assert!(!s.key.is_empty() && !s.name.is_empty());
            let r = contrast(s.text, s.bg);
            assert!(r >= 4.5, "{}: text {r:.2}", s.name);
            let r = contrast(s.line_no, s.bg);
            assert!(r >= 4.5, "{}: line numbers {r:.2}", s.name);
            for t in TOKS {
                let r = contrast(s.colour(t), s.bg);
                assert!(r >= 3.0, "{}: {t:?} {r:.2}", s.name);
            }
            // Dark schemes are dark, light ones light (the diff colours follow).
            assert_eq!(lum(s.bg) < 0.2, s.dark, "{}", s.name);
            assert!(contrast(s.selection, s.bg) > 1.2, "{}: selection", s.name);
        }
        for want in [
            "dark-modern",
            "dark",
            "light-modern",
            "light",
            "monokai",
            "solarized-dark",
            "solarized-light",
            "red",
        ] {
            assert!(keys.contains(want), "{want} missing");
        }
    }

    #[test]
    fn follows_the_app_theme_unless_chosen() {
        assert_eq!(current("", true).key, "dark-modern");
        assert_eq!(current("", false).key, "light-modern");
        assert_eq!(current("monokai", false).key, "monokai");
        assert_eq!(current("gone", true).key, "dark-modern");
        assert_eq!(name_of(""), "Follow app theme");
        assert_eq!(name_of("red"), "Red");
    }
}
