//! Formulas in TeX as pictures (#328): `latex-rust` lays them out with the
//! font built into it, `resvg` draws the result. Nothing is run, opened or
//! loaded; the library knows no `\input` and refuses deep nesting.

use std::borrow::Cow;
use std::sync::OnceLock;

use latex_rust::{Color, Dim, MathFont, SvgOptions};
use latex_rust::{MathStyle, layout_with_em_size_pt, parse, render_svg_with_metrics};
use telepad_domain::files::markup::FORMULA_MAX;

use super::preview::{svg_pixels, svg_tree};
use crate::caught;

/// Larger pictures are refused (`\rule{9999em}{9999em}`).
const MAX_SIDE: f32 = 8_000.0;
const MAX_PIXELS: f32 = 3_000_000.0;

/// How a formula is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ink {
    pub rgb: [u8; 3],
    /// Size of its text in pixels of the screen.
    pub em: u16,
    /// On a line of its own: large sums, limits above and below.
    pub display: bool,
}

/// A formula in pixels of the screen, on a clear background.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// From the bottom of the picture up to the line the text stands on.
    pub below: f32,
}

fn font() -> Result<&'static MathFont, String> {
    static FONT: OnceLock<Result<MathFont, String>> = OnceLock::new();
    FONT.get_or_init(|| MathFont::stix_two_math().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(Clone::clone)
}

/// Draws a formula, or says why it cannot be drawn. Call it from a worker.
pub fn draw(tex: &str, ink: Ink) -> Result<Drawn, String> {
    caught(|| drawn(tex, ink))
}

