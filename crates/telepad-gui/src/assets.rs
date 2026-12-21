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
