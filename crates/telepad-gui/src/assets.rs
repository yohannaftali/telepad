//! Files inside the program: gpui-kit's icons, the operating system logos and
//! the fonts: Phosphor icons, Hack for code, and the text font of PDF exports.

use std::borrow::Cow;

use gpui_kit::*;

pub const PHOSPHOR: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");
/// Fixed-width text; also has arrows and symbols many text fonts lack.
pub const HACK: &[u8] = include_bytes!("../assets/fonts/Hack-Regular.ttf");
/// Text of PDF exports.
pub const UBUNTU: &[u8] = include_bytes!("../assets/fonts/Ubuntu-Light.ttf");

macro_rules! logos {
    ($($name:literal),* $(,)?) => {
        const LOGOS: &[(&str, &[u8])] = &[$((
            concat!("os/", $name, ".svg"),
            include_bytes!(concat!("../assets/os/", $name, ".svg")),
        )),*];
    };
}

logos!(
    "almalinux",
    "alpinelinux",
    "archlinux",
    "centos",
    "debian",
    "freebsd",
    "linux",
    "macos",
    "opensuse",
    "proxmox",
    "qnap",
    "raspberrypi",
    "redhat",
    "rockylinux",
    "synology",
    "ubuntu",
);

/// Turned by the sensors table.
const FAN: &[u8] = include_bytes!("../assets/fan.svg");
/// `+` and `-` beside the lines of a compare.
const ADDED: &[u8] = include_bytes!("../assets/mark-added.svg");
const DELETED: &[u8] = include_bytes!("../assets/mark-deleted.svg");

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let own = match path {
            "fan.svg" => Some(FAN),
            "mark-added.svg" => Some(ADDED),
            "mark-deleted.svg" => Some(DELETED),
            _ => None,
        };
        if let Some(svg) = own {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        if let Some(hex) = path.strip_prefix(GLYPH) {
            return Ok(glyph_svg(hex).map(|s| Cow::Owned(s.into_bytes())));
        }
        match LOGOS.iter().find(|(p, _)| *p == path) {
            Some((_, b)) => Ok(Some(Cow::Borrowed(b))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut l = gpui_kit::assets::Assets.list(path)?;
        l.extend(
            LOGOS
                .iter()
                .filter(|(p, _)| p.starts_with(path))
                .map(|(p, _)| SharedString::from(*p)),
        );
        Ok(l)
    }
}

const GLYPH: &str = "glyph/";

/// Path of an icon of the Phosphor font as an SVG, for gpui-kit's own icon
/// places (menus), which take pictures and no text.
pub fn glyph_path(glyph: &str) -> Option<SharedString> {
    let c = glyph.chars().next()?;
    Some(format!("{GLYPH}{:x}", u32::from(c)).into())
}

fn glyph_svg(hex: &str) -> Option<String> {
    struct Path(String, f32);
    impl ttf_parser::OutlineBuilder for Path {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0 += &format!("M{x} {}", self.1 - y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0 += &format!("L{x} {}", self.1 - y);
        }
        fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
            let t = self.1;
            self.0 += &format!("Q{a} {} {x} {}", t - b, t - y);
        }
        fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
            let t = self.1;
            self.0 += &format!("C{a} {} {c} {} {x} {}", t - b, t - d, t - y);
        }
        fn close(&mut self) {
            self.0.push('Z');
        }
    }
    let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
    let font = ttf_parser::Face::parse(PHOSPHOR, 0).ok()?;
    let id = font.glyph_index(c)?;
    let mut path = Path(String::new(), f32::from(font.ascender()));
    font.outline_glyph(id, &mut path)?;
    let (w, h) = (font.glyph_hor_advance(id)?, font.height());
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><path d="{}"/></svg>"#,
        path.0
    ))
}

pub fn add_fonts(cx: &App) -> Result<()> {
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(PHOSPHOR), Cow::Borrowed(HACK)])
}

/// Logo and brand colour (`None` = the text colour) of a host's system.
pub fn os_logo(r: &telepad_core::model::HostReport) -> Option<(&'static str, Option<u32>)> {
    let s = format!("{} {}", r.os_name, r.os_pretty).to_ascii_lowercase();
    let t = r.os_type.to_ascii_lowercase();
    if t.contains("windows") || s.contains("windows") {
        return None;
    }
    if t == "darwin" || s.contains("macos") {
        return Some(("os/macos.svg", None));
    }
    if r.kernel.contains("-pve") {
        return Some(("os/proxmox.svg", Some(0xE57000)));
    }
    const BY_NAME: [(&str, &str, Option<u32>); 16] = [
        ("freebsd", "os/freebsd.svg", Some(0xAB2B28)),
        ("proxmox", "os/proxmox.svg", Some(0xE57000)),
        ("synology", "os/synology.svg", Some(0xB5B5B6)),
        ("qnap", "os/qnap.svg", Some(0x3F7BD8)),
        ("qts", "os/qnap.svg", Some(0x3F7BD8)),
        ("rasp", "os/raspberrypi.svg", Some(0xA22846)),
        ("ubuntu", "os/ubuntu.svg", Some(0xE95420)),
        ("debian", "os/debian.svg", Some(0xD70A53)),
        ("centos", "os/centos.svg", Some(0x9CCD2A)),
        ("rocky", "os/rockylinux.svg", Some(0x10B981)),
        ("almalinux", "os/almalinux.svg", None),
        ("red hat", "os/redhat.svg", Some(0xEE0000)),
        ("rhel", "os/redhat.svg", Some(0xEE0000)),
        ("alpine", "os/alpinelinux.svg", Some(0x0D597F)),
        ("arch linux", "os/archlinux.svg", Some(0x1793D1)),
        ("suse", "os/opensuse.svg", Some(0x73BA25)),
    ];
    BY_NAME
        .iter()
        .find(|(k, _, _)| s.contains(k))
        .map(|(_, p, c)| (*p, *c))
        .or((t == "linux").then_some(("os/linux.svg", Some(0xFCC624))))
}

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource;

    use super::{Assets, glyph_path};

    #[test]
    fn icons_of_the_font_are_pictures_for_menus() {
        for g in [crate::icons::STACK, crate::icons::PALETTE] {
            let svg = Assets.load(&glyph_path(g).unwrap()).unwrap().unwrap();
            let svg = String::from_utf8(svg.into_owned()).unwrap();
            assert!(svg.contains("<path d=\"M"), "{svg}");
        }
        assert!(glyph_path("").is_none());
        assert!(Assets.load("glyph/none").unwrap().is_none());
    }
}