/// Environments the library does not know, as ones it draws alike. Those that
/// number their lines too: it would start at (1) in each formula.
fn known(tex: &str) -> Cow<'_, str> {
    const SAME: &[(&str, &str)] = &[
        ("align", "aligned"),
        ("alignat", "aligned"),
        ("flalign", "aligned"),
        ("eqnarray", "aligned"),
        ("gather", "gathered"),
        ("multline", "gathered"),
        ("equation", "gathered"),
        ("smallmatrix", "matrix"),
        ("dcases", "cases"),
    ];
    if !tex.contains("\\begin{") {
        return tex.into();
    }
    let mut out = String::with_capacity(tex.len());
    let mut rest = tex;
    while let Some(at) = rest.find(['\\']) {
        let (before, cmd) = rest.split_at(at);
        out.push_str(before);
        let plain = ["\\nonumber", "\\notag"].iter();
        if let Some(n) = plain.map(|c| cmd.strip_prefix(c)).find_map(|r| r) {
            rest = n;
            continue;
        }
        let side = ["\\begin{", "\\end{"];
        let side = side.iter().find(|s| cmd.starts_with(**s));
        let found = side.and_then(|s| {
            let (name, after) = cmd[s.len()..].split_once('}')?;
            let bare = name.strip_suffix('*').unwrap_or(name);
            let to = SAME.iter().find(|(from, _)| *from == bare)?.1;
            // The number of columns: `\begin{alignat}{2}`.
            let count = bare == "alignat" && s.starts_with("\\begin");
            let skip = after.split_once('}').filter(|_| count);
            Some((s, to, skip.map_or(after, |(_, r)| r)))
        });
        match found {
            Some((s, to, after)) => {
                out.push_str(&format!("{s}{to}}}"));
                rest = after;
            }
            None => {
                // The command's first character too: `\\\\` is one command.
                let next = cmd[1..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&cmd[..1 + next]);
                rest = &cmd[1 + next..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

/// `a &= b`: the sign after `&` gets its space, as TeX gives it, from an
/// empty group before it.
fn spaced(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len() + 16);
    let mut last = ' ';
    let mut rest = tex;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        out.push(c);
        let next = rest.trim_start();
        let sign = next.starts_with(['=', '<', '>'])
            || ["\\le", "\\ge", "\\ne", "\\approx", "\\equiv", "\\sim"]
                .iter()
                .any(|s| next.starts_with(s));
        if c == '&' && last != '\\' && sign {
            out.push_str("{}");
        }
        last = c;
    }
    out
}

fn drawn(tex: &str, ink: Ink) -> Result<Drawn, String> {
    if tex.len() > FORMULA_MAX {
        return Err("too long to be drawn".into());
    }
    let font = font()?;
    let [r, g, b] = ink.rgb;
    // One point of the library is one pixel.
    let options = SvgOptions {
        font_size_pt: Dim::from_i64(i64::from(ink.em)),
        color: Color::rgb(r, g, b),
        display: ink.display,
    };
    let style = match ink.display {
        true => MathStyle::Display,
        false => MathStyle::Text,
    };
    let text = |e: latex_rust::Error| e.to_string();
    let ast = parse(&spaced(&known(tex))).map_err(|e| e.to_string())?;
    let tree = layout_with_em_size_pt(&ast, font, style, &options.font_size_pt).map_err(text)?;
    let svg = render_svg_with_metrics(&tree, font, &options).map_err(text)?;
    let size = |d: &Dim| f32::from_bits(d.to_ieee32_bits());
    let (w, h) = (size(&svg.width_pt), size(&svg.height_pt));
    if !(w > 0.0 && h > 0.0) {
        return Err("nothing to draw".into());
    }
    if w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_PIXELS {
        return Err("too large to be drawn".into());
    }
    let picture = svg_tree(svg.svg.as_bytes())?;
    let (width, height) = (w.ceil() as u32, h.ceil() as u32);
    let scale = (w / picture.size().width(), h / picture.size().height());
    Ok(Drawn {
        width,
        height,
        rgba: svg_pixels(&picture, (width, height), scale)?,
        below: height as f32 - size(&svg.baseline_pt),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Ink = Ink {
        rgb: [10, 20, 30],
        em: 20,
        display: false,
    };

    fn dark(d: &Drawn) -> usize {
        d.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 100)
            .count()
    }

    #[test]
    fn the_usual_formulas_are_drawn() {
        for tex in [
            r"\frac{a+b}{c}",
            r"\sqrt[3]{x^2+1}",
            r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}",
            r"\int_0^\infty e^{-x^2}\,dx",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\alpha + \beta \in \mathbb{R}",
            "\\begin{align}\n a &= b \\\\\n c &= d\n\\end{align}",
            r"\begin{aligned} a &= b \\ c &= d \end{aligned}",
            r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & \text{else} \end{cases}",
        ] {
            let d = draw(tex, INK).unwrap_or_else(|e| panic!("{tex}: {e}"));
            assert_eq!(d.rgba.len(), (d.width * d.height * 4) as usize);
            assert!(dark(&d) > 20, "{tex}: nothing visible");
            assert!(d.below >= 0.0 && d.below < d.height as f32, "{tex}");
        }
    }

    #[test]
    fn size_colour_and_baseline() {
        let (x, y) = (draw("x", INK).unwrap(), draw("y", INK).unwrap());
        assert!(y.below > x.below + 2.0, "y goes below the line: {x:?}");
        assert!((5..20).contains(&x.width), "{}", x.width);
        let p = x.rgba.as_chunks::<4>().0.iter().find(|p| p[3] == 255);
        assert_eq!(p.map(|p| [p[0], p[1], p[2]]), Some([10, 20, 30]));
        let large = draw("x", Ink { em: 40, ..INK }).unwrap();
        assert!(large.width.abs_diff(2 * x.width) <= 2);
        let sum = r"\sum_{i=1}^{n} i";
        let own_line = Ink {
            display: true,
            ..INK
        };
        assert!(draw(sum, own_line).unwrap().height > draw(sum, INK).unwrap().height);
    }

    #[test]
    fn aligned_signs_have_their_space() {
        let plain = r"\begin{aligned} a &= b \end{aligned}";
        assert_eq!(spaced(plain), r"\begin{aligned} a &{}= b \end{aligned}");
        for env in ["align", "align*", "eqnarray*", "flalign"] {
            let same = format!(r"\begin{{{env}}} a &= b \nonumber \end{{{env}}}");
            assert_eq!(known(&same), r"\begin{aligned} a &= b  \end{aligned}");
        }
        let two = r"\begin{alignat}{2} a &= b \\\end{alignat}";
        assert_eq!(known(two), r"\begin{aligned} a &= b \\\end{aligned}");
        assert_eq!(
            known(r"\begin{q} \\begin{align}"),
            r"\begin{q} \\begin{align}"
        );
        for tex in [
            two,
            r"\begin{gather*} a \\ b \end{gather*}",
            r"\begin{multline} a \\ b \end{multline}",
        ] {
            draw(tex, INK).unwrap_or_else(|e| panic!("{tex}: {e}"));
        }
        assert_eq!(spaced(r"a \&= b & c"), r"a \&= b & c");
        let apart = draw(plain, INK).unwrap().width;
        assert!(apart.abs_diff(draw("a = b", INK).unwrap().width) <= 2);
    }

    /// A wrong, huge or hostile formula is an error, nothing else.
    #[test]
    fn what_cannot_be_drawn_says_so() {
        let deep = format!("{}x{}", "{".repeat(1_500), "}".repeat(1_500));
        for tex in [
            r"\frac{1}{",
            r"\mymacro{x}",
            r"\input{/etc/passwd}",
            r"\includegraphics{C:/Windows/win.ini}",
            r"\rule{99999999em}{99999999em}",
            r"\def\a{\a\a}\a",
            "",
            &deep,
            &r"\frac{1}{".repeat(400),
            &"x+".repeat(FORMULA_MAX),
        ] {
            let e = draw(tex, INK).expect_err(tex);
            assert!(!e.is_empty() && !e.contains("report it"), "{tex}: {e}");
        }
    }

    #[test]
    fn random_formulas_never_panic() {
        let parts = [
            r"\frac",
            "{",
            "}",
            "^",
            "_",
            r"\left(",
            r"\right)",
            r"\begin{matrix}",
            r"\end{matrix}",
            "&",
            r"\\",
            "é",
            r"\text{",
            r"\sqrt[",
            "]",
            " x",
            "\0",
            r"\over",
        ];
        let mut seed = 3u64;
        for _ in 0..4_000 {
            let mut t = String::new();
            for _ in 0..12 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                t.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            if let Err(e) = draw(&t, INK) {
                assert!(!e.contains("report it"), "{t}: {e}");
            }
        }
    }
}
